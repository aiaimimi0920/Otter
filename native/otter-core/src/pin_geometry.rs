//! Pin windows scale around pointers in physical pixels; enforce budgets before swap-chain-buffer creation.
#[path = "pin_wheel_geometry.rs"]
pub mod wheel;
pub use wheel::WheelZoom;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub fn zoom(rect: PinRect, pointer: (i32, i32), steps: f32) -> Option<PinRect> {
    if rect.width == 0 || rect.height == 0 || !steps.is_finite() {
        return None;
    }
    let factor = 1.1_f64.powf(f64::from(steps.clamp(-32.0, 32.0)));
    let (width, height) = bounded_size(rect, factor)?;
    let anchor = |position: i32, mouse: i32, old: u32, new: u32| {
        (f64::from(mouse)
            - (f64::from(mouse) - f64::from(position)) * f64::from(new) / f64::from(old))
        .round() as i32
    };
    Some(PinRect {
        x: anchor(rect.x, pointer.0, rect.width, width),
        y: anchor(rect.y, pointer.1, rect.height, height),
        width,
        height,
    })
}
/// Aspect-locked dragging fixes the initial top-left corner; use the larger normalized-displacement axis and always derive from initial dimensions.
pub fn resize_drag(rect: PinRect, delta: (i64, i64)) -> Option<PinRect> {
    if rect.width == 0 || rect.height == 0 {
        return None;
    }
    let dx = delta.0 as f64 / f64::from(rect.width);
    let dy = delta.1 as f64 / f64::from(rect.height);
    let factor = 1.0 + if dx.abs() >= dy.abs() { dx } else { dy };
    let (width, height) = bounded_size(rect, factor)?;
    rect.x.checked_add(width as i32)?;
    rect.y.checked_add(height as i32)?;
    Some(PinRect {
        width,
        height,
        ..rect
    })
}
fn bounded_size(rect: PinRect, factor: f64) -> Option<(u32, u32)> {
    let max_factor = (8192.0 / f64::from(rect.width.max(rect.height)))
        .min((16_777_216.0 / (f64::from(rect.width) * f64::from(rect.height))).sqrt());
    let min_factor = 1.0 / f64::from(rect.width.min(rect.height));
    if max_factor < min_factor {
        return None;
    }
    let factor = factor.clamp(min_factor, max_factor);
    let width = (f64::from(rect.width) * factor).floor().max(1.0) as u32;
    let height = (f64::from(rect.height) * factor).floor().max(1.0) as u32;
    Some((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_resize_preserves_anchor_ratio_and_budget_from_initial_snapshot() {
        let rect = PinRect {
            x: -500,
            y: -200,
            width: 200,
            height: 100,
        };
        assert_eq!(resize_drag(rect, (0, 0)), Some(rect));
        assert_eq!(
            resize_drag(rect, (100, 0)),
            Some(PinRect {
                width: 300,
                height: 150,
                ..rect
            })
        );
        assert_eq!(resize_drag(rect, (0, 50)), resize_drag(rect, (100, 0)));
        for delta in [(i64::MAX, i64::MAX), (i64::MIN, i64::MIN), (13, 7)] {
            let next = resize_drag(rect, delta).unwrap();
            assert_eq!((next.x, next.y), (rect.x, rect.y));
            assert!(next.width <= 8192 && next.height <= 8192);
            assert!(u64::from(next.width) * u64::from(next.height) <= 16_777_216);
            assert!((i64::from(next.width) - 2 * i64::from(next.height)).abs() <= 1);
        }
        assert!(resize_drag(
            PinRect {
                x: i32::MAX,
                ..rect
            },
            (0, 0)
        )
        .is_none());
    }
    #[test]
    fn negative_monitor_anchor_is_preserved() {
        let before = PinRect {
            x: -1000,
            y: -200,
            width: 800,
            height: 400,
        };
        assert_eq!(
            zoom(before, (-800, 100), 3.0),
            Some(PinRect {
                x: -1066,
                y: -299,
                width: 1064,
                height: 532,
            })
        );
    }
    #[test]
    fn zoom_reaches_independent_swapchain_limits_and_stays_at_each_limit() {
        let rect = |width, height| PinRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        for (start, steps, limit) in [
            (rect(2048, 2048), 32.0, rect(4096, 4096)),
            (rect(4096, 1), 32.0, rect(8192, 2)),
            (rect(4, 2), -32.0, rect(2, 1)),
        ] {
            assert_eq!(zoom(start, (0, 0), steps), Some(limit));
            assert_eq!(zoom(limit, (0, 0), steps), Some(limit));
        }
        assert!(zoom(rect(4, 2), (0, 0), f32::NAN).is_none());
    }
}
