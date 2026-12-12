//! Live-specific presentation corners & corner-action onboarding guide:
//! - Bold dark-cased (`#0B0E14`) + thickened (`#D9FF38`) L-corner brackets so all 4 interactive corners are unmistakable
//! - Preserves exact L-shaped hit geometry (`(8, 8)` interior remains source-owned)
//! - Draws an unobtrusive top dark-glass guide pill on initial creation (`3.6s`) and whenever any corner is hovered!
use super::*;
use crate::ui_text::text as tr;
use std::cell::Cell;
use windows::{
    core::w,
    Win32::Graphics::DirectWrite::{
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_CENTER,
    },
};

pub(in crate::desktop) const LIVE_GUIDE_TIMER: usize = 0x5744;
const PERIMETER_LINE: f32 = 1.5;
const CORNER_CASING: f32 = 6.5;
const CORNER_THICK: f32 = 4.5;
const CORNER_THICK_HOT: f32 = 5.5;
const SMALL_ARM: f32 = 16.0;
const HIT: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct ChromeFlags {
    pub notice: Option<&'static str>,
    pub selected: bool,
    pub corner_hovered: bool,
    pub show_guide: bool,
}

#[derive(Default)]
pub(in crate::desktop) struct GuideState {
    pub corner_hovered: Cell<bool>,
    pub intro_visible: Cell<bool>,
}

pub(super) struct Chrome {
    green: ID2D1SolidColorBrush,
    yellow: ID2D1SolidColorBrush,
    scratch: ID2D1SolidColorBrush,
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn arm_length(size: D2D_SIZE_U) -> (f32, f32) {
    let (w, h) = (size.width as f32, size.height as f32);
    let base = if size.width <= 96 || size.height <= 96 {
        SMALL_ARM
    } else {
        (w.min(h) * 0.11).clamp(20.0, 30.0)
    };
    (base.min(w / 2.0), base.min(h / 2.0))
}

fn arms_with(size: D2D_SIZE_U, arm_extra: f32, thickness: f32) -> [D2D_RECT_F; 8] {
    let (w, h) = (size.width as f32, size.height as f32);
    let (ax, ay) = arm_length(size);
    let (x, y) = ((ax + arm_extra).min(w / 2.0), (ay + arm_extra).min(h / 2.0));
    let t = thickness.min(w / 2.0).min(h / 2.0);
    [
        rect(0.0, 0.0, x, t),
        rect(0.0, 0.0, t, y),
        rect(w - x, 0.0, w, t),
        rect(w - t, 0.0, w, y),
        rect(0.0, h - t, x, h),
        rect(0.0, h - y, t, h),
        rect(w - x, h - t, w, h),
        rect(w - t, h - y, w, h),
    ]
}

fn arms(size: D2D_SIZE_U, thickness: f32) -> [D2D_RECT_F; 8] {
    arms_with(size, 0.0, thickness)
}

pub(super) fn hit(size: D2D_SIZE_U, point: (f32, f32)) -> bool {
    size.width != 0
        && size.height != 0
        && arms(size, HIT).iter().any(|r| {
            point.0 >= r.left && point.0 < r.right && point.1 >= r.top && point.1 < r.bottom
        })
}

impl Chrome {
    pub(super) fn new(target: &ID2D1RenderTarget) -> Result<Self> {
        unsafe {
            Ok(Self {
                green: target.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 34.0 / 255.0,
                        g: 197.0 / 255.0,
                        b: 94.0 / 255.0,
                        a: 0.92,
                    },
                    None,
                )?,
                yellow: target.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 217.0 / 255.0,
                        g: 1.0,
                        b: 56.0 / 255.0,
                        a: 1.0,
                    },
                    None,
                )?,
                scratch: target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
            })
        }
    }

    pub(super) unsafe fn draw(
        &self,
        target: &ID2D1RenderTarget,
        size: D2D_SIZE_U,
        flags: ChromeFlags,
    ) {
        let (w, h) = (size.width as f32, size.height as f32);
        let hot = flags.selected || flags.corner_hovered;
        let t = PERIMETER_LINE.min(w / 2.0).min(h / 2.0);
        for r in [
            rect(0.0, 0.0, w, t),
            rect(0.0, h - t, w, h),
            rect(0.0, 0.0, t, h),
            rect(w - t, 0.0, w, h),
        ] {
            target.FillRectangle(&r, if hot { &self.yellow } else { &self.green });
        }

        // High-contrast dark obsidian outer casing around the 4 L-brackets so they pop on white/light apps too.
        self.scratch.SetColor(&D2D1_COLOR_F {
            r: 11.0 / 255.0,
            g: 14.0 / 255.0,
            b: 20.0 / 255.0,
            a: 0.92,
        });
        for r in arms_with(size, 2.0, CORNER_CASING) {
            target.FillRectangle(&r, &self.scratch);
        }

        // Bold `#D9FF38` Signal-Yellow corner contour brackets (`4.5px` normal, `5.5px` hovered/selected).
        let corner_w = if hot { CORNER_THICK_HOT } else { CORNER_THICK };
        for r in arms(size, corner_w) {
            target.FillRectangle(&r, &self.yellow);
        }

        self.notice(target, size, flags);
    }
    pub(super) unsafe fn notice(
        &self,
        target: &ID2D1RenderTarget,
        size: D2D_SIZE_U,
        flags: ChromeFlags,
    ) {
        if flags.notice.is_some() {
            let (w, h) = (size.width as f32, size.height as f32);
            let inset = 2.0_f32.min(w / 2.).min(h / 2.);
            self.scratch.SetColor(&D2D1_COLOR_F {
                r: 1.0,
                g: 0.39,
                b: 0.12,
                a: 1.0,
            });
            target.DrawRectangle(
                &rect(inset, inset, w - inset, h - inset),
                &self.scratch,
                2. * inset,
                None,
            );
        }
        if (flags.notice.is_some() || flags.show_guide) && size.width >= 164 && size.height >= 64 {
            self.draw_guide_pill(
                target,
                size,
                flags.corner_hovered,
                flags.notice.unwrap_or("live-corner-guide"),
            );
        }
    }

    unsafe fn draw_guide_pill(
        &self,
        target: &ID2D1RenderTarget,
        size: D2D_SIZE_U,
        hovered: bool,
        label: &'static str,
    ) {
        let w = size.width as f32;
        let pill_w = 268.0_f32.min((w - 20.0).max(140.0));
        let pill_h = 24.0_f32;
        let left = ((w - pill_w) * 0.5).round();
        let top = 8.0_f32;
        let rc = rect(left, top, left + pill_w, top + pill_h);

        self.scratch.SetColor(&D2D1_COLOR_F {
            r: 18.0 / 255.0,
            g: 22.0 / 255.0,
            b: 29.0 / 255.0,
            a: 0.94,
        });
        target.FillRectangle(&rc, &self.scratch);

        self.scratch.SetColor(&D2D1_COLOR_F {
            r: if hovered { 217.0 / 255.0 } else { 44.0 / 255.0 },
            g: if hovered { 1.0 } else { 52.0 / 255.0 },
            b: if hovered { 56.0 / 255.0 } else { 64.0 / 255.0 },
            a: 1.0,
        });
        target.DrawRectangle(&rc, &self.scratch, 1.0, None);
        target.FillRectangle(&rect(left, top, left + 3.0, top + pill_h), &self.yellow);

        let Ok(factory) = crate::desktop::annotation_text::shared_factory() else {
            return;
        };
        let Ok(tf) = factory.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.0,
            w!(""),
        ) else {
            return;
        };
        let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = tf.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        self.scratch.SetColor(&D2D1_COLOR_F {
            r: if hovered {
                217.0 / 255.0
            } else {
                236.0 / 255.0
            },
            g: if hovered { 1.0 } else { 240.0 / 255.0 },
            b: if hovered { 56.0 / 255.0 } else { 246.0 / 255.0 },
            a: 1.0,
        });
        let text_rc = rect(left + 5.0, top, left + pill_w - 3.0, top + pill_h);
        let units: Vec<u16> = tr(label).encode_utf16().collect();
        target.DrawText(
            &units,
            &tf,
            &text_rc,
            &self.scratch,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_chrome_hit_is_only_clipped_l_arms_and_all_rectangles_stay_inside() {
        let size = D2D_SIZE_U {
            width: 64,
            height: 48,
        };
        for p in [(0.0, 0.0), (15.0, 4.0), (4.0, 15.0), (63.0, 47.0)] {
            assert!(hit(size, p));
        }
        for p in [
            (8.0, 8.0),
            (16.0, 0.0),
            (32.0, 1.0),
            (64.0, 47.0),
            (-1.0, 0.0),
        ] {
            assert!(!hit(size, p));
        }
        // Larger real-world Live Pin windows get expanded 20..30px bold L-arms while keeping `(8, 8)` interior free.
        let large = D2D_SIZE_U {
            width: 480,
            height: 320,
        };
        assert!(hit(large, (24.0, 3.0)));
        assert!(!hit(large, (8.0, 8.0)));
        for (width, height) in [(0, 0), (1, 1), (1, 256), (256, 1), (32, 32), (8192, 1)] {
            for r in arms(D2D_SIZE_U { width, height }, HIT) {
                assert!(
                    r.left >= 0.0
                        && r.top >= 0.0
                        && r.right <= width as f32
                        && r.bottom <= height as f32
                );
                assert!(r.left <= r.right && r.top <= r.bottom);
            }
        }
        assert!(!hit(D2D_SIZE_U::default(), (0.0, 0.0)));
    }
}
