//! Continuous/intermittent wheels on translucent pins share one visible frame; idle must not restore a second pixel copy.
use super::*;
use desktop::pin_window::{animation, preview, stationary};
#[path = "pixel_ruler_handoff_window_tests.rs"]
mod ruler;

unsafe fn masked(hwnd: HWND) -> bool {
    let region = CreateRectRgn(0, 0, 0, 0);
    let result = GetWindowRgn(hwnd, region) == NULLREGION;
    let _ = DeleteObject(region.into());
    result
}

#[test]
fn parked_pin_hands_composite_to_host_before_annotation_press() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        for redact in [false, true] {
            let mut app = visible_app();
            let doc = &app.documents[0];
            let host = doc.window.0;
            let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
            c.software_renderer = true;
            c.viewport.scale = 1.;
            if !redact {
                assert!(c.editor.undo());
                c.select_tool(crate::editor::Tool::Rectangle);
                let p = |x, y| crate::viewport::Point { x, y };
                assert!(c.pointer_down(p(10., 10.)));
                c.pointer_move(p(31., 31.));
                assert!(c.pointer_up(p(31., 31.)));
            }
            c.select_tool(crate::editor::Tool::Select);
            c.selected = None;
            c.selection_enabled = true;
            c.viewport.origin = Default::default();
            c.viewport.scale = 96. / windows::Win32::UI::HiDpi::GetDpiForWindow(host) as f32;
            *doc.state.canvas.borrow_mut() = c;
            app.sync_workspace_chrome(true);
            let doc = &app.documents[0];
            SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
            SetWindowPos(
                host,
                None,
                300,
                240,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            SendMessageW(host, WM_EXITSIZEMOVE, None, None);
            assert!(stationary::active(&doc.state) && preview::fresh(&doc.state) && masked(host));
            let ring = preview::handle(&doc.state).unwrap();
            let mut p = POINT { x: 11, y: 20 };
            assert!(ClientToScreen(host, &mut p).as_bool());
            let pack = |p: POINT| Some(LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16)));
            assert_eq!(
                SendMessageW(host, WM_NCHITTEST, None, pack(p)).0,
                HTCLIENT as isize
            );
            assert!(ScreenToClient(ring, &mut p).as_bool());
            if redact {
                doc.state.pin_animation.clear_click();
                doc.state.pin_resize.prepared.set(false);
                preview::SKIP_HOST_DRAW.set(true);
                SendMessageW(ring, WM_RBUTTONDOWN, Some(WPARAM(2)), pack(p));
                preview::SKIP_HOST_DRAW.set(false);
                assert!(preview::active(&doc.state) && masked(host));
                assert!(!doc.state.pin_animation.has_click());
                doc.state.error.borrow_mut().take();
            }
            SendMessageW(ring, WM_LBUTTONDOWN, Some(WPARAM(1)), pack(p));
            assert!(
                !preview::active(&doc.state) && !masked(host) && IsWindowVisible(host).as_bool()
            );
            assert!(doc.state.canvas.borrow().selected_index().is_some());
            if redact {
                let _ = UpdateWindow(host);
                let c = doc.state.canvas.borrow();
                let strip = |x, y| {
                    c.ruler_strip(desktop::ruler_surface::Strip { x, y, w: 1, h: 1 })
                        .unwrap()
                        .pixels
                        .to_vec()
                };
                assert_eq!(
                    strip(20, 20),
                    [64, 64, 64, 255],
                    "revealed host must contain the mask"
                );
                assert_eq!(
                    strip(55, 55),
                    [31, 77, 95, 255],
                    "uncovered synthetic reference pixel"
                );
            }
            SendMessageW(host, WM_LBUTTONUP, None, pack(POINT { x: 11, y: 20 }));
            app.shutdown();
        }
    });
}
#[test]
fn shared_border_releases_clipped_old_mosaic_only_after_submitting_new_pixels() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = visible_app();
        let doc = &app.documents[0];
        let host = doc.window.0;
        let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
        c.select_tool(crate::editor::Tool::Pan);
        c.viewport.scale = 96. / windows::Win32::UI::HiDpi::GetDpiForWindow(host) as f32;
        c.viewport.origin = Default::default();
        *doc.state.canvas.borrow_mut() = c;
        app.sync_workspace_chrome(true);
        let doc = &app.documents[0];
        preview::OBSERVE_RING.set(true);
        let begin = || {
            SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
            let (clipped, colors) = preview::RING_SUBMIT.take().expect("shared ULW frame");
            assert!(clipped, "previous complete bitmap exposed before ULW");
            colors
        };
        let a = begin();
        assert_ne!(a[0], a[1]);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        animation::stop(host, &doc.state);
        doc.state
            .canvas
            .borrow_mut()
            .editor
            .translate(0, crate::viewport::Point { x: 27., y: 0. })
            .unwrap();
        assert_eq!(begin(), [a[1], a[0]]);
        SetWindowPos(
            host,
            None,
            300,
            240,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        assert!(stationary::active(&doc.state) && preview::fresh(&doc.state) && masked(host));
        preview::OBSERVE_RING.set(false);
        app.shutdown();
    });
}

#[test]
fn translucent_idle_reuses_one_frame_and_refreshes_opacity_without_blocking_save() {
    unsafe {
        for backend in [
            None,
            Some(desktop::render_commands::SOFTWARE),
            Some(desktop::render_commands::COMPATIBILITY),
        ] {
            let (mut app, warmup) = refresh_tests::zoom_app(backend);
            let doc = &app.documents[0];
            let host = doc.window.0;
            {
                let mut canvas = doc.state.canvas.borrow_mut();
                canvas.pinned = true;
                canvas.tool = crate::editor::Tool::Pan;
                canvas
                    .replace_image(desktop::image::Image {
                        width: 8,
                        height: 8,
                        pixels: [20, 80, 160, 255].repeat(64).into(),
                    })
                    .unwrap();
                canvas.normal_opacity = 0.5;
                canvas.window_opacity = 0.5;
            }
            if let Some(command) = backend {
                desktop::render_commands::execute(host, &doc.state, command).unwrap();
            }
            desktop::pin_window::fit(host, &doc.state);
            let _ = UpdateWindow(host);
            drop(warmup);
            app.sync_workspace_chrome(true);
            let doc = &app.documents[0];
            let choice = doc.state.canvas.borrow().render_choice();
            let paints = doc.state.canvas.borrow().paints;
            let border = border_handle(&app.chrome.ui, 0);
            for delta in [120i16, -120, 120, -120] {
                desktop::pin_window::wheel(
                    host,
                    &doc.state,
                    WPARAM((delta as u16 as usize) << 16),
                    LPARAM(280 | (220 << 16)),
                );
                assert_eq!(preview::handle(&doc.state), Some(border));
                assert!(masked(host));
                animation::settle_after_idle(host, &doc.state);
                assert!(stationary::active(&doc.state));
                assert!(
                    !animation::busy(&doc.state),
                    "a static retained frame must not block autosave"
                );
                assert_eq!(preview::handle(&doc.state), Some(border));
                assert!(
                    masked(host),
                    "idle exposed a second copy of translucent pixels"
                );
                assert_eq!(
                    doc.state.canvas.borrow().paints,
                    paints,
                    "idle must not redraw and expose another backend"
                );
            }
            doc.state.canvas.borrow_mut().normal_opacity = 0.3;
            doc.state.canvas.borrow_mut().window_opacity = 0.3;
            let _ = InvalidateRect(Some(host), None, false);
            let _ = UpdateWindow(host);
            assert!(preview::fresh(&doc.state));
            assert!(masked(host));
            assert_eq!(preview::handle(&doc.state), Some(border));
            assert_eq!(doc.state.canvas.borrow().render_choice(), choice);
            assert!(
                doc.state.error.borrow().is_none(),
                "{:?}",
                doc.state.error.borrow()
            );
            let _ = ShowWindow(host, SW_HIDE);
            assert!(!preview::active(&doc.state));
            let _ = ShowWindow(host, SW_SHOWNOACTIVATE);
            assert!(
                !masked(host),
                "show must not leave a masked host with no retained frame"
            );
            app.shutdown();
        }
    }
}

#[test]
fn hiding_chrome_restores_parked_content_before_hiding_decorations() {
    unsafe {
        let mut app = visible_app();
        let doc = &app.documents[0];
        let host = doc.window.0;
        {
            let mut canvas = doc.state.canvas.borrow_mut();
            canvas.pinned = true;
            canvas.tool = crate::editor::Tool::Pan;
            canvas
                .replace_image(desktop::image::Image {
                    width: 8,
                    height: 8,
                    pixels: [20, 80, 160, 255].repeat(64).into(),
                })
                .unwrap();
            canvas.normal_opacity = 0.5;
            canvas.window_opacity = 0.5;
        }
        desktop::pin_window::fit(host, &doc.state);
        desktop::pin_window::wheel(
            host,
            &doc.state,
            WPARAM(120 << 16),
            LPARAM(280 | (220 << 16)),
        );
        animation::settle_after_idle(host, &doc.state);
        assert!(stationary::active(&doc.state));
        window::hide(&app.chrome.ui);
        assert!(!preview::active(&doc.state));
        assert!(!masked(host));
        assert!(IsWindowVisible(host).as_bool());
        assert!(
            doc.state.error.borrow().is_none(),
            "{:?}",
            doc.state.error.borrow()
        );
        app.shutdown();
    }
}

#[test]
fn shared_border_begin_submit_failure_rolls_back_without_exposing_old_mosaic() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = visible_app();
        let doc = &app.documents[0];
        let host = doc.window.0;
        let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
        c.select_tool(crate::editor::Tool::Pan);
        c.viewport.scale = 96. / windows::Win32::UI::HiDpi::GetDpiForWindow(host) as f32;
        c.viewport.origin = Default::default();
        *doc.state.canvas.borrow_mut() = c;
        let _ = InvalidateRect(Some(host), None, false);
        SendMessageW(host, WM_PAINT, None, None);
        app.sync_workspace_chrome(true);
        let doc = &app.documents[0];
        let border = border_handle(&app.chrome.ui, 0);
        let strip = |x| {
            doc.state
                .canvas
                .borrow()
                .ruler_strip(desktop::ruler_surface::Strip {
                    x,
                    y: 20,
                    w: 1,
                    h: 1,
                })
                .unwrap()
                .pixels
                .to_vec()
        };
        let initial = [strip(20), strip(47)];
        assert_ne!(initial[0], initial[1]);

        preview::OBSERVE_RING.set(true);
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        let (_, first) = preview::RING_SUBMIT.take().expect("shared ULW frame");
        assert_ne!(first[0], first[1]);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        animation::stop(host, &doc.state);
        preview::OBSERVE_RING.set(false);

        doc.state
            .canvas
            .borrow_mut()
            .editor
            .translate(0, crate::viewport::Point { x: 27., y: 0. })
            .unwrap();
        preview::FAIL_SUBMIT.with(|fail| fail.set(true));
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        assert!(!preview::FAIL_SUBMIT.with(|fail| fail.get()));
        assert!(!preview::active(&doc.state));
        assert!(!masked(host));
        assert!(doc.state.error.borrow().is_some());
        assert!(!border::has_content(&app.chrome.ui, border));
        let padding =
            desktop::pin_border_style::width(windows::Win32::UI::HiDpi::GetDpiForWindow(host))
                as i32;
        let region = CreateRectRgn(0, 0, 0, 0);
        assert_ne!(GetWindowRgn(border, region), RGN_ERROR);
        assert!(
            !PtInRegion(region, padding + 20, padding + 20).as_bool(),
            "border center must stay clipped after failed move preview begin"
        );
        let _ = DeleteObject(region.into());
        assert_eq!(
            [strip(20), strip(47)],
            [initial[1].clone(), initial[0].clone()]
        );
        app.shutdown();
    });
}

#[test]
fn parked_refresh_failure_retires_stale_redaction_and_locked_parked_pin_syncs_badge() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = visible_app();
        let doc = &app.documents[0];
        let host = doc.window.0;
        let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
        c.select_tool(crate::editor::Tool::Pan);
        c.viewport.scale = 96. / windows::Win32::UI::HiDpi::GetDpiForWindow(host) as f32;
        c.viewport.origin = Default::default();
        *doc.state.canvas.borrow_mut() = c;
        let _ = InvalidateRect(Some(host), None, false);
        SendMessageW(host, WM_PAINT, None, None);
        app.sync_workspace_chrome(true);
        let doc = &app.documents[0];
        let strip = |x| {
            doc.state
                .canvas
                .borrow()
                .ruler_strip(desktop::ruler_surface::Strip {
                    x,
                    y: 20,
                    w: 1,
                    h: 1,
                })
                .unwrap()
                .pixels
                .to_vec()
        };
        let initial = [strip(20), strip(47)];
        assert_ne!(initial[0], initial[1]);

        // Part 1: Failed parked refresh retires stale pre-edit preview and paints fresh host redaction.
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        assert!(stationary::active(&doc.state));
        doc.state
            .canvas
            .borrow_mut()
            .editor
            .translate(0, crate::viewport::Point { x: 27., y: 0. })
            .unwrap();
        assert!(!preview::fresh(&doc.state));
        preview::FAIL_SUBMIT.with(|fail| fail.set(true));
        preview::SKIP_HOST_DRAW.set(true);
        doc.state.pin_resize.prepared.set(false);
        let _ = InvalidateRect(Some(host), None, false);
        SendMessageW(host, WM_PAINT, None, None);
        assert!(!preview::FAIL_SUBMIT.with(|fail| fail.get()));
        assert!(masked(host) && preview::needs_handoff(&doc.state));
        assert!(!IsWindowVisible(preview::handle(&doc.state).unwrap()).as_bool());
        SendMessageW(host, WM_PAINT, None, None);
        assert!(!preview::active(&doc.state));
        assert!(!stationary::active(&doc.state));
        assert!(!masked(host));
        assert_eq!(
            [strip(20), strip(47)],
            [initial[1].clone(), initial[0].clone()]
        );

        // Part 2: Locking a parked pin invalidates freshness, syncs visible badge, and leaves export unchanged.
        doc.state.error.borrow_mut().take();
        preview::OBSERVE_RING.set(true);
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        let unlocked_badge = preview::BADGE_SUBMIT.take().expect("unlocked corner pixel");
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        assert!(stationary::active(&doc.state));
        let baseline_png = {
            let canvas = doc.state.canvas.borrow();
            desktop::export::style::Snapshot::default()
                .encoded_png(canvas.image.as_ref().unwrap(), &canvas.editor, 1.)
                .unwrap()
        };
        SendMessageW(host, WM_KEYDOWN, Some(WPARAM(b'L' as usize)), None);
        assert!(doc.state.pin_locked.get());
        assert!(
            !preview::fresh(&doc.state),
            "locking a parked pin must invalidate preview freshness before WM_PAINT"
        );
        let _ = InvalidateRect(Some(host), None, false);
        SendMessageW(host, WM_PAINT, None, None);
        assert!(stationary::active(&doc.state) && preview::fresh(&doc.state) && masked(host));
        let locked_badge = preview::BADGE_SUBMIT.take().expect("locked corner pixel");
        assert_ne!(locked_badge, unlocked_badge);
        let locked_png = {
            let canvas = doc.state.canvas.borrow();
            desktop::export::style::Snapshot::default()
                .encoded_png(canvas.image.as_ref().unwrap(), &canvas.editor, 1.)
                .unwrap()
        };
        assert_eq!(locked_png.as_ref(), baseline_png.as_ref());
        desktop::context_menu::execute(host, &doc.state, desktop::group_lock::pin::COMMAND)
            .unwrap();
        let _ = InvalidateRect(Some(host), None, false);
        SendMessageW(host, WM_PAINT, None, None);
        assert!(!doc.state.pin_locked.get());
        assert_eq!(preview::BADGE_SUBMIT.take(), Some(unlocked_badge));
        preview::OBSERVE_RING.set(false);
        app.shutdown();
    });
}
