//! Only the isolated libtest receiver, never a product switch. The picker returns
//! one empty fixture; normal menu checks, persistence, session and exit still run.
use super::*;
use crate::desktop::{
    application, document_window::DocumentWindow, workspace_window_fixture as windows, Apartment,
    State,
};
use std::{env, fs, path::Path, thread};

fn id(value: &str, prefix: &str) -> bool {
    value
        .strip_prefix(prefix)
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn fixture() -> (PathBuf, Vec<fs::File>) {
    let run = env::current_dir().unwrap();
    let root = run.parent().unwrap();
    assert_eq!(
        root.parent().unwrap(),
        Path::new("C:/Users/Public/nas_home/AI/GameEditor/linshi")
    );
    assert!(id(
        root.file_name().unwrap().to_str().unwrap(),
        "orch-pair-"
    ));
    assert!(id(run.file_name().unwrap().to_str().unwrap(), "run-"));
    assert_eq!(env::current_exe().unwrap(), root.join("paired.exe"));
    for k in ["TEMP", "APPDATA", "LOCALAPPDATA", "USERPROFILE"] {
        assert_eq!(PathBuf::from(env::var_os(k).unwrap()), run);
    }
    assert_eq!(super::super::profile().unwrap(), run.join("profile"));
    let mut pins =
        crate::install_file_leases::shared_directories(&run.join("projects/build")).unwrap();
    pins.extend(crate::install_file_leases::shared_directories(&run.join("profile")).unwrap());
    assert!(crate::elevation_status::allows_desktop_integrations());
    (run, pins)
}

#[test]
#[ignore = "requires disposable Windows native-ui LAN peer and live Device approval"]
fn joint_desktop_loom() {
    let (run, _pins) = fixture();
    let phase = env::var("OTTER_JOINT_UI_PHASE").unwrap();
    let exit = match phase.as_str() {
        "initial" => "prompt-exit-granted",
        "resume" => "prompt-exit-revoked",
        "recheck" => "prompt-exit-final",
        _ => panic!("invalid launch"),
    };
    let projects = run.join("projects");
    let profile = run.join("profile");
    let expected = crate::loom_remote_connection::Document::load(&profile)
        .unwrap()
        .unwrap();
    let url = url::Url::parse(&expected.origin).unwrap();
    assert!(
        url.scheme() == "https"
            && url
                .host_str()
                .unwrap()
                .parse::<std::net::Ipv4Addr>()
                .unwrap()
                .is_private()
    );
    if phase == "initial" {
        assert!(
            expected.device_id.is_none()
                && !profile.join("loom-compute.json").try_exists().unwrap()
        );
    } else {
        assert!(expected.device_id.is_some());
    }
    windows::with_private_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        let instance = windows::register();
        let doc =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(instance, doc);
        app.enable_local_loom();
        app.locale_remote.enable();
        let until = Instant::now() + Duration::from_secs(330);
        let mut acted = false;
        loop {
            assert!(Instant::now() < until, "desktop phase timeout");
            app.pending_windows(false).unwrap();
            let cancelled = run.join("stop").try_exists().unwrap();
            let doc = &app.documents[0];
            let (scope, busy, granted) = {
                let auth = app.authorization.borrow();
                let c = &auth.compute;
                assert!(c.issue.is_none() && c.herdr.is_none());
                (
                    c.scope.clone(),
                    c.busy || auth.request.is_some(),
                    c.projects.clone(),
                )
            };
            if let Some(scope) = scope.filter(|_| !busy) {
                assert!(scope.origin == expected.origin && scope.loom_id == expected.loom_id);
                assert!(expected
                    .device_id
                    .as_ref()
                    .is_none_or(|id| id == &scope.device_id));
                assert!(granted.is_none() || granted.as_ref() == Some(&projects));
                if cancelled && granted.is_some() {
                    compute::joint_choice(doc.window.0, &doc.state, &scope, None);
                } else if !cancelled
                    && !acted
                    && phase == "initial"
                    && run.join("ui-grant").is_file()
                {
                    assert_eq!(fs::read_dir(&projects).unwrap().count(), 1);
                    assert_eq!(fs::read_dir(projects.join("build")).unwrap().count(), 0);
                    compute::joint_choice(doc.window.0, &doc.state, &scope, Some(projects.clone()));
                    acted = true;
                } else if !cancelled
                    && !acted
                    && phase == "resume"
                    && run.join("ui-revoke").is_file()
                {
                    compute::joint_choice(doc.window.0, &doc.state, &scope, None);
                    acted = true;
                }
            }
            if !busy && (cancelled || run.join(exit).is_file()) {
                if !cancelled {
                    assert_eq!(granted.is_some(), phase == "initial");
                    assert_eq!(acted, phase != "recheck");
                }
                application::request_exit(doc.window.0, &doc.state).unwrap();
                assert!(app.close_requested());
                app.collect_closed();
                app.shutdown();
                assert!(app.error.is_none() && app.exit_committed);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
}
