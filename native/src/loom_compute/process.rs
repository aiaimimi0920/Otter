//! Private, bounded stdio transport for a single verified Orch executor. This
//! worker is not a desktop message handler: startup and send have deadlines.
use super::package::Package;
use serde_json::Value;
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, Prefix},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

mod child;
mod pipe;
use child::Managed;

type Result<T> = std::result::Result<T, &'static str>;
const EXIT: &str = "orch_node_exited";
const WIRE: &str = "orch_node_frame_invalid";
const PROBE: &str = "orch_probe_failed";
const PROJECTS: &str = "orch_projects_invalid";

pub(super) struct Node {
    process: Managed,
    pipes: pipe::Pipes,
    id: String,
    ready_by: Option<Instant>,
    _leases: Vec<File>,
    _package: Package,
}

impl Node {
    pub(super) fn probe(package: &Package, valid: &dyn Fn() -> Result<()>) -> Result<()> {
        let mut cmd = command(package)?;
        cmd.arg("--otter-probe").stdin(Stdio::null());
        let mut probe =
            Managed::spawn(&mut cmd, valid).map_err(|e| if e == EXIT { PROBE } else { e })?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            valid()?;
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(PROBE)?;
            if probe.wait_success(left.min(Duration::from_millis(100))) {
                break;
            }
            if let Some(status) = probe.child.try_wait().map_err(|_| PROBE)? {
                // The child may finish between the timed wait and this check.
                if !status.success() {
                    return Err(PROBE);
                }
                break;
            }
        }
        let out = probe.child.stdout.take().ok_or(PROBE)?;
        // Closing the probe job closes any descendant's copy of stdout, too.
        drop(probe);
        let mut bytes = Vec::new();
        out.take(128).read_to_end(&mut bytes).map_err(|_| PROBE)?;
        valid()?;
        validate_probe(&bytes)
    }

    pub(super) fn start(
        package: &Package,
        node_id: &str,
        projects_root: &Path,
        scratch_dir: &Path,
        herdr_config: Option<&Path>,
        valid: &dyn Fn() -> Result<()>,
    ) -> Result<Self> {
        if !valid_node(node_id) {
            return Err("orch_node_identity_invalid");
        }
        let mut cmd = command(package)?;
        let leases = paths(package, projects_root, scratch_dir, herdr_config)?;
        Self::probe(package, valid)?;
        cmd.args(["--otter-managed", "--node-id", node_id, "--projects-root"])
            .arg(projects_root)
            .arg("--scratch-dir")
            .arg(scratch_dir)
            .stdin(Stdio::piped());
        if let Some(path) = herdr_config {
            cmd.arg("--herdr-config").arg(path);
        }
        let mut process = Managed::spawn(&mut cmd, valid)?;
        let pipes = pipe::Pipes::open(&mut process.child)?;
        Ok(Self {
            process,
            pipes,
            id: node_id.into(),
            ready_by: Some(Instant::now() + Duration::from_secs(45)),
            _leases: leases,
            _package: package.clone(),
        })
    }

    pub(super) fn try_recv(&mut self) -> Result<Option<Value>> {
        if self
            .ready_by
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err("orch_welcome_timeout");
        }
        let Some(frame) = self.pipes.try_recv()? else {
            if self.process.child.try_wait().map_err(|_| EXIT)?.is_some() {
                return Err(EXIT);
            }
            return Ok(None);
        };
        if frame.get("event").is_some() && frame.get("type").is_some() {
            return Err(WIRE);
        }
        match frame.get("event").and_then(Value::as_str) {
            Some("node_connected")
                if frame["node_id"] == self.id
                    && frame["drain"] == 1
                    && frame["herdr"].is_boolean() =>
            {
                if self.process.child.try_wait().map_err(|_| EXIT)?.is_some() {
                    return Err(EXIT);
                }
                self.ready_by = None;
            }
            Some("node_start_failed")
                if frame["node_id"] == self.id && frame["stage"].is_string() => {}
            Some("node_drain") if frame["idle"].is_boolean() => {}
            None if frame.get("event").is_none() && frame["type"].is_string() => {}
            _ => return Err(WIRE),
        }
        Ok(Some(frame))
    }

    pub(super) fn send(&self, frame: &Value, valid: &dyn Fn() -> Result<()>) -> Result<()> {
        let bytes = pipe::encode(frame)?;
        valid()?;
        self.pipes.send(bytes)
    }

    pub(super) fn drain(&self) -> Result<()> {
        self.pipes.send(b"U\n".to_vec())
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        // EOF requests cooperative shutdown. A wedged pipe, hung child or
        // remaining build processes cannot outlive the job and worker joins.
        self.pipes.close();
        self.process.shutdown(Duration::from_secs(5));
        self.pipes.join();
    }
}

fn validate_probe(out: &[u8]) -> Result<()> {
    match out {
        b"orch.otter-node.v1 windows-x86_64\n" | b"orch.otter-node.v1 windows-x86_64\r\n" => Ok(()),
        _ => Err(PROBE),
    }
}

fn valid_node(id: &str) -> bool {
    id.strip_prefix("orch-loom-")
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

fn command(package: &Package) -> Result<Command> {
    if !crate::elevation_status::allows_desktop_integrations() {
        return Err("orch_ordinary_user_required");
    }
    let mut cmd = Command::new(package.path());
    cmd.env_clear()
        .current_dir(package.path().parent().ok_or(EXIT)?)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // hc needs the ordinary user's Core endpoint. No Loom, connection,
    // publisher, proxy, tool override or cloud credentials cross this boundary.
    for name in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "USERNAME",
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "PATHEXT",
        "COMPUTERNAME",
        "HOSTNAME",
        "LANG",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    Ok(cmd)
}

fn paths(
    package: &Package,
    projects: &Path,
    scratch: &Path,
    config: Option<&Path>,
) -> Result<Vec<File>> {
    let pin = |path: &Path| {
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(b'C')))
        {
            return Err(PROJECTS);
        }
        crate::install_file_leases::shared_directories(path).map_err(|_| PROJECTS)
    };
    let mut held = pin(projects)?;
    held.extend(pin(scratch)?);
    let canonical = |path: &Path| path.canonicalize().map_err(|_| PROJECTS);
    let projects = canonical(projects)?;
    let scratch = canonical(scratch)?;
    let profile = canonical(
        package
            .path()
            .parent()
            .and_then(Path::parent)
            .ok_or(PROJECTS)?,
    )?;
    for private in [&profile, &scratch] {
        if projects.starts_with(private) || private.starts_with(&projects) {
            return Err(PROJECTS);
        }
    }
    if let Some(path) = config {
        held.extend(pin(path.parent().ok_or(PROJECTS)?)?);
        held.push(
            crate::install_file_leases::binary(path).map_err(|_| "orch_herdr_config_invalid")?,
        );
        if canonical(path)?.starts_with(&projects) {
            return Err(PROJECTS);
        }
    }
    Ok(held)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests;
