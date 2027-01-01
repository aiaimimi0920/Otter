//! WCAG strip and popup layout transitions. The legacy sampling grid stays pixel-aligned.
use super::{paint::Picture, *};
use crate::{
    capture_loupe_layout::{place_with_height, scale, STANDARD_HEIGHT_DIP, WCAG_HEIGHT_DIP},
    wcag_contrast::WcagAudit,
};

impl Picture {
    pub(super) fn height(&self) -> i32 {
        if self.base.get().is_some() {
            WCAG_HEIGHT_DIP
        } else {
            STANDARD_HEIGHT_DIP
        }
    }

    pub(super) fn finish_lock(&self, id: u64, rgb: Option<[u8; 3]>) -> bool {
        if self.pending.get() != Some(id) {
            return false;
        }
        self.pending.set(None);
        if let Some(rgb) = rgb {
            self.base.set(Some(rgb));
            true
        } else {
            false
        }
    }

    pub(super) unsafe fn receive(&self, hwnd: HWND) {
        let (grid, lock) = self.samples.take();
        if self.placement.get().is_none() {
            return;
        }
        if let Some((id, rgb)) = lock {
            if self.finish_lock(id, rgb) {
                if let Err(error) = self.reposition(hwnd) {
                    eprintln!("native-picker-wcag: {error}");
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        if let Some(grid) = grid {
            self.grid.set(grid);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    pub(super) unsafe fn reposition(&self, hwnd: HWND) -> Result<()> {
        let Some((monitor, p, selection)) = self.placement.get() else {
            return Ok(());
        };
        let mut dpi = GetDpiForWindow(hwnd);
        for _ in 0..2 {
            let bounds @ [l, t, r, b] =
                place_with_height(monitor, [p.x, p.y], selection, dpi, self.height());
            let visible = IsWindowVisible(hwnd).as_bool();
            if visible && self.placed.get() == Some(bounds) {
                break;
            }
            let resize = self
                .placed
                .get()
                .is_none_or(|[a, c, d, e]| (d - a, e - c) != (r - l, b - t));
            let flags = if !visible {
                SWP_SHOWWINDOW
            } else if resize {
                SWP_NOZORDER
            } else {
                SWP_NOZORDER | SWP_NOREDRAW
            };
            SetWindowPos(
                hwnd,
                (!visible).then_some(HWND_TOPMOST),
                l,
                t,
                r - l,
                b - t,
                SWP_NOACTIVATE | flags,
            )?;
            self.placed.set(Some(bounds));
            if resize || !visible {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            let next = GetDpiForWindow(hwnd);
            if dpi == next {
                break;
            }
            dpi = next;
        }
        Ok(())
    }
}

pub(super) unsafe fn render(
    dc: HDC,
    dpi: u32,
    base: [u8; 3],
    sample: Option<[u8; 3]>,
    theme: neuro_mini_ui::theme::Graphite,
) {
    use neuro_mini_ui::theme::Feedback;
    let ui = |rgb: u32| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
    let area = |l, t, r, b| RECT {
        left: scale(l, dpi),
        top: scale(t, dpi),
        right: scale(r, dpi),
        bottom: scale(b, dpi),
    };
    let color = |[r, g, b]: [u8; 3]| COLORREF(u32::from_le_bytes([r, g, b, 0]));
    let block = |bounds, rgb| {
        SetDCBrushColor(dc, color(rgb));
        FillRect(dc, &bounds, HBRUSH(GetStockObject(DC_BRUSH).0));
    };
    let text = |mut bounds, value: &str, rgb| {
        SetTextColor(dc, color(rgb));
        DrawTextW(
            dc,
            &mut value.encode_utf16().collect::<Vec<_>>(),
            &mut bounds,
            DT_NOPREFIX | DT_SINGLELINE | DT_CENTER | DT_VCENTER,
        );
    };
    let white = [255; 3];
    let ink = |rgb| {
        if crate::color_format::use_black_cross(rgb) {
            [0; 3]
        } else {
            white
        }
    };
    let a = area(4, 205, 24, 222);
    let b = area(24, 205, 44, 222);
    block(a, base);
    text(a, "A", ink(base));
    let Some(sample) = sample else {
        text(area(45, 205, 166, 222), "—", ui(theme.colors().muted));
        return;
    };
    block(b, sample);
    text(b, "B", ink(sample));
    let preview = area(47, 205, 76, 222);
    block(preview, base);
    text(preview, "Aa", sample);
    let audit = WcagAudit::evaluate(base, sample);
    text(
        area(77, 205, 166, 222),
        &format!("{:.2}:1", audit.ratio),
        ui(theme.colors().text),
    );
    for (bounds, key, grade) in [
        (area(0, 224, 84, 246), "capture-wcag-normal", audit.normal),
        (area(84, 224, 168, 246), "capture-wcag-large", audit.large),
    ] {
        let failed = grade == crate::wcag_contrast::Grade::Fail;
        let label = if failed {
            crate::ui_text::text("capture-wcag-fail")
        } else {
            grade.label()
        };
        let badge = format!("{} {}", crate::ui_text::text(key), label);
        let feedback = if failed {
            Feedback::Danger
        } else {
            Feedback::Success
        };
        text(bounds, &badge, ui(feedback.ink(theme)));
    }
}

#[cfg(test)]
#[test]
fn loupe_wcag_ignores_outdated_lock_and_resizes_only_on_valid_sample() {
    let p = Picture::new(super::sampler::Shared::new());
    p.pending.set(Some(4));
    assert!(!p.finish_lock(3, Some([255, 0, 0])));
    assert_eq!(p.height(), STANDARD_HEIGHT_DIP);
    assert!(p.finish_lock(4, Some([0, 0, 0])));
    assert_eq!(p.height(), WCAG_HEIGHT_DIP);
    p.pending.set(Some(5));
    assert!(p.finish_lock(5, Some([255; 3])));
    assert_eq!(p.base.get(), Some([255; 3]));
    p.base.set(None);
    assert_eq!(p.height(), STANDARD_HEIGHT_DIP);
}
