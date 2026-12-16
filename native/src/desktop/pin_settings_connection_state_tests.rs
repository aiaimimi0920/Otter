//! Bind the source to the current Unit; same-named replacements cannot revive existing receipts or invalid sources. Tests write only owned temporary journals.
use super::*;
use crate::projection_delivery::{
    accept::tests::invitation,
    journal::{tests::Directory, Store},
};
use std::sync::Arc;
const ORIGIN: &str = "https://loom.example";
#[test]
fn device_connection_does_not_supply_or_hide_local_commands() {
    use crate::loom_extension_snapshot::Snapshot;
    let state = State::new(None, false).unwrap();
    let projected = || {
        let fields = unsafe { projection_fields::fields(&state, false) }.unwrap();
        assert_eq!(fields.len(), 1);
        let ids: Vec<_> = fields[0].iter().map(|(f, _)| f.id).collect();
        assert!(!ids.contains(&230));
        assert_eq!(
            ids,
            [217, 201, 202, 203, 204, 212, 205, 206, 222, 223, 219, 208, 209, 218]
        );
        let Kind::Label { value, width: 82 } = &fields[0][0].0.kind else {
            panic!("expected Loom status")
        };
        value.clone()
    };
    let disconnected = crate::ui_text::text("pin-disconnected");
    assert_eq!(projected(), disconnected);
    state.authorization.borrow_mut().busy = true;
    assert_eq!(projected(), disconnected);
    state.authorization.borrow_mut().busy = false;
    state.authorization.borrow_mut().request = Some(auth::Request::ProjectionTargets);
    assert_eq!(projected(), disconnected);
    state.authorization.borrow_mut().request = Some(auth::Request::Select(ORIGIN.into()));
    assert_eq!(projected(), crate::ui_text::text("pin-connecting"));
    {
        let mut view = state.authorization.borrow_mut();
        view.connected = true;
        view.loom_name = "Paired fixture".into();
    }
    let paired = projected();
    assert_eq!(paired, "Paired fixture");
    state.authorization.borrow_mut().request = None;
    let catalog = crate::extension_visual::tests::catalog_value();
    state.extensions.borrow_mut().snapshot = Some(Arc::new(
        Snapshot::parse(&serde_json::to_vec(&catalog).unwrap()).unwrap(),
    ));
    let connected = projected();
    assert_eq!(connected, paired);
    assert!(state.authorization.borrow().request.is_none());
}

#[test]
fn presentation_labels_do_not_change_command_identity_but_eligibility_does() {
    let fields = |label, value, enabled, active| {
        vec![vec![(
            Field {
                id: SEND,
                label,
                icon: None,
                kind: Kind::Action {
                    value,
                    width: 80,
                    active,
                },
            },
            enabled,
        )]]
    };
    let source = fields("Send", "Source".into(), true, false);
    let translated = fields("投射", "译文".into(), true, false);
    assert!(projection_fields::same_commands(&source, &translated));
    assert!(!projection_fields::same_commands(
        &source,
        &fields("Send", "Source".into(), false, false)
    ));
    assert!(!projection_fields::same_commands(
        &source,
        &fields("Send", "Source".into(), true, true)
    ));
    assert!(!projection_fields::same_commands(&source, &[]));
}
#[test]
fn source_id_uses_current_unit_and_exit_requires_exact_saved_receipt() {
    unsafe {
        let directory = Directory::new();
        let store = Store::open(&directory.0).unwrap();
        let ticket = Arc::new(store.begin(&invitation(ORIGIN), "device-old").unwrap());
        let mut state = State::new(None, false).unwrap();
        state.authorization.borrow_mut().origin = Some(ORIGIN.into());
        state.authorization.borrow_mut().projection.recovery.saved = vec![ticket.clone()];
        state.authorization.borrow_mut().projection.recovery.entries = vec![ticket.clone()];
        assert!(
            source(&state).is_none(),
            "another Unit must not inherit the global first receipt"
        );
        state.unit_id = crate::workspace_id::UnitId::parse(ticket.unit()).unwrap();
        assert!(source(&state)
            .unwrap()
            .same(&ReceiveSource::Lan(ticket.clone())));
        assert_eq!(unlink(&state), Some(auth::projection::recovery::BASE));
        let fields = projection_fields::fields(&state, true).unwrap();
        let source_field = fields.iter().flatten().find(|(f, _)| f.id == 219).unwrap();
        assert!(
            matches!(&source_field.0.kind, Kind::Label { value, .. } if value == ticket.envelope().projection_id())
        );
        let snapshot = settings::Snapshot::capture(&state);
        state.authorization.borrow_mut().projection.recovery.entries =
            vec![Arc::new(ticket.retry())];
        assert!(!snapshot.same_inputs(&state));
        assert!(unlink(&state).is_none());
        assert!(
            source(&state)
                .unwrap()
                .same(&ReceiveSource::Lan(ticket.clone())),
            "pending cleanup must retain the saved source"
        );
        let fields = projection_fields::fields(&state, true).unwrap();
        assert!(
            !fields
                .iter()
                .flatten()
                .find(|(f, _)| f.id == UNLINK)
                .unwrap()
                .1
        );
        let snapshot = settings::Snapshot::capture(&state);
        state.authorization.borrow_mut().projection.recovery.saved = vec![Arc::new(ticket.retry())];
        assert!(!snapshot.same_inputs(&state));
        state.authorization.borrow_mut().origin = Some("https://other.example".into());
        assert!(source(&state).is_none());
        assert!(state.authorization.borrow().request.is_none());
    }
}

#[test]
fn account_receiver_exposes_source_and_queues_exact_binding_stop() {
    unsafe {
        let scope = serde_json::from_value(serde_json::json!("a".repeat(64))).unwrap();
        let (_, binding) =
            crate::projection_account::tests::scene_tests::fixture(scope, "receive-1");
        let mut state = State::new(None, false).unwrap();
        state.unit_id = crate::workspace_id::UnitId::parse(binding.unit()).unwrap();
        state.authorization.borrow_mut().origin = Some(binding.origin().into());
        state.authorization.borrow_mut().account.bindings = vec![binding.clone()];
        assert_eq!(
            source(&state).unwrap().id(),
            binding.envelope().projection_id()
        );
        state.pin_settings.borrow_mut().open = true;
        state.pin_settings.borrow_mut().connections.receive = true;
        let projection = refresh(&state, &mut state.pin_settings.borrow_mut()).unwrap();
        assert_eq!(projection.status, 0b11000);
        let fields = projection.sections;
        assert!(
            fields
                .iter()
                .flatten()
                .find(|(f, _)| f.id == COPY)
                .unwrap()
                .1
        );
        assert!(
            fields
                .iter()
                .flatten()
                .find(|(f, _)| f.id == UNLINK)
                .unwrap()
                .1
        );
        execute(HWND::default(), &state, UNLINK).unwrap();
        assert!(matches!(state.authorization.borrow_mut().request.take(),
            Some(auth::Request::AccountProjection(request))
                if matches!(*request, auth::account::Request::Stop(ref value) if value == &binding)));
        let snapshot = settings::Snapshot::capture(&state);
        state.authorization.borrow_mut().account.bindings = vec![binding.stop()];
        assert!(!snapshot.same_inputs(&state));
        assert!(source(&state).is_none());
        execute(HWND::default(), &state, UNLINK).unwrap();
        assert!(state.authorization.borrow().request.is_none());
    }
}
