//! Mainline CSS session frames to physical screen frames: backendRects.ts Math.round followed by the overlay window's client origin.
use crate::pin_geometry::PinRect;
#[path = "session_placement_inverse.rs"]
pub mod inverse;

/// Logical session bounds shared by placement and the host window metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
otter_core::impl_json_object! {
    for Rect (allow_unknown) {
        req "x" => x: f64,
        req "y" => y: f64,
        req "w" => w: f64,
        req "h" => h: f64,
    }
}
impl Rect {
    pub fn valid(&self) -> bool {
        [self.x, self.y, self.w, self.h]
            .iter()
            .all(|value| value.is_finite())
            && self.w > 0.0
            && self.h > 0.0
            && [self.x, self.y, self.x + self.w, self.y + self.h]
                .iter()
                .all(|value| *value >= i32::MIN as f64 && *value <= i32::MAX as f64)
            && self.w <= i32::MAX as f64
            && self.h <= i32::MAX as f64
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub origin: (i32, i32),
    /// Compatible with mainline overlay devicePixelRatio, not the DPI of the monitor hosting the pin to be created.
    pub scale: f64,
}
#[derive(Debug, PartialEq)]
pub enum Error {
    Geometry,
    Capacity,
}
impl Space {
    pub fn physical(self, rect: Rect) -> Result<PinRect, Error> {
        if !self.scale.is_finite()
            || self.scale <= 0.0
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.w.is_finite()
            || !rect.h.is_finite()
            || rect.w <= 0.0
            || rect.h <= 0.0
        {
            return Err(Error::Geometry);
        }
        // JS rounds half-integers toward positive infinity; Rust f64::round differs for negative halves and cannot substitute.
        let round = |value: f64| (value * self.scale + 0.5).floor();
        let x = round(rect.x) + f64::from(self.origin.0);
        let y = round(rect.y) + f64::from(self.origin.1);
        let width = round(rect.w);
        let height = round(rect.h);
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || x < i32::MIN as f64
            || y < i32::MIN as f64
            || x + width > i32::MAX as f64
            || y + height > i32::MAX as f64
            || width < 1.0
            || height < 1.0
        {
            return Err(Error::Geometry);
        }
        if width > 8192.0 || height > 8192.0 || width * height > 16_777_216.0 {
            return Err(Error::Capacity);
        }
        Ok(PinRect {
            x: x as i32,
            y: y as i32,
            width: width as u32,
            height: height as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn css_rounding_precedes_negative_overlay_origin_translation() {
        let space = Space {
            origin: (-1920, -200),
            scale: 1.5,
        };
        let physical = space
            .physical(Rect {
                x: -1.0,
                y: 1.0,
                w: 100.25,
                h: 50.5,
            })
            .unwrap();
        assert_eq!(
            (physical.x, physical.y, physical.width, physical.height),
            (-1921, -198, 150, 76)
        );
        let zero = space
            .physical(Rect {
                x: -1.0 / 3.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            })
            .unwrap();
        assert_eq!(zero.x, -1920);
    }
    #[test]
    fn bad_scale_overflow_tiny_frames_and_surface_budget_are_rejected() {
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                Space {
                    origin: (0, 0),
                    scale
                }
                .physical(rect),
                Err(Error::Geometry)
            );
        }
        let space = Space {
            origin: (0, 0),
            scale: 1.0,
        };
        assert_eq!(
            space.physical(Rect { w: 0.1, ..rect }),
            Err(Error::Geometry)
        );
        assert_eq!(
            space.physical(Rect {
                x: i32::MAX as f64,
                ..rect
            }),
            Err(Error::Geometry)
        );
        let edge = Rect { w: 8192.0, ..rect };
        assert_eq!(space.physical(edge).unwrap().width, 8192);
        assert_eq!(
            space.physical(Rect { w: 8193.0, ..rect }),
            Err(Error::Capacity)
        );
        let area = Rect {
            w: 4096.0,
            h: 4096.0,
            ..rect
        };
        assert_eq!(space.physical(area).unwrap().height, 4096);
        assert_eq!(
            space.physical(Rect { h: 4097.0, ..area }),
            Err(Error::Capacity)
        );
    }
}
