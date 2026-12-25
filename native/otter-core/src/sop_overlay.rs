//! In-place PBGRA target outlines and serials shared by the review and offline exports.
use super::{focus_control, SopRect};

const ACCENT: [u8; 4] = [0x38, 0xff, 0xd9, 0xff]; // #D9FF38
const INK: [u8; 4] = [0x11, 0x0c, 0x09, 0xff]; // #090C11

// Linear coverage in premultiplied space also preserves partially transparent edges.
fn shade(dst: &mut [u8], coverage: f32, accent: f32) {
    let coverage = coverage.clamp(0., 1.);
    let accent = accent.clamp(0., 1.);
    for (i, byte) in dst.iter_mut().enumerate() {
        let color = INK[i] as f32 * (1. - accent) + ACCENT[i] as f32 * accent;
        *byte = (color * coverage + *byte as f32 * (1. - coverage)).round() as u8;
    }
}

// Signed bounds keep the target centered at the edge of the image.
struct Outline {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    radius: i32,
}

impl Outline {
    fn control(r: SopRect) -> Self {
        // Keep the inner keyline outside the glyph of a tiny checkbox or icon.
        let pad = if r.width.min(r.height) < 16 { 3 } else { 0 };
        Self {
            left: r.x as i32 - pad,
            top: r.y as i32 - pad,
            right: r.right() as i32 - 1 + pad,
            bottom: r.bottom() as i32 - 1 + pad,
            radius: if r.width.min(r.height) <= 16 { 2 } else { 4 },
        }
    }

    fn fallback(x: i32, y: i32, radius: i32) -> Self {
        Self {
            left: x - radius * 2,
            top: y - radius,
            right: x + radius * 2,
            bottom: y + radius,
            radius: 3,
        }
    }

    // Choose the nearest side with room for a whole badge, never clamping it back onto
    // the target. Very narrow captures can keep the marker and rely on the step heading.
    fn badge(&self, w: i32, h: i32, x: i32, y: i32, radius: i32) -> Option<(i32, i32)> {
        if w <= radius * 2 || h <= radius * 2 {
            return None;
        }
        let gap = radius + 5;
        let ax = x.clamp(radius, w - 1 - radius);
        let ay = y.clamp(radius, h - 1 - radius);
        [
            (self.left - gap, ay),
            (ax, self.top - gap),
            (self.right + gap, ay),
            (ax, self.bottom + gap),
        ]
        .into_iter()
        .filter(|&(u, v)| (radius..w - radius).contains(&u) && (radius..h - radius).contains(&v))
        .min_by_key(|&(u, v)| u.abs_diff(x) + v.abs_diff(y))
    }

    fn stroke(&self, buf: &mut [u8], w: i32, h: i32, click: (i32, i32)) {
        let r = self.radius;
        // Extend the outer stroke on full buttons. A thin line directly over
        // an already highlighted selection can otherwise look like native UI.
        let extra = if self.right - self.left >= 30 && self.bottom - self.top >= 18 && r == 4 {
            2
        } else {
            0
        };
        for y in (self.top - 2 - extra).max(0)..=(self.bottom + 2 + extra).min(h - 1) {
            let dy = (self.top + r - y).max(y - self.bottom + r).max(0);
            for x in (self.left - 2 - extra).max(0)..=(self.right + 2 + extra).min(w - 1) {
                let dx = (self.left + r - x).max(x - self.right + r).max(0);
                let d2 = dx * dx + dy * dy;
                if d2 <= (r - 2).pow(2) || d2 >= (r + 3 + extra).pow(2) || (x, y) == click {
                    continue;
                }
                // A dark keyline on *both* sides keeps the highlight visible on white UI.
                let distance = (d2 as f32).sqrt() - r as f32 - 0.5;
                let edge = (-distance).max(distance - extra as f32);
                let i = (y as usize * w as usize + x as usize) * 4;
                shade(&mut buf[i..i + 4], 2.5 - edge, 1.5 - edge);
            }
        }
    }
}

/// The review hit target and the painted badge share the exact same placement.
pub fn badge_bounds(size: (u32, u32), pt: (u32, u32), control: Option<SopRect>) -> Option<SopRect> {
    if pt.0 >= size.0 || pt.1 >= size.1 || size.0.max(size.1) > i32::MAX as u32 - 64 {
        return None;
    }
    let (w, h) = (size.0 as i32, size.1 as i32);
    let (x, y) = (pt.0 as i32, pt.1 as i32);
    let target = outline(size, pt, control);
    [16, 11].into_iter().find_map(|r| {
        let (u, v) = target.badge(w, h, x, y, r)?;
        Some(SopRect {
            x: (u - r) as u32,
            y: (v - r) as u32,
            width: (2 * r + 1) as u32,
            height: (2 * r + 1) as u32,
        })
    })
}

fn outline(size: (u32, u32), pt: (u32, u32), control: Option<SopRect>) -> Outline {
    match focus_control(size, pt, control) {
        Some(r) => Outline::control(r),
        None => Outline::fallback(
            pt.0 as i32,
            pt.1 as i32,
            (size.0.min(size.1) as i32 / 3).clamp(3, 16),
        ),
    }
}

/// A zero number requests the outline alone (the caption already includes the serial).
pub fn render_step_overlay(
    bgra: &mut [u8],
    size: (u32, u32),
    step_number: usize,
    click_pt: (u32, u32),
    control_box: Option<SopRect>,
) {
    if click_pt.0 >= size.0
        || click_pt.1 >= size.1
        || size.0.max(size.1) > i32::MAX as u32 - 64
        || (size.0 as usize)
            .checked_mul(size.1 as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(bgra.len())
    {
        return;
    }
    let (w, h) = (size.0 as i32, size.1 as i32);
    let (x, y) = (click_pt.0 as i32, click_pt.1 as i32);
    // Captioned exports already rejected panes in source coordinates. Scaling a
    // valid button to a wider strip must not turn it into a fallback point box.
    let scaled = control_box.filter(|r| {
        step_number == 0
            && r.x <= click_pt.0
            && r.y <= click_pt.1
            && r.x
                .checked_add(r.width)
                .is_some_and(|end| end > click_pt.0 && end <= size.0)
            && r.y
                .checked_add(r.height)
                .is_some_and(|end| end > click_pt.1 && end <= size.1)
    });
    let target = scaled
        .map(Outline::control)
        .unwrap_or_else(|| outline(size, click_pt, control_box));
    target.stroke(bgra, w, h, (x, y));
    if step_number == 0 {
        return;
    }
    if let Some(b) = badge_bounds(size, click_pt, control_box) {
        let radius = b.width as i32 / 2;
        let (cx, cy) = (b.x as i32 + radius, b.y as i32 + radius);
        for v in cy - radius..=cy + radius {
            for u in cx - radius..=cx + radius {
                let d2 = (u - cx).pow(2) + (v - cy).pow(2);
                if d2 < (radius + 1).pow(2) {
                    let i = (v as usize * w as usize + u as usize) * 4;
                    let distance = radius as f32 - (d2 as f32).sqrt();
                    shade(&mut bgra[i..i + 4], distance + 0.5, distance - 1.5);
                }
            }
        }
        let text = step_number.clamp(1, 99).to_string();
        draw_digits(bgra, (w, h), (cx, cy), &text, INK, radius == 11);
    }
}

/// Compact digits also fit two places inside the 11px-radius long image heading.
pub(crate) fn draw_bitmap_digits(
    bgra: &mut [u8],
    w: usize,
    h: usize,
    cx: i32,
    cy: i32,
    text: &str,
    color: [u8; 4],
) {
    draw_digits(bgra, (w as i32, h as i32), (cx, cy), text, color, true);
}

fn draw_digits(
    buf: &mut [u8],
    (w, h): (i32, i32),
    (cx, cy): (i32, i32),
    text: &str,
    color: [u8; 4],
    compact: bool,
) {
    const SMALL: [[u8; 5]; 10] = [
        [0b111, 0b101, 0b101, 0b101, 0b111],
        [0b010, 0b110, 0b010, 0b010, 0b111],
        [0b111, 0b001, 0b111, 0b100, 0b111],
        [0b111, 0b001, 0b111, 0b001, 0b111],
        [0b101, 0b101, 0b111, 0b001, 0b001],
        [0b111, 0b100, 0b111, 0b001, 0b111],
        [0b111, 0b100, 0b111, 0b101, 0b111],
        [0b111, 0b001, 0b010, 0b010, 0b010],
        [0b111, 0b101, 0b111, 0b101, 0b111],
        [0b111, 0b101, 0b111, 0b001, 0b111],
    ];
    const LARGE: [[u8; 7]; 10] = [
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b00100, 0b01100, 0b10100, 0b00100, 0b00100, 0b00100, 0b11111,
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
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
    ];
    let (cols, height) = if compact { (3, 5) } else { (5, 7) };
    let mut ox = cx - ((cols + 1) * text.len() as i32 - 1);
    let oy = cy - height;
    for digit in text.bytes().filter(u8::is_ascii_digit) {
        let idx = (digit - b'0') as usize;
        let rows: &[u8] = if compact { &SMALL[idx] } else { &LARGE[idx] };
        for v in 0..height * 2 {
            let y = oy + v;
            for u in 0..cols * 2 {
                let x = ox + u;
                if (0..w).contains(&x)
                    && (0..h).contains(&y)
                    && rows[(v / 2) as usize] & (1 << (cols - 1 - u / 2)) != 0
                {
                    let i = (y as usize * w as usize + x as usize) * 4;
                    buf[i..i + 4].copy_from_slice(&color);
                }
            }
        }
        ox += 2 * (cols + 1);
    }
}
