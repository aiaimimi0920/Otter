//! Antialiased rounded surfaces and allocation-free bitmap glyph blending.
use super::blend_opaque;

const CAP_FG: [u8; 3] = [0xFC, 0xFA, 0xF8];

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_round_rect(
    bgra: &mut [u8],
    w: u32,
    h: u32,
    [rx, ry, rw, rh]: [i32; 4],
    radius: f32,
    fill: [u8; 3],
    alpha: f32,
    border: Option<([u8; 3], f32)>,
) {
    if rw <= 0 || rh <= 0 {
        return;
    }
    let (x0, y0) = (rx.max(0) as u32, ry.max(0) as u32);
    let (x1, y1) = (
        (rx + rw).min(w as i32) as u32,
        (ry + rh).min(h as i32) as u32,
    );
    let (half_w, half_h) = (rw as f32 * 0.5, rh as f32 * 0.5);
    let rad = radius.clamp(0.0, half_w.min(half_h));
    let (cx, cy) = (rx as f32 + half_w, ry as f32 + half_h);
    let stride = w as usize * 4;
    for y in y0..y1 {
        let py = (y as f32 + 0.5 - cy).abs() - (half_h - rad);
        let row = &mut bgra[y as usize * stride..y as usize * stride + stride];
        for x in x0..x1 {
            let px = (x as f32 + 0.5 - cx).abs() - (half_w - rad);
            let sdf = px.max(0.0).hypot(py.max(0.0)) + px.max(py).min(0.0) - rad;
            let cov = (0.5 - sdf).clamp(0.0, 1.0);
            if cov > 0.0 {
                let rgb = border.filter(|&(_, bw)| sdf > -bw).map_or(fill, |b| b.0);
                let off = x as usize * 4;
                blend_opaque(&mut row[off..off + 4], rgb, (cov * alpha * 255.0) as u32);
            }
        }
    }
}

pub(super) fn draw_text(
    bgra: &mut [u8],
    w: u32,
    h: u32,
    [rx, ry, rw, rh]: [i32; 4],
    gs: i32,
    text: &str,
    alpha: f32,
) {
    let count = text.chars().count() as i32;
    let mut x = rx + (rw - (count * 6 - 1).max(0) * gs) / 2;
    let y = ry + (rh - 7 * gs) / 2;
    let (stride, a) = (w as usize * 4, (alpha * 255.0).round() as u32);
    for ch in text.chars() {
        let packed = glyph5x7(ch);
        for gr in 0..7 {
            let bits = (packed >> ((6 - gr) * 8)) as u8;
            for gc in 0..5 {
                if (bits >> (4 - gc)) & 1 == 0 {
                    continue;
                }
                for sy in 0..gs {
                    let py = y + gr as i32 * gs + sy;
                    if (0..h as i32).contains(&py) {
                        for sx in 0..gs {
                            let px = x + gc * gs + sx;
                            if (0..w as i32).contains(&px) {
                                let off = py as usize * stride + px as usize * 4;
                                blend_opaque(&mut bgra[off..off + 4], CAP_FG, a);
                            }
                        }
                    }
                }
            }
        }
        x += 6 * gs;
    }
}

fn glyph5x7(ch: char) -> u64 {
    const GLYPHS: [u64; 47] = [
        0x0E11111F111111,
        0x1E11111E11111E,
        0x0E11101010110E,
        0x1E11111111111E,
        0x1F10101E10101F,
        0x1F10101E101010,
        0x0E11101711110F,
        0x1111111F111111,
        0x0E04040404040E,
        0x0702020212120C,
        0x11121418141211,
        0x1010101010101F,
        0x111B1515111111,
        0x11191513111111,
        0x0E11111111110E,
        0x1E11111E101010,
        0x0E11111115120D,
        0x1E11111E141211,
        0x0F10100E01011E,
        0x1F040404040404,
        0x1111111111110E,
        0x11111111110A04,
        0x11111115151B11,
        0x11110A040A1111,
        0x11110A04040404,
        0x1F01020408101F,
        0x0E11131519110E,
        0x040C040404040E,
        0x0E11010204081F,
        0x1E01010E01011E,
        0x02060A121F0202,
        0x1F101E0101110E,
        0x0608101E11110E,
        0x1F010204080808,
        0x0E11110E11110E,
        0x0E11110F01020C,
        0x0004041F040400,
        0x0000001F000000,
        0x00000000060408,
        0x00000000000606,
        0x00060600060408,
        0x01020204080810,
        0x10080804020201,
        0x0E08080808080E,
        0x0E02020202020E,
        0x04040800000000,
        0x08040200000000,
    ];
    let idx = match ch.to_ascii_uppercase() {
        c @ 'A'..='Z' => Some(c as usize - 'A' as usize),
        c @ '0'..='9' => Some(26 + c as usize - '0' as usize),
        c => "+-,.;/\\[]'`".chars().position(|p| p == c).map(|i| 36 + i),
    };
    idx.map_or(0, |i| GLYPHS[i])
}
