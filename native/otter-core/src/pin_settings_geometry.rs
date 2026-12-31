//! Logical-pixel geometry for mainline pin settings; convert to physical pixels only at the end and honor native rendering budgets.
use crate::pin_geometry::PinRect;
use windows::Win32::Foundation::RECT;
fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}
fn output(x: f64, y: f64, w: f64, h: f64, dpi: u32) -> Option<PinRect> {
    let d = f64::from(dpi) / 96.0;
    let (x, y, w, h) = (
        (x * d).round(),
        (y * d).round(),
        (w * d).round(),
        (h * d).round(),
    );
    if ![x, y, w, h].iter().all(|v| v.is_finite())
        || !(1.0..=8192.0).contains(&w)
        || !(1.0..=8192.0).contains(&h)
        || w * h > 16_777_216.0
        || x < f64::from(i32::MIN)
        || y < f64::from(i32::MIN)
        || x + w > f64::from(i32::MAX)
        || y + h > f64::from(i32::MAX)
    {
        return None;
    }
    Some(PinRect {
        x: x as i32,
        y: y as i32,
        width: w as u32,
        height: h as u32,
    })
}
pub fn logical(pixels: u32, dpi: u32) -> i32 {
    (f64::from(pixels) * 96.0 / f64::from(dpi.max(96))).round() as i32
}

/// The editor and command handler must agree even when the proportional
/// short side is below the usual 32 logical pixel input floor.
pub struct Dimension {
    pub value: i32,
    pub min: i32,
    pub max: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Invalid,
    Unchanged,
    Resize(i32),
}

impl Dimension {
    pub fn new(pixels: u32, dpi: u32) -> Self {
        let value = logical(pixels, dpi).clamp(16, 8192);
        Self {
            value,
            min: value.min(32),
            max: 8192,
        }
    }

    fn accepts(&self, value: i32) -> bool {
        (self.min..=self.max).contains(&value)
    }

    pub fn edit(&self, text: Option<&str>) -> Edit {
        match text.and_then(|s| s.parse::<i32>().ok()) {
            Some(value) if value == self.value => Edit::Unchanged,
            Some(value) if self.accepts(value) => Edit::Resize(value),
            _ => Edit::Invalid,
        }
    }
}

pub fn width(frame: PinRect, width: i32, dpi: u32) -> Option<PinRect> {
    resize(frame, width, frame.width, dpi)
}
pub fn height(frame: PinRect, height: i32, dpi: u32) -> Option<PinRect> {
    resize(frame, height, frame.height, dpi)
}
fn resize(frame: PinRect, requested: i32, base: u32, dpi: u32) -> Option<PinRect> {
    if dpi == 0
        || frame.width == 0
        || frame.height == 0
        || !Dimension::new(base, dpi).accepts(requested)
    {
        return None;
    }
    let d = f64::from(dpi) / 96.0;
    let (x, y, w, h) = (
        f64::from(frame.x) / d,
        f64::from(frame.y) / d,
        f64::from(frame.width) / d,
        f64::from(frame.height) / d,
    );
    let factor = f64::from(requested) / (f64::from(base) / d);
    let (nw, nh) = (round(w * factor).max(16.0), round(h * factor).max(16.0));
    output(
        round(x + w / 2.0 - nw / 2.0),
        round(y + h / 2.0 - nh / 2.0),
        nw,
        nh,
        dpi,
    )
}
pub fn fit(frame: PinRect, image: (u32, u32), dpi: u32) -> Option<PinRect> {
    if dpi == 0 || image.0 == 0 || image.1 == 0 {
        return None;
    }
    let d = f64::from(dpi) / 96.0;
    let (w, h) = (f64::from(frame.width) / d, f64::from(frame.height) / d);
    let ratio = f64::from(image.0) / f64::from(image.1);
    let (w, h) = if ratio > w / h {
        (w, w / ratio)
    } else {
        (h * ratio, h)
    };
    output(f64::from(frame.x) / d, f64::from(frame.y) / d, w, h, dpi)
}
/// Reject a panel that cannot fit before clamping its origin to the monitor.
pub fn checked_place(anchor: RECT, work: RECT, size: (i32, i32)) -> Option<RECT> {
    if size.0 > work.right - work.left || size.1 > work.bottom - work.top {
        return None;
    }
    Some(place(anchor, work, size))
}

pub fn place(anchor: RECT, work: RECT, size: (i32, i32)) -> RECT {
    let (w, h) = size;
    let left_fits = anchor.left - w >= work.left;
    let right_fits = anchor.right + w <= work.right;
    let x = if left_fits {
        anchor.left - w
    } else if right_fits {
        anchor.right
    } else {
        anchor.left
    };
    let y = if !left_fits && !right_fits {
        if anchor.bottom + h <= work.bottom {
            anchor.bottom
        } else {
            anchor.top - h
        }
    } else {
        anchor.top
    };
    let left = x.clamp(work.left, (work.right - w).max(work.left));
    let top = y.clamp(work.top, (work.bottom - h).max(work.top));
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dimension_edits_use_the_displayed_dpi_value_and_short_side_floor() {
        for (case, pixels, dpi, value, min) in [
            ("proportional", 30, 144, 20, 20),
            ("rounded", 101, 192, 51, 32),
            ("minimum", 9, 96, 16, 16),
            ("maximum", 9000, 96, 8192, 32),
        ] {
            let field = Dimension::new(pixels, dpi);
            assert_eq!(
                (field.value, field.min, field.max),
                (value, min, 8192),
                "{case}"
            );
            assert_eq!(
                field.edit(Some(&value.to_string())),
                Edit::Unchanged,
                "{case}"
            );
            assert_eq!(
                field.edit(Some(&(min - 1).to_string())),
                Edit::Invalid,
                "{case}"
            );
            assert_eq!(field.edit(Some("64")), Edit::Resize(64), "{case}");
        }
        let field = Dimension::new(100, 96);
        for text in [None, Some(""), Some(" 32"), Some("32.5"), Some("8193")] {
            assert_eq!(field.edit(text), Edit::Invalid, "{text:?}");
        }
        assert_eq!(field.edit(Some("32")), Edit::Resize(32));
        assert_eq!(field.edit(Some("8192")), Edit::Resize(8192));
    }

    #[test]
    fn settings_panel_accepts_exact_work_area_but_not_one_pixel_over() {
        let work = RECT {
            left: -160,
            top: -60,
            right: 0,
            bottom: 0,
        };
        let anchor = RECT::default();
        assert_eq!(checked_place(anchor, work, (160, 60)), Some(work));
        for size in [(161, 60), (160, 61)] {
            assert_eq!(checked_place(anchor, work, size), None, "{size:?}");
        }
    }

    #[test]
    fn main_width_contract_uses_logical_rounding_and_fixed_center_at_each_dpi() {
        for dpi in [96, 120, 144, 192] {
            let d = f64::from(dpi) / 96.0;
            let old = PinRect {
                x: (-200.0 * d) as i32,
                y: (300.0 * d) as i32,
                width: (320.0 * d) as u32,
                height: (240.0 * d) as u32,
            };
            let new = width(old, 640, dpi).unwrap();
            assert_eq!(height(old, 480, dpi), Some(new), "dpi={dpi}");
            assert_eq!(height(new, 240, dpi), Some(old), "dpi={dpi}");
            assert_eq!(
                new,
                PinRect {
                    x: (-360.0 * d) as i32,
                    y: (180.0 * d) as i32,
                    width: (640.0 * d) as u32,
                    height: (480.0 * d) as u32
                }
            );
        }
        let old = PinRect {
            x: 0,
            y: 0,
            width: 320,
            height: 10,
        };
        assert_eq!(width(old, 32, 96).unwrap().height, 16);
        assert!(width(old, 8193, 96).is_none());
        assert!(width(PinRect { height: 320, ..old }, 8192, 192).is_none());
    }
    #[test]
    fn height_edit_respects_both_render_budgets_and_the_short_side_floor() {
        let old = PinRect {
            x: 0,
            y: 0,
            width: 320,
            height: 320,
        };
        assert!(height(old, 31, 96).is_none());
        assert!(height(old, 4097, 96).is_none());
        assert!(height(PinRect { width: 640, ..old }, 4097, 96).is_none());
        assert_eq!(
            height(PinRect { width: 10, ..old }, 32, 96).unwrap().width,
            16
        );
        assert!(height(old, 100, 0).is_none());
    }
    #[test]
    fn fitting_never_enlarges_and_keeps_top_left() {
        let r = PinRect {
            x: -900,
            y: 40,
            width: 320,
            height: 240,
        };
        assert_eq!(fit(r, (1600, 900), 96), Some(PinRect { height: 180, ..r }));
        assert_eq!(fit(r, (800, 1200), 96), Some(PinRect { width: 160, ..r }));
        assert_eq!(fit(r, (4, 3), 96), Some(r));
    }
    #[test]
    fn settings_touch_left_then_right_then_avoid_above_or_below() {
        let work = RECT {
            left: -1000,
            top: 0,
            right: 0,
            bottom: 800,
        };
        let anchor = RECT {
            left: -500,
            top: 100,
            right: -200,
            bottom: 400,
        };
        assert_eq!(
            place(anchor, work, (164, 150)),
            RECT {
                left: -664,
                top: 100,
                right: -500,
                bottom: 250
            }
        );
        let anchor = RECT {
            left: -990,
            top: 100,
            right: -200,
            bottom: 400,
        };
        assert_eq!(place(anchor, work, (164, 150)).left, -200);
        let anchor = RECT {
            right: -20,
            ..anchor
        };
        assert_eq!(place(anchor, work, (164, 150)).top, 400);
    }
}
