//! Frozen picker fixture uses real popup geometry but never moves the user's cursor.
use super::*;
use crate::{
    capture_loupe_layout::{scale, STANDARD_HEIGHT_DIP, WCAG_HEIGHT_DIP},
    wcag_contrast::WcagAudit,
};

#[test]
fn loupe_wcag_hidden_lock_replace_and_release_keep_center_and_restore_height() {
    unsafe {
        let owner = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let hud = Hud::new(owner.0).unwrap();
        assert!(hud.is_hidden());
        let [l, t, r, b] = hud.displays()[0];
        let origin = POINT {
            x: l + (r - l) / 2,
            y: t + (b - t) / 2,
        };
        let image = Image {
            width: 2,
            height: 1,
            pixels: vec![0, 0, 0, 255, 255, 255, 255, 255].into(),
        };
        let size = || {
            let mut rect = RECT::default();
            GetClientRect(hud.hwnd(), &mut rect).unwrap();
            (rect.right, rect.bottom)
        };
        let lock = hud.wcag_key(false);
        assert_eq!(
            hud.copy_mode(true, true),
            None,
            "pending A cannot fall back to C"
        );
        assert_eq!(hud.copy_mode(true, false), Some(None));
        hud.refresh_at(origin, None, Some((&image, origin)), lock)
            .unwrap();
        let dpi = GetDpiForWindow(hud.hwnd());
        assert_eq!(size(), (scale(168, dpi), scale(WCAG_HEIGHT_DIP, dpi)));
        assert_eq!(hud.picture.base.get(), Some([0; 3]));
        assert_eq!(hud.picture.grid.get()[112], Some([0; 3]));
        let moved = POINT {
            x: origin.x + 1,
            ..origin
        };
        let replace = hud.wcag_key(true);
        assert_eq!(hud.copy_mode(true, true), None, "do not copy the former A");
        hud.refresh_at(moved, None, Some((&image, origin)), replace)
            .unwrap();
        assert_eq!(hud.picture.base.get(), Some([255; 3]));
        assert_eq!(hud.copy_mode(true, true), Some(Some([255; 3])));
        assert_eq!(hud.copy_mode(false, true), None);
        assert_eq!(hud.picture.grid.get()[112], Some([255; 3]));
        assert_eq!(
            WcagAudit::evaluate(hud.picture.base.get().unwrap(), [0; 3])
                .format_report(hud.format()),
            "#000000 on #FFFFFF — WCAG 21.00:1 (Normal AAA ✓ · UI/Large AAA ✓)"
        );
        assert!(hud.wcag_key(false).is_none());
        hud.refresh(moved, None, Some((&image, origin))).unwrap();
        assert_eq!(size(), (scale(168, dpi), scale(STANDARD_HEIGHT_DIP, dpi)));
        assert_eq!(hud.picture.base.get(), None);
        assert_eq!(hud.copy_mode(true, true), Some(None));
        assert_eq!(hud.picture.grid.get()[112], Some([255; 3]));
    }
}
