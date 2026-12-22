//! Pure SOP Tutorial Capture document model, step-list operations, focus-crop geometry,
//! and PBGRA highlight/serial-badge overlay rendering (`#D9FF38` accent).
use crate::wave3_prefs::StepCropMode;

pub const MAX_SOP_STEPS: usize = 64;
const DEFAULT_FOCUS_W: u32 = 560;
const DEFAULT_FOCUS_H: u32 = 340;
const FOCUS_PAD: u32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SopRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl SopRect {
    pub fn right(self) -> u32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> u32 {
        self.y.saturating_add(self.height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SopStep {
    pub id: u64,
    pub title: String,
    pub note: String,
    pub frame_ref: String,
    pub frame_size: (u32, u32),
    pub click_pt: (u32, u32),
    pub control_box: Option<SopRect>,
    pub crop_mode: StepCropMode,
    pub redacted: bool,
}

#[derive(Clone, Debug)]
pub struct SopDocument {
    pub title: String,
    pub steps: Vec<SopStep>,
    next_id: u64,
}

impl SopDocument {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            steps: Vec::new(),
            next_id: 1,
        }
    }

    /// Push a new step while enforcing `MAX_SOP_STEPS = 64`. Returns the assigned step ID.
    pub fn push(
        &mut self,
        title: impl Into<String>,
        note: impl Into<String>,
        frame_ref: impl Into<String>,
        frame_size: (u32, u32),
        click_pt: (u32, u32),
        control_box: Option<SopRect>,
        crop_mode: StepCropMode,
    ) -> Option<u64> {
        if self.steps.len() >= MAX_SOP_STEPS {
            return None;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.steps.push(SopStep {
            id,
            title: title.into(),
            note: note.into(),
            frame_ref: frame_ref.into(),
            frame_size,
            click_pt,
            control_box,
            crop_mode,
            redacted: false,
        });
        Some(id)
    }

    /// Reorder step from `from` to `to`, keeping sequential `1..=N` numbering implicitly by index.
    pub fn move_step(&mut self, from: usize, to: usize) -> bool {
        if from >= self.steps.len() || to >= self.steps.len() || from == to {
            return false;
        }
        let step = self.steps.remove(from);
        self.steps.insert(to, step);
        true
    }

    /// Merge step `index` into `index - 1`, appending title/note and removing the merged row.
    pub fn merge_into_previous(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.steps.len() {
            return false;
        }
        let removed = self.steps.remove(index);
        let prev = &mut self.steps[index - 1];
        if !removed.title.trim().is_empty() {
            if !prev.note.is_empty() {
                prev.note.push('\n');
            }
            prev.note.push_str(removed.title.trim());
        }
        if !removed.note.trim().is_empty() {
            if !prev.note.is_empty() {
                prev.note.push('\n');
            }
            prev.note.push_str(removed.note.trim());
        }
        true
    }

    pub fn delete(&mut self, index: usize) -> Option<SopStep> {
        if index >= self.steps.len() {
            return None;
        }
        Some(self.steps.remove(index))
    }

    pub fn is_full(&self) -> bool {
        self.steps.len() >= MAX_SOP_STEPS
    }
}

/// Compute a clamped focus crop viewport centered around `control_box` (or `click_pt`).
pub fn compute_focus_crop(
    frame_size: (u32, u32),
    click_pt: (u32, u32),
    control_box: Option<SopRect>,
) -> SopRect {
    let (fw, fh) = frame_size;
    if fw == 0 || fh == 0 {
        return SopRect {
            x: 0,
            y: 0,
            width: fw,
            height: fh,
        };
    }
    let (cx, cy, target_w, target_h) = match control_box {
        Some(r) if r.width > 0 && r.height > 0 => (
            r.x.saturating_add(r.width / 2),
            r.y.saturating_add(r.height / 2),
            r.width.saturating_add(FOCUS_PAD * 2).max(DEFAULT_FOCUS_W),
            r.height.saturating_add(FOCUS_PAD * 2).max(DEFAULT_FOCUS_H),
        ),
        _ => (
            click_pt.0.min(fw.saturating_sub(1)),
            click_pt.1.min(fh.saturating_sub(1)),
            DEFAULT_FOCUS_W,
            DEFAULT_FOCUS_H,
        ),
    };
    let crop_w = target_w.min(fw);
    let crop_h = target_h.min(fh);
    let x = cx.saturating_sub(crop_w / 2).min(fw - crop_w);
    let y = cy.saturating_sub(crop_h / 2).min(fh - crop_h);
    SopRect {
        x,
        y,
        width: crop_w,
        height: crop_h,
    }
}

/// Render crisp `#D9FF38` highlight box (or click crosshair) and circular serial badge `1..=64`
/// onto a PBGRA frame buffer in-place.
pub fn render_step_overlay(
    bgra: &mut [u8],
    size: (u32, u32),
    step_number: usize,
    click_pt: (u32, u32),
    control_box: Option<SopRect>,
) {
    let (w, h) = (size.0 as usize, size.1 as usize);
    if w == 0 || h == 0 || bgra.len() != w * h * 4 {
        return;
    }
    const ACCENT: [u8; 4] = [0x38, 0xFF, 0xD9, 0xFF]; // #D9FF38 in BGRA
    const INK: [u8; 4] = [0x11, 0x0C, 0x09, 0xFF]; // #090C11 in BGRA

    let (badge_cx, badge_cy) = if let Some(r) = control_box {
        draw_rect_border(bgra, w, h, r, 3, ACCENT);
        (
            r.x.saturating_sub(4).max(14) as i32,
            r.y.saturating_sub(4).max(14) as i32,
        )
    } else {
        let r = SopRect {
            x: click_pt.0.saturating_sub(18),
            y: click_pt.1.saturating_sub(18),
            width: 36,
            height: 36,
        };
        draw_rect_border(bgra, w, h, r, 2, ACCENT);
        (
            click_pt.0.saturating_sub(16).max(14) as i32,
            click_pt.1.saturating_sub(16).max(14) as i32,
        )
    };

    // Filled circular badge with dark border and `#D9FF38` fill + crisp 5x7 bitmap digits.
    let bx = badge_cx.clamp(14, (w as i32 - 15).max(14));
    let by = badge_cy.clamp(14, (h as i32 - 15).max(14));
    let radius = 13i32;
    for dy in -(radius + 1)..=(radius + 1) {
        let py = by + dy;
        if py < 0 || py >= h as i32 {
            continue;
        }
        for dx in -(radius + 1)..=(radius + 1) {
            let px = bx + dx;
            if px < 0 || px >= w as i32 {
                continue;
            }
            let d2 = dx * dx + dy * dy;
            let idx = (py as usize * w + px as usize) * 4;
            if d2 <= (radius - 2) * (radius - 2) {
                bgra[idx..idx + 4].copy_from_slice(&ACCENT);
            } else if d2 <= radius * radius {
                bgra[idx..idx + 4].copy_from_slice(&INK);
            }
        }
    }
    let text = step_number.min(99).to_string();
    draw_bitmap_digits(bgra, w, h, bx, by, &text, INK);
}

fn draw_rect_border(bgra: &mut [u8], w: usize, h: usize, r: SopRect, thick: usize, color: [u8; 4]) {
    let x0 = (r.x as usize).min(w.saturating_sub(1));
    let y0 = (r.y as usize).min(h.saturating_sub(1));
    let x1 = (r.right() as usize).min(w);
    let y1 = (r.bottom() as usize).min(h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for t in 0..thick {
        for x in x0..x1 {
            if y0 + t < h {
                let i = ((y0 + t) * w + x) * 4;
                bgra[i..i + 4].copy_from_slice(&color);
            }
            if y1 > t && y1 - 1 - t < h {
                let i = ((y1 - 1 - t) * w + x) * 4;
                bgra[i..i + 4].copy_from_slice(&color);
            }
        }
        for y in y0..y1 {
            if x0 + t < w {
                let i = (y * w + (x0 + t)) * 4;
                bgra[i..i + 4].copy_from_slice(&color);
            }
            if x1 > t && x1 - 1 - t < w {
                let i = (y * w + (x1 - 1 - t)) * 4;
                bgra[i..i + 4].copy_from_slice(&color);
            }
        }
    }
}

pub(crate) fn draw_bitmap_digits(
    bgra: &mut [u8],
    w: usize,
    h: usize,
    cx: i32,
    cy: i32,
    text: &str,
    color: [u8; 4],
) {
    const DIGITS: [[u8; 7]; 10] = [
        [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
    ];
    let chars: Vec<usize> = text
        .bytes()
        .filter_map(|b| (b.is_ascii_digit()).then_some((b - b'0') as usize))
        .collect();
    if chars.is_empty() {
        return;
    }
    let scale = 2i32;
    let total_w = (chars.len() as i32) * (5 * scale) + ((chars.len() as i32 - 1) * 2);
    let mut ox = cx - total_w / 2;
    let oy = cy - (7 * scale) / 2;
    for d in chars {
        for (ry, row) in DIGITS[d].iter().enumerate() {
            for rx in 0..5 {
                if (row >> (4 - rx)) & 1 == 0 {
                    continue;
                }
                for sy in 0..scale {
                    for sx in 0..scale {
                        let px = ox + rx * scale + sx;
                        let py = oy + ry as i32 * scale + sy;
                        if px >= 0 && px < w as i32 && py >= 0 && py < h as i32 {
                            let i = (py as usize * w + px as usize) * 4;
                            bgra[i..i + 4].copy_from_slice(&color);
                        }
                    }
                }
            }
        }
        ox += 5 * scale + 2;
    }
}

#[cfg(test)]
#[path = "sop_document_tests.rs"]
mod tests;
