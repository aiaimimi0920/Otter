//! Compare frozen premultiplied displays in output-pixel coordinates. Missing
//! coverage is distinct from a black pixel; empty margins do not dilute the ratio.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};

#[derive(Clone, Copy)]
pub enum Alignment {
    TopLeft,
    Center,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Invalid,
    Budget,
    Cancelled,
}
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    size: [u32; 2],
    pixels: &'a [u8],
}
impl<'a> Frame<'a> {
    pub fn new(size: [u32; 2], pixels: &'a [u8]) -> Result<Self, Failure> {
        if checked_image_bytes(size[0], size[1]) != Some(pixels.len()) {
            return Err(Failure::Invalid);
        }
        Ok(Self { size, pixels })
    }
    fn sample(self, origin: [u32; 2], x: u32, y: u32) -> Option<[u8; 4]> {
        let x = x.checked_sub(origin[0])?;
        let y = y.checked_sub(origin[1])?;
        if x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        let i = ((y * self.size[0] + x) * 4) as usize;
        Some(self.pixels[i..i + 4].try_into().unwrap())
    }
}
pub struct Heat {
    pub size: [u32; 2],
    pub changed: u32,
    pub covered: u32,
    pub pixels: Pixels,
}
pub fn offsets(size: [u32; 2], frame: [u32; 2], align: Alignment) -> Option<[u32; 2]> {
    let margin = [
        size[0].checked_sub(frame[0])?,
        size[1].checked_sub(frame[1])?,
    ];
    Some(match align {
        Alignment::TopLeft => [0; 2],
        Alignment::Center => margin.map(|n| n / 2),
    })
}
fn luma([b, g, r, _]: [u8; 4]) -> u8 {
    ((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8
}
pub fn compare(
    a: Frame<'_>,
    b: Frame<'_>,
    align: Alignment,
    threshold: u8,
    stop: impl Fn() -> bool,
) -> Result<Heat, Failure> {
    if threshold > 32 {
        return Err(Failure::Invalid);
    }
    let size = [a.size[0].max(b.size[0]), a.size[1].max(b.size[1])];
    let n = checked_image_bytes(size[0], size[1]).ok_or(Failure::Budget)?;
    let oa = offsets(size, a.size, align).unwrap();
    let ob = offsets(size, b.size, align).unwrap();
    if stop() {
        return Err(Failure::Cancelled);
    }
    let mut lease = pixels::reserve(n).ok_or(Failure::Budget)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(n).map_err(|_| Failure::Budget)?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(Failure::Budget);
    }
    let (mut changed, mut covered) = (0, 0);
    for y in 0..size[1] {
        if stop() {
            return Err(Failure::Cancelled);
        }
        for x in 0..size[0] {
            let (old, new) = (a.sample(oa, x, y), b.sample(ob, x, y));
            let (diff, inc, gray) = match (old, new) {
                (None, None) => {
                    bytes.extend([0; 4]);
                    continue;
                }
                (None, Some(_)) => (true, true, 0),
                (Some(_), None) => (true, false, 0),
                (Some(p), Some(q)) => {
                    // Compare displayed RGB on black and white to catch an
                    // alpha-only visual change without unpremultiplying noise.
                    let diff = (0..3).any(|i| {
                        p[i].abs_diff(q[i]) > threshold
                            || p[i]
                                .saturating_add(255 - p[3])
                                .abs_diff(q[i].saturating_add(255 - q[3]))
                                > threshold
                    });
                    (diff, luma(q) >= luma(p), luma(q) / 2)
                }
            };
            covered += 1;
            if diff {
                changed += 1;
                bytes.extend(if inc {
                    [255, 255, 0, 255]
                } else {
                    [255, 0, 255, 255]
                });
            } else {
                bytes.extend([gray, gray, gray, 128]);
            }
        }
    }
    Ok(Heat {
        size,
        changed,
        covered,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identical_threshold_and_one_pixel_have_exact_locations() {
        let base = [0, 0, 0, 255, 0, 0, 0, 255];
        let a = Frame::new([2, 1], &base).unwrap();
        let change = [0, 0, 0, 255, 17, 0, 0, 255];
        let b = Frame::new([2, 1], &change).unwrap();
        for (other, t, count, last) in [
            (a, 0, 0, [0, 0, 0, 128]),
            (b, 17, 0, [0, 0, 0, 128]),
            (b, 16, 1, [255, 255, 0, 255]),
        ] {
            let h = compare(a, other, Alignment::TopLeft, t, || false).unwrap();
            assert_eq!(h.size, [2, 1]);
            assert_eq!((h.changed, h.covered), (count, 2));
            assert_eq!(
                &h.pixels[..],
                &[[0, 0, 0, 128], last].concat(),
                "threshold {t}"
            );
        }
        assert!(matches!(
            compare(a, b, Alignment::Center, 33, || false),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            compare(a, b, Alignment::Center, 0, || true),
            Err(Failure::Cancelled)
        ));
    }
    #[test]
    fn unequal_crossed_frames_count_only_union_and_respect_alignment() {
        let pixels = [0, 0, 0, 255].repeat(3);
        let a = Frame::new([3, 1], &pixels).unwrap();
        let b = Frame::new([1, 3], &pixels).unwrap();
        for (align, overlap) in [(Alignment::TopLeft, 0), (Alignment::Center, 4)] {
            let h = compare(a, b, align, 0, || false).unwrap();
            assert_eq!(h.size, [3, 3]);
            assert_eq!((h.changed, h.covered), (4, 5));
            assert_eq!(h.pixels[overlap * 4 + 3], 128);
            assert_eq!(h.pixels.chunks_exact(4).filter(|p| p[3] == 0).count(), 4);
            assert_eq!(
                h.pixels
                    .chunks_exact(4)
                    .filter(|p| *p == [255, 0, 255, 255])
                    .count(),
                2
            );
        }
    }
}
