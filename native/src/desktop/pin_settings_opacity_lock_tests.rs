//! Exercise the common page's actual HWNDs and its printed viewport, not desktop pixels.
use super::*;
use crate::desktop::strip_theme;
use windows::Win32::{
    Graphics::{Direct2D::Common::D2D_SIZE_U, Gdi::GetPixel},
    UI::Controls::{DRAWITEMSTRUCT, ODT_BUTTON},
};

unsafe fn bounds(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).unwrap();
    rect
}

#[test]
fn common_actions_wrap_four_by_two_before_the_numeric_editors() {
    use crate::desktop::pin_settings::{
        BORDER, FIT, FLIP_X, FLIP_Y, PIXEL_CRISP, PIXEL_GRID, ROTATE_CCW, ROTATE_CW, WIDTH,
    };
    unsafe {
        let f = Fixture::new();
        let root = open(&f);
        let dpi = GetDpiForWindow(root).max(96) as i32;
        let px = |v| (v * dpi + 48) / 96;
        let first = bounds(field(root, FLIP_X));
        let ids = [
            FLIP_X,
            FLIP_Y,
            ROTATE_CCW,
            ROTATE_CW,
            BORDER,
            FIT,
            PIXEL_CRISP,
            PIXEL_GRID,
        ];
        for (i, id) in ids.into_iter().enumerate() {
            let r = bounds(field(root, id));
            let column = i as i32 % 4;
            assert_eq!(r.left - first.left, px(column * 37), "{id}");
            assert_eq!(r.right - first.left, px(column * 37 + 36), "{id}");
            assert_eq!(r.top - first.top, px(i as i32 / 4 * 30), "{id}");
        }
        assert!(bounds(field(root, WIDTH)).top > bounds(field(root, PIXEL_GRID)).bottom);
    }
}

unsafe fn check_face(viewport: HWND, editor: HWND, button: HWND) {
    let vp = bounds(viewport);
    let edit = bounds(editor);
    let lock = bounds(button);
    let dpi = GetDpiForWindow(viewport).max(96) as i32;
    let px = |v| (v * dpi + 48) / 96;
    assert_eq!(lock.right, vp.right);
    assert_eq!(lock.right - lock.left, px(28));
    assert_eq!(lock.bottom - lock.top, px(28));
    assert_eq!(edit.top - lock.top, px(4));
    assert_eq!(edit.left - vp.left, px(22));
    let id = GetDlgCtrlID(editor);
    let up = bounds(GetDlgItem(Some(viewport), id + 1).unwrap());
    let down = bounds(GetDlgItem(Some(viewport), id + 2).unwrap());
    assert_eq!(up.left, down.left);
    assert_eq!(up.right, down.right);
    assert_eq!(up.top, lock.top);
    assert_eq!(up.bottom, down.top);
    assert_eq!(up.left - edit.right, px(12));
    assert_eq!(up.right - up.left, px(14));
    assert_eq!(lock.left - up.right, px(4) * 2);

    let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: (vp.right - vp.left) as u32,
        height: (vp.bottom - vp.top) as u32,
    })
    .unwrap();
    let dc = dib.dc();
    SendMessageW(viewport, WM_PRINTCLIENT, Some(WPARAM(dc.0 as usize)), None);
    let pixel = |x, y| GetPixel(dc, x - vp.left, y - vp.top).0.swap_bytes() >> 8;
    let panel = strip_theme::current().colors().panel;
    let mid = (lock.top + lock.bottom) / 2;
    let right = lock.left - px(4);
    assert_ne!(pixel(right - 1, mid), panel, "missing number cap");
    for x in right..lock.left {
        assert_eq!(pixel(x, mid), panel, "number face bleeding into the gap");
    }
    let background = pixel(edit.right - 1, mid);
    assert!(
        (edit.right..up.left).any(|x| (edit.top..edit.bottom).any(|y| pixel(x, y) != background)),
        "missing percent unit"
    );

    let mut rc = RECT::default();
    GetClientRect(button, &mut rc).unwrap();
    let item = DRAWITEMSTRUCT {
        CtlType: ODT_BUTTON,
        CtlID: GetDlgCtrlID(button) as u32,
        hwndItem: button,
        hDC: dc,
        rcItem: rc,
        ..Default::default()
    };
    SendMessageW(
        viewport,
        WM_DRAWITEM,
        Some(WPARAM(item.CtlID as usize)),
        Some(LPARAM(&item as *const _ as isize)),
    );
    assert_eq!(GetPixel(dc, px(4), px(14)).0.swap_bytes() >> 8, 0x232d21);
}

#[test]
fn opacity_lock_is_square_separate_and_does_not_steal_percent_steps() {
    unsafe {
        let f = Fixture::new();
        f.state.opacity_floor_locked.set(true);
        let root = open(&f);
        let editor = field(root, settings::OPACITY);
        let viewport = GetParent(editor).unwrap();
        let button = GetDlgItem(Some(viewport), 0x4f4c).unwrap();
        let tooltip = crate::ui_text::text("pin-opacity-lock-tooltip");
        assert_eq!(projection::tooltip(root, button), tooltip);
        strip_theme::samples::check(viewport, "pin-opacity-lock", || {
            check_face(viewport, editor, button)
        });
        enter(&f, editor, "50");
        dispatch(&f);
        let up = GetDlgItem(Some(viewport), GetDlgCtrlID(editor) + 1).unwrap();
        SendMessageW(up, BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(f.state.canvas.borrow().window_opacity, 0.51);
        assert!(f.state.opacity_floor_locked.get());
        SendMessageW(button, BM_CLICK, None, None);
        dispatch(&f);
        assert!(!f.state.opacity_floor_locked.get());
        assert_eq!(f.state.canvas.borrow().window_opacity, 0.51);
        assert_eq!(projection::tooltip(root, button), tooltip);
        assert_eq!(
            projection::caption(button),
            crate::ui_text::text("pin-opacity-lock-off")
        );
        assert!(f.state.error.borrow().is_none());
        drop(f);
        assert!(!IsWindow(Some(button)).as_bool());
    }
}
