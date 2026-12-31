//! Fixed export frame in physical pixels; card dimensions and scroll offsets in dialog units.
//! The desktop measures system fonts, supplies the work area and positions HWNDs.
pub const MODAL_W: i32 = 384;
pub const FOOTER_Y: i32 = 227;
pub const BODY_TOP: i32 = 30;
pub const DEST_H: i32 = 45;
pub const BODY_GAP: i32 = 6;
pub const ACTION_H: i32 = 16;
pub const BEAUTIFY_HEADER_H: i32 = ACTION_H + 2 * 5;
pub const BEAUTIFY_BODY_H: i32 = 116;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct LayoutFlags {
    pub zoom_height: i32,
    pub lossy: bool,
    pub beautify: bool,
    pub custom_bg: bool,
    pub lsb_hint: bool,
    pub long: bool,
}

pub struct CardLayout {
    pub cards: [[i32; 4]; 5],
    pub dividers: [[i32; 3]; 2],
    pub footer_y: i32,
    pub max_scroll: i32,
    pub beautify_y: i32,
    pub wm_y: i32,
    pub dest_y: i32,
}

pub fn compute(flags: LayoutFlags) -> CardLayout {
    compute_at(flags, FOOTER_Y)
}

pub fn compute_at(flags: LayoutFlags, footer_y: i32) -> CardLayout {
    let c1_h = (if flags.lossy { 68 } else { 40 }) + flags.zoom_height;
    let beautify_y = BODY_TOP + c1_h + 5;
    let c2_h = BEAUTIFY_HEADER_H + if flags.beautify { BEAUTIFY_BODY_H } else { 0 };
    let wm_y = beautify_y + c2_h + 5;
    let c3_h = if flags.lsb_hint { 50 } else { 25 };
    let dest_y = footer_y - BODY_GAP - DEST_H;
    let options_h = c3_h + if flags.long { 19 } else { 0 };
    let preview_h = footer_y - BODY_TOP - BODY_GAP;
    CardLayout {
        cards: [
            [8, BODY_TOP, 204, c1_h],
            [8, beautify_y, 204, c2_h],
            [8, wm_y, 204, options_h],
            [218, BODY_TOP, 158, preview_h],
            [8, dest_y, 204, DEST_H],
        ],
        dividers: [
            if flags.beautify {
                [16, beautify_y + BEAUTIFY_HEADER_H, 188]
            } else {
                [0, 0, 0]
            },
            if flags.long {
                [16, wm_y + c3_h, 188]
            } else {
                [0; 3]
            },
        ],
        footer_y,
        max_scroll: (wm_y + options_h + BODY_GAP - dest_y).max(0),
        beautify_y,
        wm_y,
        dest_y,
    }
}

pub fn column(width: i32, x: i32) -> i32 {
    (width * x + MODAL_W / 2) / MODAL_W
}

/// Rectangles are [left, top, right, bottom] in virtual-screen coordinates.
pub fn frame(anchor: [i32; 4], work: [i32; 4], dpi: u32, center: bool) -> [i32; 4] {
    let px = |n: i32| (n * dpi.max(96) as i32 + 48) / 96;
    let axis = |start: i32, end: i32, low: i32, high: i32, size: i32| {
        let size = px(size).min((high - low).max(1));
        let origin = if center {
            start + (end - start - size) / 2
        } else {
            start
        };
        let p = origin.clamp(low, (high - size).max(low));
        (p, p + size)
    };
    let (left, right) = axis(anchor[0], anchor[2], work[0], work[2], 704);
    let (top, bottom) = axis(anchor[1], anchor[3], work[1], work[3], 510);
    [left, top, right, bottom]
}

/// A fraction of a notch survives until the next message or a layout reset.
pub fn wheel(residual: &mut i32, delta: i16) -> i32 {
    *residual -= i32::from(delta) * 22;
    let step = *residual / 120;
    *residual %= 120;
    step
}

/// A mouse press must not move a partially visible target under the pointer.
/// Focus on a parked control still reveals it, even with the button down.
pub fn reveal_step(row: [i32; 2], body: [i32; 2], line: i32, pressed: bool) -> Option<i32> {
    if pressed && row[1] > body[0] && row[0] < body[1] {
        return None;
    }
    let low = row[0] - body[0];
    let high = row[1] - body[1];
    let shift = if low < 0 {
        low
    } else if high > 0 {
        high
    } else {
        return None;
    };
    Some(shift.signum() * ((shift.abs() * 8 + line - 1) / line + 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_save_dialog_fixed_size_fits_work_area_at_96_and_144_dpi() {
        let work = [-1920, -80, 0, 920];
        let anchor = [-130, 810, 0, 920];
        for (dpi, w, h) in [(96, 704, 510), (144, 1056, 765), (240, 1760, 1000)] {
            let [left, top, right, bottom] = frame(anchor, work, dpi, true);
            assert_eq!((right - left, bottom - top), (w, h), "{dpi} DPI");
            assert_eq!((right, bottom), (work[2], work[3]), "{dpi} DPI");
        }
        let base = compute(Default::default());
        assert_eq!(base.max_scroll, 0);
        for zoom_height in [0, 40, 58] {
            for lossy in [false, true] {
                let expanded = compute(LayoutFlags {
                    zoom_height,
                    lossy,
                    beautify: true,
                    custom_bg: true,
                    long: true,
                    lsb_hint: lossy,
                });
                assert_eq!(expanded.cards[3], base.cards[3]);
                assert_eq!(expanded.footer_y, base.footer_y);
                assert!(expanded.max_scroll > 0);
                assert_eq!(expanded.dest_y + DEST_H, base.footer_y - BODY_GAP);
            }
        }
    }

    #[test]
    fn precision_wheel_keeps_signed_remainders_and_cancels_reversals() {
        let mut residual = 0;
        for (delta, step, left) in [
            (1, 0, -22),
            (-1, 0, 0),
            (30, -5, -60),
            (90, -17, 0),
            (-120, 22, 0),
        ] {
            assert_eq!(wheel(&mut residual, delta), step, "delta={delta}");
            assert_eq!(residual, left, "delta={delta}");
        }
    }

    #[test]
    fn focus_reveals_parked_rows_without_moving_a_pressed_visible_target() {
        for (row, pressed, step) in [
            ([25, 45], true, None),
            ([25, 45], false, Some(-6)),
            ([10, 30], true, Some(-13)),
            ([60, 72], false, None),
            ([75, 83], false, Some(5)),
            ([80, 90], true, Some(8)),
        ] {
            assert_eq!(
                reveal_step(row, [30, 80], 16, pressed),
                step,
                "{row:?} pressed={pressed}"
            );
        }
    }
}
