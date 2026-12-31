//! Inspect the actual composed property HWNDs, never the user's screen.
use super::*;
use crate::desktop::{
    edit_properties::{chrome::ruler_tip, DASH, RATIO, STEP},
    strip_theme,
};
use neuro_mini_ui::theme::{Graphite, Preference};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Gdi::GetPixel;
use windows::Win32::UI::Controls::{TTM_GETTEXTW, TTM_GETTOOLINFOW, TTTOOLINFOW};

unsafe fn bounds(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).unwrap();
    r
}

unsafe fn printed(hwnd: HWND) -> impl Fn(i32, i32) -> u32 {
    let r = bounds(hwnd);
    let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: (r.right - r.left) as u32,
        height: (r.bottom - r.top) as u32,
    })
    .unwrap();
    neuro_mini_ui::paint_batch::window(hwnd, dib.dc(), |dc| {
        SendMessageW(hwnd, WM_PRINTCLIENT, Some(WPARAM(dc.0 as usize)), None);
        Ok(())
    })
    .unwrap();
    move |x, y| GetPixel(dib.dc(), x - r.left, y - r.top).0.swap_bytes() >> 8
}

unsafe fn shape(f: &Fixture, tool: Tool) -> HWND {
    f.state.canvas.borrow_mut().select_tool(tool);
    refresh(&f.state);
    neuro_mini_ui::property_window(f.panel.0).unwrap()
}

#[test]
fn line_style_swatches_have_equal_width_and_center_in_both_themes() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let root = shape(&f, Tool::Rectangle);
        let dpi = GetDpiForWindow(root).max(96) as i32;
        let px = |dip: i32| (dip * dpi + 48) / 96;
        for mode in [Preference::Light, Preference::Dark] {
            strip_theme::publish(mode);
            for (index, (raw, strokes)) in [("0", 1), ("1", 3), ("2", 5)].into_iter().enumerate() {
                edit_properties::apply::value(&mut f.state.canvas.borrow_mut(), DASH, Some(raw))
                    .unwrap();
                refresh(&f.state);
                let v = edit_properties::fields::view(&f.state.canvas.borrow()).unwrap();
                let (items, current, _) = edit_properties::dash::choices(v.style.dash());
                assert_eq!(current, index);
                items[current].1.validate().unwrap();
                let button = bounds(property(&f, DASH));
                let pixel = printed(root);
                let y = (button.top + button.bottom) / 2;
                // Only the swatch slot: exclude the separate dropdown caret.
                let xs: Vec<_> = (px(4)..px(32))
                    .filter(|&x| {
                        let green = (pixel(button.left + x, y) >> 8) & 255;
                        match strip_theme::current() {
                            Graphite::Dark => green > 135,
                            Graphite::Light => green < 145,
                        }
                    })
                    .collect();
                let runs = 1 + xs.windows(2).filter(|w| w[1] > w[0] + 1).count();
                assert_eq!(runs, strokes, "{mode:?}: {raw} {xs:?}");
                assert!(!xs.is_empty(), "{mode:?}: {raw}");
                assert!((xs[0] - px(7)).abs() <= 1, "{mode:?}: {raw} {xs:?}");
                assert!(
                    (xs.last().unwrap() + 1 - px(29)).abs() <= 1,
                    "{mode:?}: {raw} {xs:?}"
                );
            }
        }
    });
}

#[test]
fn property_join_and_step_tooltip_follow_the_live_shape_geometry() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        let root = shape(&f, Tool::Rectangle);
        let popup = ruler_tip::tooltip(root).unwrap();
        let mut info = TTTOOLINFOW {
            cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
            hwnd: root,
            uId: ruler_tip::TOOL,
            ..Default::default()
        };
        let arg = Some(LPARAM(&mut info as *mut _ as isize));
        for (mode, tool) in [
            (Preference::Light, Tool::Rectangle),
            (Preference::Dark, Tool::Ellipse),
        ] {
            strip_theme::publish(mode);
            assert_eq!(shape(&f, tool), root);
            let r = bounds(root);
            let bar = bounds(f.panel.0);
            let dpi = GetDpiForWindow(root).max(96) as i32;
            assert_ne!(SendMessageW(popup, TTM_GETTOOLINFOW, None, arg).0, 0);
            assert_eq!(info.rect.right, bounds(property(&f, STEP)).left - r.left);
            assert_eq!(info.rect.right - info.rect.left, (22 * dpi + 48) / 96);
            let mut text = [0u16; 128];
            info.lpszText = windows::core::PWSTR(text.as_mut_ptr());
            SendMessageW(popup, TTM_GETTEXTW, Some(WPARAM(text.len())), arg);
            let len = text.iter().position(|&ch| ch == 0).unwrap();
            assert_eq!(
                String::from_utf16_lossy(&text[..len]),
                crate::ui_text::text("edit-step")
            );
            info.lpszText = windows::core::PWSTR::null();
            let left = r.left.max(bar.left);
            let right = r.right.min(bar.right) - 1;
            let colors = strip_theme::current().colors();
            assert!(r.bottom == bar.top || r.top == bar.bottom);
            for (hwnd, row) in [(root, r), (f.panel.0, bar)] {
                let pixel = printed(hwnd);
                let y = if row.bottom == r.bottom.min(bar.bottom) {
                    row.bottom - 1
                } else {
                    row.top
                };
                assert_eq!(pixel(left, y), colors.edge, "{tool:?} {row:?} left");
                assert_eq!(pixel(right, y), colors.edge, "{tool:?} {row:?} right");
                assert_eq!(
                    pixel((left + right) / 2, y),
                    colors.panel,
                    "{tool:?} {row:?}"
                );
            }
        }
        shape(&f, Tool::Line);
        assert_eq!(SendMessageW(popup, TTM_GETTOOLINFOW, None, arg).0, 0);
    });
}

#[test]
fn ratio_columns_leave_a_separate_lock_slot_without_replacing_edits() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let root = shape(&f, Tool::Rectangle);
        let parts = || {
            [0, 1, 2, 3, 4, 5]
                .map(|part| GetDlgItem(Some(root), 0x8000 + i32::from(RATIO) * 8 + part).unwrap())
        };
        let before = parts();
        for tool in [Tool::Rectangle, Tool::Ellipse] {
            shape(&f, tool);
            assert_eq!(parts(), before);
            let lock = bounds(property(&f, RATIO));
            let [width, height, up_l, down_l, up_r, down_r] = before.map(|hwnd| bounds(hwnd));
            let gap = (2 * GetDpiForWindow(root).max(96) as i32 + 48) / 96;
            assert_eq!(up_l.left - lock.right, gap, "{tool:?}");
            assert_eq!(width.right - width.left, height.right - height.left);
            assert!(width.right < height.left);
            for (left, right) in [(up_l, up_r), (down_l, down_r)] {
                assert_eq!(left.right, width.left);
                assert_eq!(height.right, right.left);
                assert_eq!(left.right - left.left, right.right - right.left);
                assert_eq!((left.top, left.bottom), (right.top, right.bottom));
            }
        }
    });
}
