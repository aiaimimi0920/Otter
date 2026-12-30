//! No real picker, device, identity or network. Keep the normal hidden-HWND command and popup targeting fences.
use super::super::{settings::Snapshot, tests::window};
use super::*;

#[test]
fn worker_status_is_localized_without_displaying_protocol_strings() {
    use crate::ui_text::{text_for, DisplayLanguage::*};
    for code in [
        "disabled",
        "preparing",
        "installing",
        "connecting",
        "connected",
        "updating",
        "busy",
        "restored",
        "failed",
        "offline",
    ] {
        let key = status_key(code);
        assert_eq!(key, format!("integration-compute-{code}"));
        let en = text_for(English, key);
        let zh = text_for(SimplifiedChinese, key);
        assert_ne!(en, code);
        assert_ne!(zh, en);
    }
    assert_eq!(status_key("unexpected"), status_key("failed"));
}

fn connect(state: &State) -> Arc<Scope> {
    let scope = Arc::new(Scope {
        origin: "https://loom.example".into(),
        loom_id: format!("loom-{}", "a".repeat(64)),
        device_id: "device:one".into(),
    });
    let mut auth = state.authorization.borrow_mut();
    auth.connected = true;
    auth.origin = Some(scope.origin.clone());
    auth.loom_id = Some(scope.loom_id.clone());
    auth.compute.scope = Some(scope.clone());
    scope
}

#[test]
fn explicit_folder_grants_only_projects_and_picker_cancel_does_not_queue() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        choose_with(window.0, &state, PROJECTS, |_| panic!("not connected")).unwrap();
        let scope = connect(&state);
        assert!(crate::desktop::application::handles(PROJECTS));
        assert!(!allowed(&state.authorization.borrow(), HERDR));
        choose_with(window.0, &state, PROJECTS, |_| Ok(None)).unwrap();
        assert!(!state.file_dialog.get());
        assert!(state.authorization.borrow().request.is_none());

        let root = PathBuf::from("C:/Projects");
        choose_with(window.0, &state, PROJECTS, |target| {
            assert!(state.file_dialog.get());
            assert!(target == scope.as_ref());
            Ok(Some(root.clone()))
        })
        .unwrap();
        choose_with(window.0, &state, PROJECTS, |_| panic!("duplicate")).unwrap();
        let Some(Request::Compute(change)) = state.authorization.borrow_mut().request.take() else {
            panic!("missing consent")
        };
        assert!(Arc::ptr_eq(&change.scope, &scope));
        assert!(matches!(change.choice, Choice::Projects(path) if path == root));
    }
}

#[test]
fn a_replaced_session_invalidates_open_menus_and_picker_results_even_at_the_same_origin() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        connect(&state);
        let menu = Snapshot::capture(&state);
        assert!(menu.same_inputs(&state));
        let result = choose_with(window.0, &state, PROJECTS, |_| {
            connect(&state);
            Ok(Some("C:/Projects".into()))
        });
        assert!(result.is_err());
        assert!(!menu.same_inputs(&state));
        assert!(state.authorization.borrow().request.is_none());
    }
}

#[test]
fn herdr_needs_a_separate_config_and_full_revocation_is_available_when_disconnected() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        connect(&state);
        let projects = PathBuf::from("C:/Projects");
        let config = PathBuf::from("C:/Private/herdr.toml");
        state.authorization.borrow_mut().compute.projects = Some(projects.clone());
        choose_with(window.0, &state, HERDR, |_| Ok(Some(config.clone()))).unwrap();
        let Some(Request::Compute(change)) = state.authorization.borrow_mut().request.take() else {
            panic!("missing Herdr consent")
        };
        assert!(
            matches!(change.choice, Choice::Herdr {projects: root, config: Some(path)} if root == projects && path == config)
        );
        state.authorization.borrow_mut().compute.herdr = Some(config);
        execute(window.0, &state, REMOVE_HERDR).unwrap();
        let Some(Request::Compute(change)) = state.authorization.borrow_mut().request.take() else {
            panic!("missing Herdr revocation")
        };
        assert!(
            matches!(change.choice, Choice::Herdr {projects: root, config: None} if root == projects)
        );
        state.authorization.borrow_mut().connected = false;
        assert!(!allowed(&state.authorization.borrow(), HERDR));
        assert!(!allowed(&state.authorization.borrow(), PROJECTS));
        execute(window.0, &state, REVOKE).unwrap();
        let Some(Request::Compute(change)) = state.authorization.borrow_mut().request.take() else {
            panic!("missing revocation")
        };
        assert!(matches!(change.choice, Choice::Revoke));
    }
}
