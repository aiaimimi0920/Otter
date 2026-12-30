//! Serial polling makes every node frame single-use. A lost response tears
//! down the node and starts a fresh session; tasks are never replayed here.
use super::{
    consent::Grant,
    package::{Manifest, Package, Store},
    process::Node,
    wire::{Poll, Reply},
    Result, INACTIVE, INVALID,
};
use crate::json_utf8;
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests;
mod update;

pub(super) struct Target<'a> {
    pub profile: &'a Path,
    pub grant: &'a Grant,
    pub loom: &'a str,
    pub device: &'a str,
    pub machine: &'a str,
    pub publisher: &'a str,
}

#[derive(Default)]
struct Runtime {
    active: Option<(Node, Package)>,
    store: Option<Store>,
    ready: bool,
    herdr: bool,
    reset: bool,
    restored: bool,
    pending: Option<(Manifest, u64)>,
    upgrade: Option<Package>,
    drain: Option<Instant>,
    batch: Option<String>,
    failure: Option<&'static str>,
    retries: u8,
    retry_at: Option<Instant>,
}

impl Runtime {
    fn status(&self) -> &'static str {
        if self.failure.is_some() && self.active.is_none() {
            "failed"
        } else if self.active.is_some() && !self.ready {
            "connecting"
        } else if self.upgrade.is_some() {
            "busy"
        } else if self.pending.is_some() {
            if self.ready {
                "updating"
            } else {
                "installing"
            }
        } else if self.ready {
            if self.restored || self.failure.is_some() {
                "restored"
            } else {
                "connected"
            }
        } else {
            "preparing"
        }
    }
    fn start(
        &mut self,
        target: &Target<'_>,
        node_id: &str,
        pkg: Package,
        valid: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        valid()?;
        target
            .grant
            .validate()
            .map_err(|_| "orch_compute_scope_invalid")?;
        let scratch = target.profile.join("orch-compute").join("scratch");
        match fs::create_dir(&scratch) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err("orch_cache_unavailable")
            }
            _ => (),
        }
        let node = Node::start(
            &pkg,
            node_id,
            &target.grant.projects_root,
            &scratch,
            target.grant.herdr_config.as_deref(),
            valid,
        )?;
        self.active = Some((node, pkg));
        self.ready = false;
        self.herdr = false;
        self.reset = true;
        Ok(())
    }

    fn fail(
        &mut self,
        target: &Target<'_>,
        node_id: &str,
        why: &'static str,
        valid: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        if matches!(why, INACTIVE | INVALID) {
            return Err(why);
        }
        valid()?;
        match self.rollback(why, valid) {
            Ok(Some(pkg)) => {
                if let Err(e) = self.start(target, node_id, pkg, valid) {
                    if e == INACTIVE {
                        return Err(e);
                    }
                    valid()?;
                    self.record_failure(e);
                }
            }
            Ok(None) => (),
            Err(INACTIVE) => return Err(INACTIVE),
            Err(e) => self.record_failure(e),
        }
        Ok(())
    }

    fn outgoing(&mut self, valid: &dyn Fn() -> Result<()>) -> Result<Option<String>> {
        let Some((node, pkg)) = &mut self.active else {
            return Ok(None);
        };
        if self.ready && self.upgrade.is_some() && self.drain.is_none_or(|t| Instant::now() >= t) {
            node.drain()?;
            self.drain = Instant::now().checked_add(Duration::from_secs(15));
        }
        let Some(value) = node.try_recv()? else {
            return Ok(None);
        };
        match value["event"].as_str() {
            Some("node_connected") if !self.ready => {
                valid()?;
                self.store.as_mut().ok_or(INVALID)?.mark_good(pkg)?;
                self.ready = true;
                self.herdr = value["herdr"] == true;
            }
            Some("node_drain") if self.drain.is_some() => {
                if value["idle"] == true {
                    self.drained();
                    valid()?;
                } else {
                    self.drain = self
                        .upgrade
                        .as_ref()
                        .map(|_| Instant::now() + Duration::from_secs(2));
                }
            }
            Some("node_start_failed") => return Err("orch_node_start_failed"),
            Some(_) => return Err(INVALID),
            None => return Ok(Some(value.to_string())),
        }
        Ok(None)
    }
}

impl Target<'_> {
    pub fn run(
        &self,
        valid: &impl Fn() -> Result<()>,
        report: &impl Fn(&'static str),
        wait: impl Fn(Duration),
        mut exchange: impl FnMut(&[u8]) -> Result<Zeroizing<Vec<u8>>>,
    ) -> Result<()> {
        let mut random = [0u8; 16];
        SystemRandom::new().fill(&mut random).map_err(|_| INVALID)?;
        let session = format!("{:032x}", u128::from_be_bytes(random));
        let mut run = Runtime::default();
        let mut grant = None;
        let mut node = String::new();
        let platform = format!("windows-{}", std::env::consts::ARCH);
        for seq in 0..u64::MAX {
            valid()?;
            let frame = match run.outgoing(valid) {
                Ok(f) => f,
                Err(e) if !run.ready => {
                    run.fail(self, &node, e, valid)?;
                    None
                }
                Err(e) => return Err(e),
            };
            let poll = Poll {
                protocol: "orch.otter.v1",
                device_id: self.device,
                loom_id: self.loom,
                platform: &platform,
                machine: self.machine,
                session: &session,
                seq,
                grant_id: grant.as_deref(),
                status: run.status(),
                version: run
                    .active
                    .as_ref()
                    .map(|(_, p)| p.manifest.version.as_str()),
                herdr: run.herdr,
                code: run.failure,
                frame,
                reset: std::mem::take(&mut run.reset),
                sha256: run.pending.as_ref().map(|(m, _)| m.sha256.as_str()),
                offset: run.pending.as_ref().map(|(_, off)| *off),
            };
            report(poll.status);
            let body = Zeroizing::new(json_utf8::to_vec(&poll).map_err(|_| INVALID)?);
            valid()?;
            let raw = exchange(&body)?;
            valid()?;
            let mut reply = poll.parse(&raw)?;
            if !reply.enabled {
                return Ok(());
            }
            let quick = reply.frame.is_some() || reply.chunk.is_some() || poll.frame.is_some();
            if grant.is_none() {
                grant = reply.grant_id.clone();
                node = reply.node_id.clone().ok_or(INVALID)?;
            }
            if reply.node_id.as_deref() != Some(&node) {
                return Err(INVALID);
            }
            run.select_batch(&mut reply);
            if reply.tunnel_error.is_some() {
                if run.ready || reply.frame.is_some() {
                    return Err("orch_otter_tunnel_closed");
                }
                run.fail(self, &node, "orch_otter_tunnel_closed", valid)?;
            } else {
                // A timed-out write may have been delivered. Never treat it as
                // an install failure, consume another frame or replay the write.
                if let Some(frame) = reply.frame.take() {
                    let value = json_utf8::from_slice(frame.as_bytes()).map_err(|_| INVALID)?;
                    run.active.as_ref().ok_or(INVALID)?.0.send(&value, valid)?;
                }
                let install = run
                    .receive(self.profile, self.publisher, reply, valid)
                    .and_then(|candidate| match candidate {
                        Some(pkg) => run.start(self, &node, pkg, valid),
                        None => Ok(()),
                    });
                if let Err(e) = install {
                    run.fail(self, &node, e, valid)?;
                }
            }
            if !quick {
                wait(Duration::from_millis(if run.pending.is_some() {
                    5
                } else if run.ready {
                    250
                } else if run.active.is_some() {
                    50
                } else {
                    700
                }));
            }
        }
        Err(INVALID)
    }
}
