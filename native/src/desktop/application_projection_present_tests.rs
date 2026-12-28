//! Post-save presentation and confirmation identity; all windows/configurations belong to the fixture.
use super::*;

#[test]
fn projection_present_first_frame_binds_empty_rulers_without_invalidating_saved_pixels() {
    use crate::desktop::{
        application::projection::receive::present::Visual, document_window::DocumentWindow,
        workspace_window_fixture,
    };
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        let image = crate::image_decode::Image {
            width: 8,
            height: 8,
            pixels: [17, 83, 211, 255].repeat(64).into(),
        };
        let state = State::new(Some(image), true).unwrap();
        // A private desktop can occlude DXGI. Use the real software HWND submission, not a synthetic paint counter.
        state.canvas.borrow_mut().software_renderer = true;
        let doc =
            DocumentWindow::create(workspace_window_fixture::register(), state, false).unwrap();
        assert!(!IsWindowVisible(doc.window.0).as_bool());
        let visual = Visual::capture(&doc).unwrap();
        {
            let c = doc.state.canvas.borrow();
            assert!(!c.ruler.list.current(&c.editor));
            assert_eq!(c.confirmed_paints, 0);
        }
        visual.present(&doc).unwrap();
        assert!(IsWindowVisible(doc.window.0).as_bool());
        let first = doc.state.canvas.borrow().confirmed_paints;
        assert!(first > 0);
        {
            let c = doc.state.canvas.borrow();
            assert!(c.ruler.list.current(&c.editor));
        }
        // An explicit repeat needs a fresh submission even when no pixels changed.
        visual.present(&doc).unwrap();
        let mut c = doc.state.canvas.borrow_mut();
        let confirmed = c.confirmed_paints;
        assert!(confirmed > first);
        c.normal_opacity = 0.5;
        drop(c);
        assert!(
            visual.present(&doc).is_err(),
            "a real output change must still invalidate the proof"
        );
        assert_eq!(doc.state.canvas.borrow().confirmed_paints, confirmed);
    });
}

unsafe fn prevented(mode: u8) {
    let _serial = crate::loom_bridge_client::tests::execution_job::SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _com = Apartment::new().unwrap();
    let mut fixture = Fixture::new();
    menu_receive(&mut fixture);
    let journal = fixture.journal();
    checkpoint(&mut fixture.app);
    let doc = fixture
        .app
        .documents
        .iter()
        .find(|doc| doc.state.unit_id.as_str() == fixture.ticket().unit())
        .unwrap();
    match mode {
        0 => doc.state.canvas.borrow_mut().window_opacity = 0.0,
        1 => doc.state.group_hidden.set(true),
        2 => {
            let _ = ShowWindow(doc.window.0, SW_SHOWNOACTIVATE);
            SendMessageW(doc.window.0, WM_PAINT, None, None);
            assert!(doc.state.canvas.borrow().confirmed_paints > 0);
            let _ = ShowWindow(doc.window.0, SW_HIDE);
            doc.state
                .canvas
                .borrow_mut()
                .replace_image(crate::image_decode::Image {
                    width: 1,
                    height: 1,
                    pixels: vec![0, 0, 0, 255].into(),
                })
                .unwrap();
        }
        3 => fixture
            .app
            .authorization_owner
            .invalidate(&fixture.origin)
            .unwrap(),
        _ => unreachable!(),
    }
    fixture
        .app
        .process_authorization_with_projection(|origin| config(origin, fixture.files.root()));
    assert!(!fixture.app.projection_receive.busy());
    assert_eq!(
        fixture.app.authorization.borrow().projection.status,
        crate::ui_text::text("app-projection-reception-incomplete")
    );
    assert_eq!(fixture.journal(), journal);
    assert!(fixture.unit_present());
}
#[test]
fn projection_present_zero_opacity_cannot_authorize_displayed() {
    unsafe { prevented(0) }
}
#[test]
fn projection_present_hidden_group_cannot_authorize_displayed() {
    unsafe { prevented(1) }
}
#[test]
fn projection_present_old_frame_cannot_authorize_replaced_image() {
    unsafe { prevented(2) }
}
#[test]
fn projection_present_revoked_original_grant_cannot_show_or_report_saved_image() {
    unsafe { prevented(3) }
}

#[test]
fn projection_accept_confirmation_requires_same_arc_and_live_requester_without_borrowing_view() {
    let _serial = crate::loom_bridge_client::tests::execution_job::SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _com = Apartment::new().unwrap();
    unsafe {
        let mut app = application();
        let doc = &app.documents[0];
        let origin = "https://loom.example";
        let entry = Arc::new(png::invitation(origin));
        let mut view = doc.state.authorization.borrow_mut();
        view.origin = Some(origin.into());
        view.projection.entries = vec![entry.clone()];
        drop(view);
        ui::accept::confirm_with(doc.window.0, &doc.state, ui::ACCEPT_BASE, |_| false).unwrap();
        assert!(app.authorization.borrow().request.is_none());
        assert!(
            ui::accept::confirm_with(doc.window.0, &doc.state, ui::ACCEPT_BASE, |_| {
                doc.state.authorization.borrow_mut().projection.entries[0] =
                    Arc::new((*entry).clone());
                true
            })
            .is_err()
        );
        assert!(app.authorization.borrow().request.is_none());
        ui::accept::confirm_with(doc.window.0, &doc.state, ui::ACCEPT_BASE, |_| true).unwrap();
        assert!(matches!(
            app.authorization.borrow_mut().request.take(),
            Some(Request::Projection(ui::Request::Accept(_)))
        ));
        ui::accept::confirm_with(doc.window.0, &doc.state, ui::ACCEPT_BASE, |_| true).unwrap();
        app.process_authorization_with_projection(|_| {
            panic!("unsafe destination must fail before config/network admission")
        });
        assert!(!app.remote_sessions.projection_pending());
        assert_eq!(
            app.authorization.borrow().projection.status,
            crate::ui_text::text("app-projection-workspace-unsafe")
        );
        app.shutdown();
    }
}
#[test]
fn projection_present_zero_dimensions_do_not_confirm_a_frame_or_create_a_render_target() {
    let _com = Apartment::new().unwrap();
    let mut canvas = crate::desktop::Canvas::new(Some(crate::image_decode::Image {
        width: 1,
        height: 1,
        pixels: vec![0, 0, 0, 255].into(),
    }))
    .unwrap();
    for (width, height) in [(0, 1), (1, 0), (0, 0)] {
        canvas.paint(HWND::default(), width, height, 96).unwrap();
        assert_eq!(canvas.confirmed_paints, 0);
        assert_eq!(canvas.paints, 0);
    }
}
