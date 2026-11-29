//! Opaque redaction in physical pixel coordinates. A row covers a unit-height
//! strip, not just its center: even very thin rotated masks overwrite edge pixels.
use crate::viewport::{checked_image_bytes, Point};

type Vertex = (f64, f64);
fn vertex(p: Point) -> Vertex {
    (f64::from(p.x), f64::from(p.y))
}

pub enum Mask<'a> {
    Quad([Point; 4]),
    Brush { points: &'a [Point], width: f32 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidSurface,
    InvalidMask,
}

struct Surface<F> {
    emit: F,
    width: u32,
    height: u32,
}

impl<F: FnMut(u32, u32, u32)> Surface<F> {
    fn span(&mut self, y: u32, left: f64, right: f64) {
        let x0 = (left.floor() as u32).min(self.width);
        let x1 = (right.ceil() as u32).min(self.width);
        if x0 >= x1 {
            return;
        }
        (self.emit)(y, x0, x1);
    }

    fn polygon(&mut self, quad: [Vertex; 4]) {
        let top = quad.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let bottom = quad.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        for row in top.floor() as u32..(bottom.ceil() as u32).min(self.height) {
            let y = f64::from(row);
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..4 {
                let (a, b) = (quad[i], quad[(i + 1) % 4]);
                let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                if b.1 < y || a.1 > y + 1. {
                    continue;
                }
                let (x0, x1) = if a.1 == b.1 {
                    (a.0, b.0)
                } else {
                    let at = |h: f64| a.0 + (b.0 - a.0) * ((h - a.1) / (b.1 - a.1));
                    (at(y.max(a.1)), at((y + 1.).min(b.1)))
                };
                left = left.min(x0.min(x1));
                right = right.max(x0.max(x1));
            }
            self.span(row, left, right);
        }
    }

    fn disc(&mut self, (x, y): Vertex, r: f64) {
        for row in (y - r).floor() as u32..((y + r).ceil() as u32).min(self.height) {
            let h = f64::from(row);
            let dy = y - y.clamp(h, h + 1.);
            let dx = ((r - dy.abs()) * (r + dy.abs())).max(0.).sqrt();
            self.span(row, x - dx, x + dx);
        }
    }
}

/// Overwrite PBGRA working pixels without reading hidden colors, allocating
/// a second image, or blending alpha. Reject malformed geometry before writing.
pub fn overwrite(
    bytes: &mut [u8],
    size: (u32, u32),
    mask: Mask<'_>,
    rgb: [u8; 3],
) -> Result<(), Error> {
    if checked_image_bytes(size.0, size.1) != Some(bytes.len()) {
        return Err(Error::InvalidSurface);
    }
    let pixel = [rgb[2], rgb[1], rgb[0], 255];
    spans(size, mask, |y, x0, x1| {
        let row = y as usize * size.0 as usize * 4;
        for p in bytes[row + x0 as usize * 4..row + x1 as usize * 4].chunks_exact_mut(4) {
            p.copy_from_slice(&pixel);
        }
    })
}

/// Device-pixel spans shared by CPU and native opaque render targets.
pub fn spans(
    size: (u32, u32),
    mask: Mask<'_>,
    emit: impl FnMut(u32, u32, u32),
) -> Result<(), Error> {
    let finite = |p: &Point| p.x.is_finite() && p.y.is_finite();
    let mut surface = Surface {
        emit,
        width: size.0,
        height: size.1,
    };
    match mask {
        Mask::Quad(points) => {
            let q = points.map(vertex);
            let turns = [0, 1, 2, 3].map(|i| {
                let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
                (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
            });
            if !points.iter().all(finite)
                || !(turns.iter().all(|&t| t > 0.) || turns.iter().all(|&t| t < 0.))
            {
                return Err(Error::InvalidMask);
            }
            surface.polygon(q);
        }
        Mask::Brush { points, width } => {
            if points.is_empty() || !points.iter().all(finite) || !width.is_finite() || width <= 0.
            {
                return Err(Error::InvalidMask);
            }
            let r = f64::from(width) / 2.;
            let mut previous = vertex(points[0]);
            surface.disc(previous, r);
            for &point in &points[1..] {
                let b = vertex(point);
                let a = previous;
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let length = dx.hypot(dy);
                if length == 0. {
                    continue;
                }
                let (x, y) = (-dy / length * r, dx / length * r);
                surface.polygon([
                    (a.0 + x, a.1 + y),
                    (b.0 + x, b.1 + y),
                    (b.0 - x, b.1 - y),
                    (a.0 - x, a.1 - y),
                ]);
                surface.disc(b, r);
                previous = b;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: f32, y: f32) -> Point {
        Point { x, y }
    }
    #[test]
    fn subpixel_rotated_quad_replaces_entire_edge_pixels_in_both_windings() {
        let q = [p(1.1, 1.1), p(4.9, 2.1), p(4.9, 2.2), p(1.1, 1.2)];
        for quad in [q, [q[3], q[2], q[1], q[0]]] {
            let mut bytes = [73; 6 * 4 * 4];
            overwrite(&mut bytes, (6, 4), Mask::Quad(quad), [11, 22, 33]).unwrap();
            for y in 0..4 {
                for x in 0..6 {
                    let hit = (y == 1 && (1..5).contains(&x)) || (y == 2 && x == 4);
                    assert_eq!(
                        &bytes[(6 * y + x) * 4..(6 * y + x + 1) * 4],
                        if hit { &[33, 22, 11, 255] } else { &[73; 4] }
                    );
                }
            }
        }
    }
    #[test]
    fn brush_clips_caps_and_rejects_invalid_tail_before_writing() {
        let mut bytes = [19; 4 * 3 * 4];
        for end in [p(f32::NAN, 0.), p(2.25, 1.)] {
            let result = overwrite(
                &mut bytes,
                (4, 3),
                Mask::Brush {
                    points: &[p(-2., 1.), end],
                    width: 0.5,
                },
                [0; 3],
            );
            if end.x.is_nan() {
                assert_eq!(result, Err(Error::InvalidMask));
                assert_eq!(bytes, [19; 48]);
            } else {
                result.unwrap();
                for (i, pixel) in bytes.chunks_exact(4).enumerate() {
                    assert_eq!(
                        pixel,
                        if i < 8 && i % 4 < 3 {
                            &[0, 0, 0, 255]
                        } else {
                            &[19; 4]
                        }
                    );
                }
            }
        }
    }
}
