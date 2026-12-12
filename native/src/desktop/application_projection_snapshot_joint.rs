//! Inject only synthetic UTF-16 and the explicit device choice. The actual
//! paste worker, committed pin, delivery job and receiver menu own the data.
use super::*;
use crate::desktop::{context_menu, open_job, paste_input};
use ui::sender::card;

const TEXT: &str = "Otter 文本卡\nsecond line 42";

pub(super) unsafe fn paste(app: &mut Application) {
    let doc = &app.documents[0];
    let input = paste_input::Snapshot::Text(TEXT.encode_utf16().collect());
    paste_input::deliver(doc.window.0, &doc.state, input, true).unwrap();
    assert!(doc.state.open_job.borrow().is_some());
    open_job::finish(doc.window.0, &doc.state, true);
    let pins = doc.state.new_pin.borrow_mut().take().unwrap();
    app.add_prepared(pins, false).unwrap();
    assert_eq!(app.documents.len(), 2);
    app.start_checkpoint_with(&mut |_, _, message, warning| assert!(!warning, "{message}"));
    settle(app);
    assert!(app.projection_sender_scope().is_some());
}

unsafe fn enabled(state: &State, command: usize) {
    let menu = context_menu::build(state).unwrap();
    let flags = GetMenuState(menu.0, command as u32, MF_BYCOMMAND);
    assert_ne!(flags, u32::MAX, "missing card command");
    assert_eq!(flags & (MF_GRAYED | MF_DISABLED).0, 0);
}

pub(super) unsafe fn queue(app: &Application, index: usize) {
    let state = &app.documents[1].state;
    enabled(state, card::SEND);
    let consent = card::joint_consent(state);
    assert!(consent.matches(state));
    assert!(consent.text.as_deref() == Some(TEXT));
    assert!(card::joint_copy_text(state).is_none());
    // Do not open the target picker or a modal prompt on the operator's desktop.
    let mut view = app.authorization.borrow_mut();
    assert!(ui::sender::enabled(&view, &state.unit_id, index));
    let target = ui::sender::Selection {
        unit: state.unit_id.clone(),
        directory: view.targets.directory.clone().unwrap(),
        index,
    };
    view.request = Some(ui::Request::SendSnapshot(Box::new(card::Transfer {
        target,
        consent,
    })));
}

pub(super) unsafe fn finish(
    mut app: Application,
    f: &fixture::Fixture,
    first: &Binding,
    journal: &[u8],
) {
    let state = &app.documents[1].state;
    assert_eq!(first.unit(), state.unit_id.as_str());
    assert_eq!(first.target(), Some(f.target.as_str()));
    assert!(first.envelope().snapshot_only());
    assert!(app.projection_sender.updates.wake.is_some());
    f.publish(
        "created.json",
        &json!({
            "envelope":first.envelope(), "revision":first.revision(),
            "digest":first.digest(), "snapshotOnly":true
        }),
    );

    // Edit before collecting the remote receipt: even the first poll must
    // read only the original association, not prepare a new PNG.
    use crate::viewport::Point;
    assert!(state
        .canvas
        .borrow_mut()
        .editor
        .redact_rectangles(&[(Point { x: 1.0, y: 1.0 }, Point { x: 16.0, y: 14.0 })])
        .unwrap());
    assert!(card::joint_consent(state).text.is_none());
    f.wait("accepted");
    cycle(&mut app, f);
    let linked = binding(&app);
    assert!(linked.linked());
    assert_eq!(linked.envelope(), first.envelope());
    assert_eq!(linked.revision(), 1);
    assert_eq!(linked.digest(), first.digest());
    assert!(app.projection_sender_inclusion(&linked));

    // A linked snapshot must have neither a next poll nor a collaboration
    // target. Force the usual scheduler to run on a second local change.
    let state = &app.documents[1].state;
    assert!(app
        .projection_source_targets(&state.unit_id, &f.origin)
        .is_empty());
    state
        .canvas
        .borrow_mut()
        .replace_image(Image {
            width: 32,
            height: 32,
            pixels: [0, 255, 0, 255].repeat(32 * 32).into(),
        })
        .unwrap();
    app.projection_sender.updates.make_due();
    process(&mut app, f);
    assert!(matches!(app.projection_sender.phase, Phase::Idle));
    assert!(app.projection_sender.updates.wake.is_none());
    assert!(!app.remote_sessions.projection_pending());
    assert!(binding(&app) == linked);
    assert!(std::fs::read(f.profile.join("projection-sender.json")).unwrap() == journal);
    app.shutdown();
    drop(app);
    drain_messages();
    f.publish(
        "snapshot.json",
        &json!({"revision":linked.revision(),"linked":linked.linked(),"noUpdates":true}),
    );
}

pub(super) unsafe fn verify_copy(state: &State, row: &Value) {
    enabled(state, card::COPY);
    assert!(card::joint_copy_text(state).as_deref() == Some(TEXT));
    assert!(card::joint_consent(state).text.is_none());
    let image = crate::desktop::session_image::inline(
        row["src"].as_str().unwrap(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let canvas = state.canvas.borrow();
    let shown = canvas.image.as_ref().unwrap();
    assert_eq!((image.width, image.height), (shown.width, shown.height));
    assert!(image.pixels[..] == shown.pixels[..]);
    // Text is flattened into pixels as well as being offered for manual copy.
    assert!(image
        .pixels
        .chunks_exact(4)
        .any(|p| p != &image.pixels[..4]));
}
