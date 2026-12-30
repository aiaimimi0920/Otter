//! A consent-bound LAN receiver. No publisher URL, internet transport or Hub
//! credentials are available to the receiver or its private stdio executor.
pub(crate) mod consent;
mod leases;
mod package;
mod process;
mod runtime;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests;
mod wire;

use crate::{device_authorization_config::Config, device_authorization_lease::Lease};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

type Result<T> = std::result::Result<T, &'static str>;
const INACTIVE: &str = "orch_compute_inactive";
const INVALID: &str = "orch_otter_protocol_invalid";

fn lan_address(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

pub(crate) struct Worker {
    lease: Arc<leases::Chain>,
    state: Arc<Mutex<&'static str>>,
    thread: JoinHandle<()>,
}
impl Worker {
    pub(crate) fn start(
        config: Config,
        lease: Lease,
        loom_id: String,
        grant: consent::Grant,
        profile_dir: PathBuf,
    ) -> io::Result<Self> {
        let device = lease.device_id().to_owned();
        let lease = Arc::new(leases::Chain::new(lease));
        let state = Arc::new(Mutex::new("preparing"));
        let (auth, status) = (lease.clone(), state.clone());
        let thread = spawn_typed("otter-loom-compute", move || {
            let report =
                |value: &'static str| *status.lock().unwrap_or_else(|p| p.into_inner()) = value;
            let valid = || auth.current(config.origin()).map(|_| ());
            let Ok(machine) = wire::machine(&loom_id) else {
                report("failed");
                return;
            };
            let target = runtime::Target {
                profile: &profile_dir,
                grant: &grant,
                loom: &loom_id,
                device: &device,
                machine: &machine,
                publisher: &std::env::var("OTTER_ORCH_PACKAGE_KEY").unwrap_or_default(),
            };
            let mut retry = 1;
            while valid().is_ok() {
                let exchange = || {
                    let client = auth
                        .current(config.origin())?
                        .prepare_client(&config)
                        .map_err(|_| INACTIVE)?;
                    // Use the exact pinned address list of this Device client, never a second resolution.
                    if !client.addresses().iter().all(|a| lan_address(a.ip())) {
                        return Err("orch_otter_lan_required");
                    }
                    target.run(
                        &valid,
                        &report,
                        |delay| {
                            auth.wait(delay);
                        },
                        |body| {
                            auth.current(config.origin())?
                                .control(&client)
                                .map_err(|_| INACTIVE)?
                                .orch_compute(body)
                                .map_err(|_| "orch_otter_exchange_failed")
                        },
                    )
                };
                match exchange() {
                    Ok(()) => {
                        report("disabled");
                        retry = 3;
                    }
                    Err(INACTIVE) => {
                        report("offline");
                        retry = 3;
                    }
                    Err(_) => {
                        report("failed");
                        retry = (retry * 2).min(15);
                    }
                }
                auth.wait(Duration::from_secs(retry));
            }
            report("offline");
        })?;
        Ok(Self {
            lease,
            state,
            thread,
        })
    }
    pub(crate) fn status(&self) -> &'static str {
        *self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(crate) fn renew(&self, lease: Lease) -> bool {
        self.lease.renew(lease)
    }
    pub(crate) fn stop(&self) {
        self.lease.revoke();
    }
    pub(crate) fn finished(&self) -> bool {
        self.thread.is_finished()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}
