//! A separate libtest process and ACL-restricted, disposable run directory per receiver.
use super::super::{
    consent::{self, Choice, Grant, Scope},
    Result, Worker,
};
use crate::{
    device_authorization_config::Config,
    device_authorization_owner::Owner,
    device_request_cancel::Cancel,
    install_file_leases::{binary, shared_directories},
    loom_local_connection,
    loom_locale_protocol::POLL_INTERVAL,
    loom_locale_runtime::{Input, Job},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use std::{
    env,
    fs::{self, File},
    io::Read,
    net::Ipv4Addr,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod connection;

const TICK: Duration = Duration::from_millis(100);
const INVALID: &str = "invalid isolated joint fixture";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Fixture {
    profile: PathBuf,
    projects: PathBuf,
    loom_id: String,
    origin: String,
    ca: String,
    publisher: String,
    stop: PathBuf,
}

impl Fixture {
    fn load() -> Result<(Self, Vec<File>)> {
        let path = PathBuf::from(env::var_os("OTTER_COMPUTE_JOINT_INPUT").ok_or(INVALID)?);
        let dir = path.parent().ok_or(INVALID)?;
        if !dir.starts_with("C:/") || dir.components().count() < 4 {
            return Err(INVALID);
        }
        let mut pins = shared_directories(dir).map_err(|_| INVALID)?;
        let mut bytes = Vec::new();
        binary(&path)
            .and_then(|f| f.take(65537).read_to_end(&mut bytes))
            .map_err(|_| INVALID)?;
        if bytes.len() > 65536 {
            return Err(INVALID);
        }
        let f: Self = crate::json_utf8::from_slice(&bytes).map_err(|_| INVALID)?;
        if [&f.projects, &f.profile, &f.stop]
            .iter()
            .any(|p| p.parent() != Some(dir))
            || f.stop
                .file_name()
                .and_then(|s| s.to_str())
                .is_none_or(|s| s.contains(':') || s.eq_ignore_ascii_case("device.txt"))
            || f.stopped()?
            || dir.join("device.txt").try_exists().map_err(|_| INVALID)?
            || env::var_os("OTTER_NATIVE_PROFILE_DIR")
                .map(PathBuf::from)
                .as_ref()
                != Some(&f.profile)
            || env::var("OTTER_ORCH_PACKAGE_KEY").ok().as_ref() != Some(&f.publisher)
            || !STANDARD
                .decode(&f.publisher)
                .is_ok_and(|k| k.len() == 32 && k.iter().any(|b| *b != 0))
            || !crate::projection_delivery::share::loom_id(&f.loom_id)
            || crate::device_session_attempt::canonical_origin(&f.origin).as_ref() != Ok(&f.origin)
        {
            return Err(INVALID);
        }
        let url = url::Url::parse(&f.origin).map_err(|_| INVALID)?;
        let ip: Ipv4Addr = url
            .host_str()
            .ok_or(INVALID)?
            .parse()
            .map_err(|_| INVALID)?;
        if url.scheme() != "https" || !(ip.is_private() || ip == Ipv4Addr::LOCALHOST) {
            return Err(INVALID);
        }
        pins.extend(shared_directories(&f.profile).map_err(|_| INVALID)?);
        pins.extend(shared_directories(&f.projects).map_err(|_| INVALID)?);
        if fs::read_dir(&f.profile)
            .map_err(|_| INVALID)?
            .next()
            .is_some()
        {
            return Err("expected a fresh empty test profile");
        }
        Ok((f, pins))
    }

    fn stopped(&self) -> Result<bool> {
        self.stop
            .try_exists()
            .map_err(|_| "stop marker inaccessible")
    }

    fn config(&self) -> Result<Config> {
        let config =
            Config::from_env(&self.origin).map_err(|_| "standard Device session required")?;
        if config.identity_root() != self.profile {
            return Err(INVALID);
        }
        Ok(config)
    }
}

fn now() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_millis()
        .try_into()
        .map_err(|_| "clock")
}

fn observe(f: &Fixture, owner: &mut Owner, worker: &Worker, until: Instant) -> Result<()> {
    let mut bytes = [0; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "receiver identity")?;
    let receiver_id = format!("{:032x}", u128::from_be_bytes(bytes));
    let mut generation = None;
    let mut job: Option<Job> = None;
    let mut next = Instant::now();
    let mut connected = false;
    while Instant::now() < until {
        if worker.finished() {
            return Err("worker exited early");
        }
        connected |= worker.status() == "connected";
        if let Some(report) = job.as_mut().and_then(Job::poll) {
            generation = Some(
                report
                    .map_err(|_| "locale report failed")?
                    .receiver_generation,
            );
            job = None;
            next = Instant::now() + POLL_INTERVAL;
        }
        if f.stopped()? {
            return (connected && generation.is_some())
                .then_some(())
                .ok_or("worker or locale never connected");
        }
        if job.is_none() && Instant::now() >= next {
            let input = Input {
                loom_id: f.loom_id.clone(),
                receiver_id: receiver_id.clone(),
                generation: generation.clone(),
                language: crate::display_language::DisplayLanguage::English,
                revision: 0,
                receipt: None,
            };
            let lease = owner.lease(&f.origin, now()?).map_err(|_| "locale lease")?;
            job = Some(
                Job::start(f.config()?, lease, input, Arc::new(|| {}))
                    .map_err(|_| "locale start")?,
            );
        }
        thread::sleep(TICK);
    }
    Err("joint deadline exceeded")
}

fn run_worker(f: &Fixture, owner: &mut Owner, grant: Grant, until: Instant) -> Result<()> {
    if grant.projects_root != f.projects
        || grant.herdr_config.is_some()
        || f.stopped()?
        || Instant::now() >= until
    {
        return Err(INVALID);
    }
    let lease = owner.lease(&f.origin, now()?).map_err(|_| "worker lease")?;
    let worker = Worker::start(
        f.config()?,
        lease,
        f.loom_id.clone(),
        grant,
        f.profile.clone(),
    )
    .map_err(|_| "worker start")?;
    let result = observe(f, owner, &worker, until);
    worker.stop();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !worker.finished() && Instant::now() < deadline {
        thread::sleep(TICK);
    }
    if !worker.finished() || worker.status() != "offline" {
        return Err("worker failed to stop cleanly");
    }
    result
}

#[derive(Clone, Copy)]
enum Mode {
    Paired,
    Ephemeral,
}

fn run(mode: Mode) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(600);
    let (f, _pins) = Fixture::load()?;
    f.config()?;
    let disposable = match mode {
        Mode::Ephemeral => Some(
            consent::disposable::select(&f.profile, &f.projects)
                .map_err(|_| "explicit disposable project required")?,
        ),
        Mode::Paired if env::var_os("OTTER_JOINT_DISPOSABLE_PROJECT").is_some() => {
            return Err(INVALID)
        }
        Mode::Paired => None,
    };
    let cancel = Cancel::new();
    let connected = thread::scope(|s| {
        let pairing = s.spawn(|| connection::connect(&f, mode, &cancel));
        while !pairing.is_finished() {
            if Instant::now() >= until || f.stopped().unwrap_or(true) {
                cancel.cancel();
                break;
            }
            thread::sleep(TICK);
        }
        pairing.join().map_err(|_| "pairing thread failed")?
    })?;
    if f.stopped()? || Instant::now() >= until {
        return Err("pairing stopped");
    }
    loom_local_connection::remember(&connected).map_err(|_| "Device trust binding")?;
    let scope = Scope {
        origin: f.origin.clone(),
        loom_id: f.loom_id.clone(),
        device_id: connected.session.device_id().to_owned(),
    };
    let mut owner = Owner::new();
    owner
        .install(&f.origin, connected.session, now()?)
        .map_err(|_| "session installation")?;
    if let Some(grant) = disposable {
        let result = run_worker(&f, &mut owner, grant, until);
        owner.close();
        return result;
    }
    let apply = |choice| {
        consent::apply(&f.profile, &scope, choice, &AtomicBool::new(false))
            .map_err(|_| "persisted project consent failed")
    };
    let result = (|| {
        apply(Some(Choice::Projects(f.projects.clone())))?;
        let grant = apply(None)?.ok_or("missing persisted grant")?;
        run_worker(&f, &mut owner, grant, until)
    })();
    owner.close();
    apply(Some(Choice::Revoke))?;
    if apply(None)?.is_some() {
        return Err("project grant still present");
    }
    result
}

#[test]
#[ignore = "requires isolated joint harness and explicit Device approval"]
fn joint_paired_loom() -> Result<()> {
    run(Mode::Paired)
}

#[test]
#[ignore = "requires isolated joint harness, explicit disposable project and Device approval"]
fn joint_ephemeral_loom() -> Result<()> {
    run(Mode::Ephemeral)
}
