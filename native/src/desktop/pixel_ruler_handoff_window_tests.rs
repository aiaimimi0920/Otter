//! App-owned shared chrome, real move messages and protected handoff on a private desktop.
use super::*;
#[test]
fn ruler_enter_after_move_keeps_safe_preview_until_host_ready_and_retries_failure() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        for redacted in [false, true] {
            let mut app = visible_app();
            let doc = &app.documents[0];
            let host = doc.window.0;
            let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
            if !redacted {
                assert!(c.editor.undo());
            }
            c.software_renderer = true;
            c.select_tool(crate::editor::Tool::Pan);
            c.viewport.scale = 96. / windows::Win32::UI::HiDpi::GetDpiForWindow(host) as f32;
            c.viewport.origin = Default::default();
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
            let proxy = preview::handle(&doc.state).unwrap();
            doc.state.pin_resize.prepared.set(false);
            preview::SKIP_HOST_DRAW.set(true);
            SendMessageW(
                host,
                WM_SYSKEYDOWN,
                Some(WPARAM(b'R' as usize)),
                Some(LPARAM(1 << 29)),
            );
            assert_eq!(
                preview::HANDOFF_VISIBILITY.take(),
                Some((false, true)),
                "entry must not quarantine the unchanged protected image before host paint"
            );
            assert!(IsWindowVisible(proxy).as_bool() && masked(host));
            assert_eq!(preview::handle(&doc.state), Some(proxy));
            assert!(
                !doc.state.canvas.borrow().ruler.enabled,
                "failed handoff remains retryable"
            );
            SendMessageW(
                host,
                WM_SYSKEYDOWN,
                Some(WPARAM(b'R' as usize)),
                Some(LPARAM(1 << 29)),
            );
            assert_eq!(preview::HANDOFF_VISIBILITY.take(), Some((false, true)));
            assert!(doc.state.canvas.borrow().ruler.enabled);
            assert!(!preview::active(&doc.state) && !masked(host));
            // This HWND is the application's shared border, not a disposable
            // preview window. It must survive with its image center clipped.
            assert!(IsWindow(Some(proxy)).as_bool() && IsWindowVisible(host).as_bool());
            assert_ne!(
                GetWindowLongPtrW(proxy, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize,
                0
            );
            let mut bounds = RECT::default();
            GetClientRect(proxy, &mut bounds).unwrap();
            let region = CreateRectRgn(0, 0, 0, 0);
            assert_ne!(GetWindowRgn(proxy, region).0, 0);
            assert!(!PtInRegion(region, bounds.right / 2, bounds.bottom / 2).as_bool());
            let _ = DeleteObject(region.into());
            let _ = UpdateWindow(host);
            let c = doc.state.canvas.borrow();
            let p = c
                .ruler_strip(desktop::ruler_surface::Strip {
                    x: 20,
                    y: 20,
                    w: 1,
                    h: 1,
                })
                .unwrap()
                .pixels
                .to_vec();
            assert_eq!(
                p,
                if redacted {
                    vec![64, 64, 64, 255]
                } else {
                    vec![31, 77, 95, 255]
                }
            );
            drop(c);
            assert!(doc.state.error.borrow().is_none());
            app.shutdown();
        }
    });
}
