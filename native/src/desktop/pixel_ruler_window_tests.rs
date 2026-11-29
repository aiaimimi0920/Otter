//! Real menu commands, client/nonclient hover and presentation on a private
//! desktop. The negative HWND coordinate is synthetic, not a display change.
use super::*;
use crate::desktop::{self, context_menu, export, pixel_ruler_hud as hud};
use otter_core::pixel_edge_measure::Surface;
use windows::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};

fn packed(p: POINT) -> LPARAM {
    LPARAM(((p.x as u16 as u32) | ((p.y as u16 as u32) << 16)) as i32 as isize)
}
#[test]
fn private_pin_hover_measures_only_presented_mask_in_export_coordinates() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(false);
        let hwnd = f.owner.0;
        let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
        c.software_renderer = true;
        c.select_tool(crate::editor::Tool::Pan);
        *f.state.canvas.borrow_mut() = c;
        SetWindowPos(
            hwnd,
            None,
            -420,
            80,
            180,
            160,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let paint = || {
            InvalidateRect(Some(hwnd), None, false).ok().unwrap();
            SendMessageW(hwnd, WM_PAINT, None, None);
        };
        paint();
        let menu = context_menu::build(&f.state).unwrap();
        assert_ne!(
            GetMenuState(menu.0, hud::TOGGLE as u32, MF_BYCOMMAND),
            u32::MAX
        );
        drop(menu);
        context_menu::execute(hwnd, &f.state, hud::TOGGLE).unwrap();
        let expected = {
            let c = f.state.canvas.borrow();
            let png = export::style::Snapshot::default()
                .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
                .unwrap();
            let im = export::decode_png(png.to_vec());
            let r = Surface::from_flattened_pbgra(&im.pixels, im.width, im.height)
                .unwrap()
                .measure(20, 20, 0)
                .unwrap();
            assert_eq!(r.size(), [21, 21]);
            (
                r.size(),
                [
                    r.left,
                    r.top,
                    im.width - r.right - 1,
                    im.height - r.bottom - 1,
                ],
            )
        };
        for (browse, zoom) in [(true, 1.), (false, 1.5)] {
            let dpi = GetDpiForWindow(hwnd) as f32;
            {
                let mut c = f.state.canvas.borrow_mut();
                c.select_tool(if browse {
                    crate::editor::Tool::Pan
                } else {
                    crate::editor::Tool::Brush
                });
                c.viewport.origin = crate::viewport::Point {
                    x: -4. * 96. / dpi,
                    y: 2. * 96. / dpi,
                };
                c.viewport.scale = zoom * 96. / dpi;
            }
            let mut p = POINT {
                x: (20. * zoom - 4.) as i32,
                y: (20. * zoom + 2.) as i32,
            };
            let msg = if browse {
                assert!(ClientToScreen(hwnd, &mut p).as_bool());
                assert!(
                    p.x < 0,
                    "fixture must exercise signed nonclient coordinates"
                );
                WM_NCMOUSEMOVE
            } else {
                WM_MOUSEMOVE
            };
            SendMessageW(
                hwnd,
                msg,
                Some(WPARAM(if browse { HTCAPTION as usize } else { 0 })),
                Some(packed(p)),
            );
            paint();
            let r = f
                .state
                .canvas
                .borrow()
                .ruler
                .reading
                .expect("confirmed clean presentation");
            assert_eq!((r.size, r.margins), expected, "browse={browse} zoom={zoom}");
            // Painting the HUD does not feed it back to its own measurement.
            paint();
            assert_eq!(f.state.canvas.borrow().ruler.reading, Some(r));
        }
        let menu = context_menu::build(&f.state).unwrap();
        assert_ne!(
            GetMenuState(menu.0, hud::TOLERANCE as u32, MF_BYCOMMAND),
            u32::MAX
        );
        context_menu::execute(hwnd, &f.state, hud::TOLERANCE).unwrap();
        assert_eq!(f.state.canvas.borrow().ruler.tolerance, 8);
        let mut c = f.state.canvas.borrow_mut();
        c.editor
            .begin(
                crate::editor::Tool::Mosaic,
                crate::viewport::Point { x: 10., y: 10. },
            )
            .unwrap();
        drop(c);
        paint();
        assert!(f.state.canvas.borrow().ruler.reading.is_none());
        SendMessageW(
            hwnd,
            WM_SYSKEYDOWN,
            Some(WPARAM(b'R' as usize)),
            Some(LPARAM(1 << 29)),
        );
        assert!(!f.state.canvas.borrow().ruler.enabled);
        SendMessageW(
            hwnd,
            WM_SYSKEYDOWN,
            Some(WPARAM(b'R' as usize)),
            Some(LPARAM((1 << 29) | (1 << 30))),
        );
        assert!(
            !f.state.canvas.borrow().ruler.enabled,
            "key repeat must not toggle"
        );
        assert!(
            f.state.canvas.borrow().editor.draft().is_some(),
            "toggle cannot cancel redaction"
        );
    });
}
