//! Retired popup commands remain callable internally on private-desktop HWNDs;
//! observe only the view's own immutable frames, never desktop pixels.
use super::*;
use crate::desktop::{
    edit_properties::redaction_output_tests, workspace_window_fixture, Apartment,
};
use std::time::{Duration, Instant};
#[path = "pin_compare_alignment_tests.rs"]
mod alignment;
#[path = "pin_compare_art_tests.rs"]
mod art;
#[path = "pin_compare_hardware_tests.rs"]
mod hardware;
unsafe fn assert_retired_command(app: &mut Application, id: &UnitId, cmd: usize) {
    let state = &document(app, id).unwrap().state;
    let snapshot = menu::Snapshot::capture(app, id);
    let popup = crate::desktop::context_menu::build(state).unwrap();
    snapshot.append(popup.0).unwrap();
    assert_eq!(GetMenuState(popup.0, cmd as u32, MF_BYCOMMAND), u32::MAX);
    assert!(!snapshot.execute(app, id, cmd).unwrap());
    assert!(app.pin_layout.comparison.is_none());
}

unsafe fn click(app: &mut Application, id: &UnitId, cmd: usize, enabled: bool) {
    let doc = document(app, id).unwrap();
    SendMessageW(
        doc.window.0,
        WM_CONTEXTMENU,
        Some(WPARAM(doc.window.0 .0 as usize)),
        Some(LPARAM(0x100010)),
    );
    let pending = doc.state.frozen_library.borrow_mut().menu.take();
    if let Some(request) = pending {
        assert_eq!(&request.origin, id);
    } else {
        assert!(
            !enabled && !display_snapshot::ready(&doc.state),
            "only an unsettled display may reject the menu before construction: enabled={enabled}"
        );
    }
    let snapshot = menu::Snapshot::capture(app, id);
    let popup = crate::desktop::context_menu::build(&doc.state).unwrap();
    snapshot.append(popup.0).unwrap();
    assert_eq!(GetMenuState(popup.0, cmd as u32, MF_BYCOMMAND), u32::MAX);
    if enabled {
        assert!(snapshot.execute(app, id, cmd).unwrap());
    } else {
        assert!(snapshot.execute(app, id, cmd).is_err());
    }
}
// A memory DC backed solely by a synthetic bitmap: never read an HWND or screen DC.
unsafe fn wipe_samples(v: &view::View) -> [COLORREF; 2] {
    let dc = CreateCompatibleDC(None);
    let image = CreateBitmap(64, 64, 1, 32, None);
    assert!(!dc.is_invalid() && !image.is_invalid());
    let old = SelectObject(dc, image.into());
    v.paint(
        dc,
        RECT {
            right: 64,
            bottom: 64,
            ..Default::default()
        },
    );
    let result = [GetPixel(dc, 2, 2), GetPixel(dc, 48, 2)];
    SelectObject(dc, old);
    let _ = DeleteObject(image.into());
    let _ = DeleteDC(dc);
    result
}
unsafe fn ready(window: &Window) {
    let h = window.route.hwnd.get().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        SendMessageW(h, WM_TIMER, Some(WPARAM(1)), None);
        let view = window.route.view.borrow();
        let v = view.as_ref().unwrap();
        assert!(!v.failed);
        if v.frames.is_some() {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
#[test]
fn retake_uses_volatile_area_restores_pins_and_compares_committed_pixels() {
    use crate::desktop::{canvas::CaptureSource, capture_monitors, image::Image};
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::tests::pins();
        let count = app.documents.len();
        let handles = [app.documents[1].window.0, app.documents[2].window.0];
        let visible = || handles.map(|h| IsWindowVisible(h).as_bool());
        let id = app.documents[1].state.unit_id.clone();
        let mut canvas = redaction_output_tests::fixture(true);
        let mut source = CaptureSource::from_session(
            r#"{"dynamicRange":"sdr","bitDepth":8,"colorSpace":"srgb"}"#,
        )
        .unwrap();
        canvas.attach_capture(Some(source.clone()));
        *app.documents[1].state.canvas.borrow_mut() = canvas;
        app.sync_workspace_chrome(true);
        app.sync_capture_windows();
        assert!(retake::Choice::capture(&app, &id).is_none());
        let monitors = capture_monitors::snapshot().unwrap();
        let [x, y, ..] = monitors[0];
        let last = crate::capture_last_region::Last::new([x, y, x + 64, y + 64], monitors).unwrap();
        source.repeat = Some(capture_monitors::RepeatArea::bind(&last).unwrap());
        app.documents[1]
            .state
            .canvas
            .borrow_mut()
            .attach_capture(Some(source));
        let old = retake::Choice::capture(&app, &id).unwrap();
        let popup = crate::desktop::context_menu::build(&app.documents[1].state).unwrap();
        menu::Snapshot::capture(&app, &id).append(popup.0).unwrap();
        assert_eq!(GetMenuState(popup.0, RETAKE as u32, MF_BYCOMMAND), u32::MAX);
        assert_eq!(visible(), [true; 2]);
        let mut tried = false;
        assert!(old
            .open(&mut app, &old, |_, _, _, _| {
                tried = true;
                assert_eq!(visible(), [false; 2]);
                Err(stale())
            })
            .is_err());
        assert!(tried && app.pin_layout.comparison.is_none());
        assert_eq!(visible(), [true; 2]);
        let current = retake::Choice::capture(&app, &id).unwrap();
        old.open(&mut app, &current, |left, top, w, h| {
            assert_eq!((left, top, w, h), (x, y, 64, 64));
            assert_eq!(visible(), [false; 2]);
            Ok(Image {
                width: 64,
                height: 64,
                pixels: [12u8, 34, 56, 255].repeat(4096).into(),
            })
        })
        .unwrap();
        assert_eq!(visible(), [true; 2]);
        assert_eq!(app.documents.len(), count);
        {
            let win = app.pin_layout.comparison.as_ref().unwrap();
            ready(win);
            let view = win.route.view.borrow();
            let frames = view.as_ref().unwrap().frames.as_ref().unwrap();
            let i = (16 * 64 + 16) * 4;
            assert_eq!(&frames[0].pixels[i..i + 4], &[64, 64, 64, 255]);
            assert_eq!(&frames[1].pixels[i..i + 4], &[12, 34, 56, 255]);
        }
        app.documents[1]
            .state
            .canvas
            .borrow_mut()
            .editor
            .translate(0, crate::viewport::Point { x: 1., y: 1. })
            .unwrap();
        let changed = retake::Choice::capture(&app, &id).unwrap();
        assert!(old
            .open(&mut app, &changed, |_, _, _, _| panic!(
                "stale menu sampled"
            ))
            .is_err());
        app.shutdown();
    });
}
#[test]
fn comparison_cancels_only_its_own_pointer_gesture() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::tests::pins();
        let other = app.documents[1].window.0;
        let win = Window::open([
            stitch::Source::capture(&app.documents[1].state).unwrap(),
            stitch::Source::capture(&app.documents[2].state).unwrap(),
        ])
        .unwrap();
        let h = win.route.hwnd.get().unwrap();
        let send = |msg| SendMessageW(h, msg, None, Some(LPARAM(20 | (20 << 16))));
        let dragging = || win.route.view.borrow().as_ref().unwrap().drag.is_some();

        send(WM_MBUTTONDOWN);
        assert!(dragging());
        assert_eq!(GetCapture(), h);
        send(WM_LBUTTONUP);
        assert!(dragging(), "unmatched release must not stop panning");
        assert_eq!(GetCapture(), h);
        send(WM_CANCELMODE);
        assert!(!dragging());
        assert!(GetCapture().is_invalid());

        send(WM_MBUTTONDOWN);
        assert_eq!(GetCapture(), h);
        SetCapture(other);
        assert!(!dragging(), "capture loss must retire the draft");
        send(WM_MBUTTONUP);
        send(WM_LBUTTONDOWN);
        assert_eq!(GetCapture(), other);
        assert!(!dragging());
        ReleaseCapture().unwrap();
        drop(win);
        app.shutdown();
    });
}
#[test]
fn two_pin_menu_dispatches_bundled_node_and_presentation_releases_flat_frames() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::tests::pins();
        *app.documents[1].state.canvas.borrow_mut() = redaction_output_tests::fixture(true);
        let id = app.documents[1].state.unit_id.clone();
        let stamp = app.documents[1]
            .state
            .canvas
            .borrow()
            .editor
            .document_stamp();
        app.sync_workspace_chrome(true);
        app.chrome.select_for_test(app.documents[1].window.0);
        click(&mut app, &id, PINS, false);
        app.chrome.select_for_test(app.documents[2].window.0);
        for pin in &app.documents[1..=2] {
            assert_eq!(
                crate::desktop::tool_panel::strip::focus::accent(pin.window.0),
                crate::desktop::pin_border_style::Accent::Editing
            );
        }
        click(&mut app, &id, PINS, true);
        {
            let win = app.pin_layout.comparison.as_ref().unwrap();
            ready(win);
            let view = win.route.view.borrow();
            let frames = view.as_ref().unwrap().frames.as_ref().unwrap();
            let i = (16 * frames[1].width as usize + 16) * 4;
            // The masked grey pixel becomes brighter against white, or darker
            // when the explicit selection order is reversed. Neither input is heat.
            let expected = if frames[0].width == 64 {
                [255, 255, 0, 255]
            } else {
                [255, 0, 255, 255]
            };
            assert_eq!(&frames[1].pixels[i..i + 4], &expected);
        }
        // Separately exercise the presentation layer, not a substitute for node execution.
        let presentation = Window::open([
            stitch::Source::capture(&app.documents[1].state).unwrap(),
            stitch::Source::capture(&app.documents[2].state).unwrap(),
        ])
        .unwrap();
        let win = &presentation;
        ready(win);
        let h = win.route.hwnd.get().unwrap();
        {
            let slot = win.route.view.borrow();
            let v = slot.as_ref().unwrap();
            let frames = v.frames.as_ref().unwrap();
            let color = |i: usize| {
                if frames[i].width == 64 {
                    COLORREF(31 << 16 | 77 << 8 | 95)
                } else {
                    COLORREF(0xffffff)
                }
            };
            assert_eq!(wipe_samples(v), [color(0), color(1)]);
        }
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let send = |msg, w, l| SendMessageW(h, msg, Some(WPARAM(w)), Some(LPARAM(l)));
        send(WM_KEYDOWN, 0x48, 0);
        send(WM_LBUTTONDOWN, 1, 0);
        send(WM_MOUSEMOVE, 1, 0x00200020);
        send(WM_LBUTTONUP, 0, 0x00200020);
        send(WM_MBUTTONDOWN, 0, 0);
        send(WM_MOUSEMOVE, 0, 0x00040008);
        send(WM_MBUTTONUP, 0, 0);
        send(WM_MOUSEWHEEL, 120 << 16, 0);
        send(WM_KEYDOWN, 0x20, 0);
        let leases = {
            let slot = win.route.view.borrow();
            let v = slot.as_ref().unwrap();
            assert!(v.horizontal && v.split > 0. && v.split < 0.5);
            assert_eq!((v.pan, v.zoom, v.blink), ([8, 4], 1.25, Some(true)));
            let f = v.frames.as_ref().unwrap();
            let red = f.iter().find(|f| f.width == 64).unwrap();
            let i = (16 * 64 + 16) * 4;
            assert_eq!(&red.pixels[i..i + 4], &[64, 64, 64, 255]);
            [f[0].pixels.downgrade(), f[1].pixels.downgrade()]
        };
        send(WM_KEYUP, 0x20, 0);
        assert_eq!(win.route.view.borrow().as_ref().unwrap().blink, Some(false));
        assert!(stamp.matches(&app.documents[1].state.canvas.borrow().editor));
        DestroyWindow(app.documents[1].window.0).unwrap();
        let _ = UpdateWindow(h);
        send(WM_CLOSE, 0, 0);
        assert!(win.route.hwnd.get().is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while leases.iter().any(|l| l.upgrade().is_some()) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        app.shutdown();
    });
}
#[test]
fn completed_connected_art_has_no_legacy_before_after_command() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::tests::pins();
        app.documents[2].state.local_art_id = Some("synthetic/compare".to_owned().into());
        let id = app.documents[2].state.unit_id.clone();
        let a = app.documents[1].state.unit_id.clone();
        let link = crate::workspace::Link {
            id: UnitId::parse("compare-link").unwrap(),
            from_unit: a,
            from_port: "output".into(),
            to_unit: id.clone(),
            to_port: "input_image".into(),
        };
        app.workspace.add_link(link).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let image = crate::desktop::image::Image {
            width: 1,
            height: 1,
            pixels: vec![8, 6, 4, 255].into(),
        };
        let png = crate::desktop::export::png_raw(&image, &stop).unwrap();
        let url = crate::loom_base64::encode_png_data_url(&png, &stop).unwrap();
        let raw =
            serde_json::value::to_raw_value(&serde_json::json!({"output_image":url.as_str()}))
                .unwrap();
        app.documents[2]
            .state
            .execution_results
            .borrow_mut()
            .restore_outputs(&raw, &stop)
            .unwrap();
        app.sync_display_frames();
        assert!(display_snapshot::ready(&app.documents[2].state));
        assert_retired_command(&mut app, &id, 0x21e1);
        app.shutdown();
    });
}
