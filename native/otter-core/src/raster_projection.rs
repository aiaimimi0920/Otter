//! Bounded premultiplied-BGRA projection to logical canvases; transparent padding, bilinear sampling, edge coverage, and immutable sources.
use crate::{
    blur::BlurError,
    crop_geometry::Rect,
    image_projection::{covered_pixels, Projection, Sampling},
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};

pub fn project_atomic(
    source: &Pixels,
    source_size: (u32, u32),
    target_size: (u32, u32),
    placement: Rect,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    project_region_atomic(
        source,
        source_size,
        target_size,
        crate::image_projection::Projection {
            source: Rect {
                x: 0.0,
                y: 0.0,
                width: source_size.0 as f64,
                height: source_size.1 as f64,
            },
            target: placement,
        },
        cancel,
    )
}

#[inline(never)]
pub fn project_region_atomic(
    source: &Pixels,
    source_size: (u32, u32),
    target_size: (u32, u32),
    mapping: crate::image_projection::Projection,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Pixels, BlurError> {
    project_region_ref(
        source,
        source_size,
        target_size,
        mapping,
        &crate::blur::cancel_check(cancel),
    )
}

pub fn project(
    source: &Pixels,
    source_size: (u32, u32),
    target_size: (u32, u32),
    placement: Rect,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    project_region(
        source,
        source_size,
        target_size,
        crate::image_projection::Projection {
            source: Rect {
                x: 0.0,
                y: 0.0,
                width: source_size.0 as f64,
                height: source_size.1 as f64,
            },
            target: placement,
        },
        cancelled,
    )
}

/// Independent bounded source-to-target regions retain pixel budgets/cancellation/full-image bilinear neighborhoods, without huge placement construction.
pub fn project_region(
    source: &Pixels,
    source_size: (u32, u32),
    target_size: (u32, u32),
    mapping: crate::image_projection::Projection,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    project_region_ref(source, source_size, target_size, mapping, &cancelled)
}

#[inline(never)]
pub fn project_region_ref(
    source: &Pixels,
    source_size: (u32, u32),
    target_size: (u32, u32),
    mapping: crate::image_projection::Projection,
    cancelled: &dyn Fn() -> bool,
) -> Result<Pixels, BlurError> {
    let bytes = checked_image_bytes(target_size.0, target_size.1).ok_or(BlurError::InvalidInput)?;
    if checked_image_bytes(source_size.0, source_size.1) != Some(source.len())
        || [mapping.source, mapping.target].iter().any(|r| {
            ![r.x, r.y, r.width, r.height, r.x + r.width, r.y + r.height]
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
                || r.width <= 0.0
                || r.height <= 0.0
        })
    {
        return Err(BlurError::InvalidInput);
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    if source_size == target_size
        && mapping.source
            == (Rect {
                x: 0.0,
                y: 0.0,
                width: source_size.0 as f64,
                height: source_size.1 as f64,
            })
        && mapping.target
            == (Rect {
                x: 0.0,
                y: 0.0,
                width: source_size.0 as f64,
                height: source_size.1 as f64,
            })
    {
        return Ok(source.clone());
    }
    let mut lease = pixels::reserve(bytes).ok_or(BlurError::BudgetExceeded)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(bytes)
        .map_err(|_| BlurError::BudgetExceeded)?;
    if !lease.grow_to(output.capacity()) {
        return Err(BlurError::BudgetExceeded);
    }
    output.resize(bytes, 0);
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    let projection = Projection::clipped(mapping.source, mapping.target, source_size)
        .ok_or(BlurError::InvalidInput)?;
    let Sampling::Region(projection) = projection else {
        return Ok(Pixels::from_reserved(output, lease));
    };
    sample_into::<false>(
        source,
        source_size,
        &mut output,
        target_size,
        projection,
        cancelled,
    )?;
    Ok(Pixels::from_reserved(output, lease))
}

// Both callers validate their own geometry and buffer sizes. A projection
// writes into transparent black; a framed effect blends over a base copy.
pub(crate) fn sample_into<const OVER: bool>(
    source: &[u8],
    source_size: (u32, u32),
    output: &mut [u8],
    target_size: (u32, u32),
    projection: Projection,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), BlurError> {
    let plan = Plan::new(source_size, target_size, projection);
    let stride = target_size.0 as usize * 4;
    for y in plan.rows.clone() {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        let start = y as usize * stride;
        plan.paint_row::<OVER>(source, y, &mut output[start..start + stride]);
    }
    if cancelled() {
        return Err(BlurError::Cancelled);
    }
    Ok(())
}

type Column = (usize, usize, f64, f64);
struct Plan {
    size: (u32, u32),
    mapping: Projection,
    cols: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
    table: Option<(Vec<Option<Column>>, crate::byte_budget::Lease)>,
}

impl Plan {
    // Keep allocation and sampling independent of the caller's stop callback.
    #[inline(never)]
    fn new(size: (u32, u32), target: (u32, u32), mapping: Projection) -> Self {
        let r = mapping.target;
        let cols = covered_pixels(r.x, r.x + r.width, target.0);
        let rows = if cols.is_empty() {
            0..0
        } else {
            covered_pixels(r.y, r.y + r.height, target.1)
        };
        let mut plan = Self {
            size,
            mapping,
            cols,
            rows,
            table: None,
        };
        if !plan.rows.is_empty() {
            plan.table = plan.cache_columns();
        }
        plan
    }

    // Optional cache only: a tight shared budget falls back to the exact same
    // coordinate calculation, without allocating an intermediate scaled image.
    fn cache_columns(&self) -> Option<(Vec<Option<Column>>, crate::byte_budget::Lease)> {
        let bytes = size_of::<Option<Column>>();
        let mut lease = pixels::reserve(self.cols.len() * bytes)?;
        let mut table = Vec::new();
        table.try_reserve_exact(self.cols.len()).ok()?;
        if !lease.grow_to(table.capacity() * bytes) {
            return None;
        }
        table.extend(self.cols.clone().map(|x| self.column(x)));
        Some((table, lease))
    }

    fn column(&self, x: u32) -> Option<Column> {
        let sw = self.size.0;
        let Projection {
            source: region,
            target: placement,
        } = self.mapping;
        let right_edge = placement.x + placement.width;
        let left = (x as f64).max(placement.x);
        let right = (x as f64 + 1.0).min(right_edge);
        if right <= left {
            return None;
        }
        let sx = (region.x + ((left + right) * 0.5 - placement.x) * region.width / placement.width
            - 0.5)
            .clamp(0.0, sw as f64 - 1.0);
        let x0 = sx.floor() as u32;
        let x1 = (x0 + 1).min(sw - 1);
        Some((
            x0 as usize * 4,
            x1 as usize * 4,
            sx - x0 as f64,
            right - left,
        ))
    }

    #[inline(never)]
    fn paint_row<const OVER: bool>(&self, source: &[u8], y: u32, out_row: &mut [u8]) {
        let (sw, sh) = self.size;
        let sw_bytes = sw as usize * 4;
        let Projection {
            source: region,
            target: placement,
        } = self.mapping;
        let bottom_edge = placement.y + placement.height;
        let top = (y as f64).max(placement.y);
        let bottom = (y as f64 + 1.0).min(bottom_edge);
        let height_cov = bottom - top;
        if height_cov <= 0.0 {
            return;
        }
        let sy = (region.y
            + ((top + bottom) * 0.5 - placement.y) * region.height / placement.height
            - 0.5)
            .clamp(0.0, sh as f64 - 1.0);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh as usize - 1);
        let fy = sy - y0 as f64;
        let wy0 = 1.0 - fy;
        let row0 = &source[y0 * sw_bytes..(y0 + 1) * sw_bytes];
        let row1 = &source[y1 * sw_bytes..(y1 + 1) * sw_bytes];
        let pixels =
            &mut out_row.as_chunks_mut::<4>().0[self.cols.start as usize..self.cols.end as usize];
        for (idx, dst) in pixels.iter_mut().enumerate() {
            let sample = match &self.table {
                Some((vec, _)) => vec[idx],
                None => self.column(self.cols.start + idx as u32),
            };
            let Some((x0_b, x1_b, fx, width_cov)) = sample else {
                continue;
            };
            let coverage = width_cov * height_cov;
            let wx0 = 1.0 - fx;
            let p00 = &row0[x0_b..x0_b + 4];
            let p10 = &row0[x1_b..x1_b + 4];
            let p01 = &row1[x0_b..x0_b + 4];
            let p11 = &row1[x1_b..x1_b + 4];
            let mut sampled = [0u8; 4];
            for channel in 0..4 {
                let a = p00[channel] as f64 * wx0 + p10[channel] as f64 * fx;
                let b = p01[channel] as f64 * wx0 + p11[channel] as f64 * fx;
                sampled[channel] = ((a * wy0 + b * fy) * coverage).round() as u8;
            }
            if OVER {
                if sampled == [0; 4] {
                    continue;
                }
                let keep = 255 - sampled[3];
                for i in 0..4 {
                    dst[i] = sampled[i].saturating_add(crate::layer_raster::mul(dst[i], keep));
                }
            } else {
                *dst = sampled;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uncached_sampling_preserves_fractional_edges_and_source_over() {
        let mapping = Projection {
            source: Rect {
                x: 0.0,
                y: 0.0,
                width: 2.0,
                height: 1.0,
            },
            target: Rect {
                x: 0.5,
                y: 0.0,
                width: 2.0,
                height: 1.0,
            },
        };
        let mut plan = Plan::new((2, 1), (4, 1), mapping);
        assert!(plan.table.is_some());
        let source = [0, 0, 48, 64, 80, 40, 0, 128];
        for cached in [true, false] {
            if !cached {
                // Simulate denied column storage without exhausting the shared pool.
                plan.table = None;
            }
            let mut projected = [0; 16];
            plan.paint_row::<false>(&source, 0, &mut projected);
            assert_eq!(
                projected,
                [0, 0, 24, 32, 40, 20, 24, 96, 40, 20, 0, 64, 0, 0, 0, 0],
                "cached={cached}"
            );
            let mut blended = [255; 16];
            plan.paint_row::<true>(&source, 0, &mut blended);
            assert_eq!(
                blended,
                [223, 223, 247, 255, 199, 179, 183, 255, 231, 211, 191, 255, 255, 255, 255, 255],
                "cached={cached}"
            );
        }
    }

    #[test]
    fn identity_shares_storage_and_letterbox_remains_transparent() {
        let source: Pixels = [20, 40, 60, 128].repeat(4).into();
        let full = Rect {
            x: 0.0,
            y: 0.0,
            width: 2.0,
            height: 2.0,
        };
        assert!(project(&source, (2, 2), (2, 2), full, || false)
            .unwrap()
            .same_storage(&source));
        let output = project(&source, (2, 2), (4, 2), Rect { x: 1.0, ..full }, || false).unwrap();
        assert_eq!(output.len(), 4 * 2 * 4);
        for row in output.chunks_exact(16) {
            assert_eq!(&row[..4], &[0; 4]);
            assert_eq!(&row[4..12], &[20, 40, 60, 128, 20, 40, 60, 128]);
            assert_eq!(&row[12..], &[0; 4]);
        }
    }
    #[test]
    fn crop_and_fractional_edge_coverage_sample_premultiplied_channels() {
        let source: Pixels = vec![10, 20, 30, 255, 40, 50, 60, 255].into();
        let cropped = project(
            &source,
            (2, 1),
            (1, 1),
            Rect {
                x: -1.0,
                y: 0.0,
                width: 2.0,
                height: 1.0,
            },
            || false,
        )
        .unwrap();
        assert_eq!(&cropped[..], &[40, 50, 60, 255]);
        let half: Pixels = vec![20, 40, 60, 128].into();
        let output = project(
            &half,
            (1, 1),
            (2, 1),
            Rect {
                x: 0.5,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            || false,
        )
        .unwrap();
        assert_eq!(&output[..], &[10, 20, 30, 64, 10, 20, 30, 64]);
    }
    #[test]
    fn clipped_fractional_placement_leaves_uncovered_rows_and_columns_clear() {
        let source: Pixels = vec![80, 120, 160, 200].into();
        let bounds = Rect {
            x: -0.5,
            y: 2.5,
            width: 1.0,
            height: 2.0,
        };
        let output = project(&source, (1, 1), (3, 4), bounds, || false).unwrap();
        assert_eq!(output.len(), 3 * 4 * 4);
        for (index, pixel) in output.chunks_exact(4).enumerate() {
            assert_eq!(
                pixel,
                match index {
                    6 => &[20, 30, 40, 50],
                    9 => &[40, 60, 80, 100],
                    _ => &[0; 4],
                }
            );
        }
        let outside = Rect { x: 3.0, ..bounds };
        let output = project(&source, (1, 1), (3, 4), outside, || false).unwrap();
        assert_eq!(&output[..], &[0; 3 * 4 * 4]);
    }

    #[test]
    fn cancellation_and_invalid_geometry_preserve_source() {
        let source: Pixels = vec![255; 16].into();
        let rect = Rect {
            x: 1.0,
            y: 0.0,
            width: 2.0,
            height: 2.0,
        };
        let calls = std::cell::Cell::new(0);
        assert!(matches!(
            project(&source, (2, 2), (4, 4), rect, || {
                calls.set(calls.get() + 1);
                calls.get() > 2
            }),
            Err(BlurError::Cancelled)
        ));
        assert!(matches!(
            project(
                &source,
                (2, 2),
                (4, 4),
                Rect {
                    width: f64::NAN,
                    ..rect
                },
                || false
            ),
            Err(BlurError::InvalidInput)
        ));
        assert!(source.iter().all(|value| *value == 255));
    }
}
