//! Session ownership and background persistence with disposable local profiles, never a real Loom or worker.
use super::*;
use crate::loom_compute::consent::apply;
use std::{fs, sync::atomic::AtomicBool};

fn scope() -> Scope {
    Scope {
        origin: "https://loom.example".into(),
        loom_id: format!("loom-{}", "a".repeat(64)),
        device_id: "device:one".into(),
    }
}

#[test]
fn only_the_exact_active_device_can_acquire_a_signed_compute_lease() {
    let target = scope();
    let mut sessions = Sessions::new();
    assert!(signed(&mut sessions, &target).is_none());
    let mut identity = crate::device_identity::Identity::generate().unwrap();
    identity.bind(&target.device_id).unwrap();
    let session = crate::device_session_attempt::Attempt::new(&identity, &target.origin)
        .unwrap()
        .challenge(
            200,
            br#"{"deviceId":"device:one","challengeId":"id","challenge":"value"}"#,
        )
        .unwrap()
        .finish(
            200,
            br#"{"deviceId":"device:one","token":"test-only","expiresAtMs":9007199254740991}"#,
            1,
        )
        .unwrap();
    sessions.install(&target.origin, session, 1).unwrap();
    let lease = signed(&mut sessions, &target).unwrap();
    let replaced = Scope {
        device_id: "device:two".into(),
        ..scope()
    };
    assert!(signed(&mut sessions, &replaced).is_none());
    sessions.invalidate(&target.origin).unwrap();
    assert!(lease.is_revoked());
    assert!(signed(&mut sessions, &target).is_none());
}

#[test]
fn no_grant_does_not_poll_disk_on_renewal_and_stale_popup_cannot_authorize_new_device() {
    let mut owner = Owner::default();
    let mut auth = ui::View::default();
    assert!(!owner.online && !owner.reload && owner.deadline().is_none());
    owner.connected(&mut auth.compute, scope());
    let previous = auth.compute.scope.clone().unwrap();
    assert!(owner.reload && auth.compute.projects.is_none());
    owner.reload = false;
    auth.compute.busy = false;
    owner.connected(&mut auth.compute, scope());
    assert!(!owner.reload && owner.job.is_none() && owner.worker.is_none());
    assert!(Arc::ptr_eq(&previous, auth.compute.scope.as_ref().unwrap()));
    owner.connected(
        &mut auth.compute,
        Scope {
            device_id: "device:two".into(),
            ..scope()
        },
    );
    auth.compute.busy = false;
    owner.request(
        &mut auth,
        &mut Sessions::new(),
        compute::Change {
            scope: previous,
            choice: Choice::Revoke,
        },
        Arc::new(|| panic!("stale popup dispatched")),
    );
    assert!(owner.job.is_none() && owner.denied.is_none() && owner.reload);
    owner.pause();
    assert!(!owner.online && !owner.reload && owner.deadline().is_none());
}

struct Fixture {
    root: PathBuf,
    profile: PathBuf,
    projects: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let root = crate::temp_root::local_c_temp_root().join(format!("loom-compute-{id:?}"));
        fs::create_dir(&root).unwrap();
        let profile = root.join("profile");
        let projects = root.join("projects");
        fs::create_dir(&profile).unwrap();
        fs::create_dir_all(projects.join("build")).unwrap();
        Self {
            root,
            profile,
            projects,
        }
    }
    fn edit(&self, choice: Option<Choice>) -> std::io::Result<Option<Grant>> {
        apply(&self.profile, &scope(), choice, &AtomicBool::new(false))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let Ok(base) = crate::temp_root::local_c_temp_root().canonicalize() else {
            return;
        };
        if self
            .root
            .canonicalize()
            .is_ok_and(|value| value.parent() == Some(base.as_path()))
        {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

#[test]
fn local_consent_survives_restart_but_not_loom_device_origin_or_profile_replacement() {
    let f = Fixture::new();
    let saved = f.profile.join("loom-compute.json");
    assert!(f.edit(None).unwrap().is_none());
    assert!(!saved.exists());
    let grant = f
        .edit(Some(Choice::Projects(f.projects.clone())))
        .unwrap()
        .unwrap();
    assert_eq!(grant.projects_root, f.projects);
    assert!(grant.herdr_config.is_none());
    drop(grant);
    assert!(f.edit(None).unwrap().is_some());
    let baseline = fs::read(&saved).unwrap();
    for (name, other) in [
        (
            "device",
            Scope {
                device_id: "device:two".into(),
                ..scope()
            },
        ),
        (
            "loom",
            Scope {
                loom_id: format!("loom-{}", "b".repeat(64)),
                ..scope()
            },
        ),
        (
            "origin",
            Scope {
                origin: "https://other.example".into(),
                ..scope()
            },
        ),
    ] {
        let cancel = AtomicBool::new(false);
        assert!(
            apply(&f.profile, &other, None, &cancel).unwrap().is_none(),
            "{name}"
        );
        assert!(
            apply(&f.profile, &other, Some(Choice::Revoke), &cancel).is_err(),
            "{name}"
        );
        assert_eq!(fs::read(&saved).unwrap(), baseline, "{name}");
    }
    let copied = Fixture::new();
    fs::write(copied.profile.join("loom-compute.json"), &baseline).unwrap();
    assert!(copied.edit(None).is_err());
    let edited = String::from_utf8(baseline)
        .unwrap()
        .replace("device:one", "device:two");
    fs::write(&saved, edited).unwrap();
    assert!(f.edit(None).is_err());
    assert!(f.edit(Some(Choice::Revoke)).unwrap().is_none());
    assert!(f.edit(None).unwrap().is_none());
}

#[test]
fn herdr_is_separately_pinned_and_changed_config_cannot_enable_it_on_reconnect() {
    let f = Fixture::new();
    let cancel = AtomicBool::new(false);
    let config = f.root.join("herdr.toml");
    fs::write(&config, b"[spaces]\n").unwrap();
    let choice = |path| {
        Some(Choice::Herdr {
            projects: f.projects.clone(),
            config: path,
        })
    };
    assert!(f.edit(choice(Some(config.clone()))).is_err());
    f.edit(Some(Choice::Projects(f.projects.clone()))).unwrap();
    let inside = f.projects.join("herdr.toml");
    fs::copy(&config, &inside).unwrap();
    assert!(f.edit(choice(Some(inside))).is_err());
    assert!(f.edit(None).unwrap().unwrap().herdr_config.is_none());
    let grant = f.edit(choice(Some(config.clone()))).unwrap().unwrap();
    assert_eq!(grant.herdr_config.as_ref(), Some(&config));
    assert_eq!(grant.herdr_sha256.as_ref().unwrap().len(), 64);
    assert!(fs::write(&config, b"changed").is_err());
    grant.validate().unwrap();
    drop(grant);
    fs::write(&config, b"changed").unwrap();
    assert!(f.edit(None).is_err());
    let remove = Job::start(
        f.profile.clone(),
        Arc::new(scope()),
        choice(None),
        Arc::new(|| {}),
    )
    .unwrap();
    drop(remove);
    assert!(f.edit(None).unwrap().unwrap().herdr_config.is_none());
    let job = Job::start(
        f.profile.clone(),
        Arc::new(scope()),
        Some(Choice::Revoke),
        Arc::new(|| {}),
    )
    .unwrap();
    drop(job);
    assert!(apply(&f.profile, &scope(), None, &cancel)
        .unwrap()
        .is_none());
}

#[test]
fn project_consent_rejects_nonlocal_empty_overlapping_and_replaced_roots() {
    let f = Fixture::new();
    let empty = f.root.join("empty");
    fs::create_dir(&empty).unwrap();
    for root in [
        PathBuf::from("Z:/NotLocal"),
        PathBuf::from("relative"),
        empty,
        f.root.clone(),
    ] {
        assert!(
            f.edit(Some(Choice::Projects(root.clone()))).is_err(),
            "{root:?}"
        );
        assert!(f.edit(None).unwrap().is_none());
    }
    f.edit(Some(Choice::Projects(f.projects.clone()))).unwrap();
    fs::rename(&f.projects, f.root.join("original")).unwrap();
    fs::create_dir_all(f.projects.join("build")).unwrap();
    assert!(f.edit(None).is_err());
    assert!(f.edit(Some(Choice::Revoke)).unwrap().is_none());
}
