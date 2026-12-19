//! Keep the selection as bounded document-space geometry until the user
//! explicitly chooses Copy or AI. Transparent BGRA is the editable region.
use super::{pixels, Coord, Pixels, BOX, LASSO, MASK};

pub(super) const MAX_POINTS: usize = 8192;
const MAX_SPANS: usize = 1_048_576;

pub(super) enum Selection {
    Box {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Lasso(Vec<Coord>),
    Paint(Vec<(u32, Vec<Coord>)>),
}

pub(super) fn select(
    selection: &mut Option<Selection>,
    tool: u16,
    points: Vec<Coord>,
    radius: u32,
) -> bool {
    if points.is_empty() || points.len() > MAX_POINTS {
        return false;
    }
    let a = points[0];
    let b = points[points.len() - 1];
    *selection = Some(match tool {
        BOX => Selection::Box {
            x: a.0.min(b.0) as u32,
            y: a.1.min(b.1) as u32,
            width: a.0.abs_diff(b.0) + 1,
            height: a.1.abs_diff(b.1) + 1,
        },
        LASSO if points.len() >= 3 => Selection::Lasso(points),
        MASK => {
            if let Some(Selection::Paint(strokes)) = selection {
                if points.len() + strokes.iter().map(|(_, p)| p.len()).sum::<usize>() > MAX_POINTS {
                    return false;
                }
                strokes.push((radius, points));
                return true;
            }
            Selection::Paint(vec![(radius, points)])
        }
        _ => return false,
    });
    true
}

impl Selection {
    pub(super) fn rasterize(&self, (w, h): (u32, u32)) -> Option<Pixels> {
        let len = crate::viewport::checked_image_bytes(w, h)?;
        let mut budget = pixels::reserve(len)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(len).ok()?;
        if !budget.grow_to(bytes.capacity()) {
            return None;
        }
        bytes.resize(len, 255);
        let mut changed = false;
        // Bound repeated work from dense, self-overlapping paths separately
        // from the allocation lease. Never publish a partial selection.
        let mut writes = (w as usize * h as usize).max(16_777_216);
        let mut fill = |y: i32, left: i32, right: i32| {
            let l = left.max(0);
            let r = right.min(w as i32);
            if l < r && (0..h as i32).contains(&y) {
                writes = writes.checked_sub((r - l) as usize)?;
                let row = y as usize * w as usize;
                bytes[(row + l as usize) * 4..(row + r as usize) * 4].fill(0);
                changed = true;
            }
            Some(())
        };
        match self {
            Self::Box {
                x,
                y,
                width,
                height,
            } => {
                for row in *y..y + height {
                    fill(row as i32, *x as i32, (x + width) as i32)?;
                }
            }
            Self::Lasso(points) => polygon(points, h, fill)?,
            Self::Paint(strokes) => {
                let mut spans = MAX_SPANS;
                for (radius, points) in strokes {
                    stroke(points, *radius as i32, &mut spans, &mut fill)?;
                }
            }
        }
        changed.then(|| Pixels::from_reserved(bytes, budget))
    }
}

/// Even-odd fill at pixel centers; the half-open y range counts shared
/// vertices once. Budget crossings before building the scanline table.
fn polygon(
    points: &[Coord],
    height: u32,
    mut fill: impl FnMut(i32, i32, i32) -> Option<()>,
) -> Option<()> {
    let mut remaining = MAX_SPANS;
    let mut rows = vec![Vec::<i32>::new(); height as usize];
    let mut a = *points.last()?;
    for &b in points {
        let (top, bottom) = if a.1 < b.1 { (a, b) } else { (b, a) };
        remaining = remaining.checked_sub((bottom.1 - top.1) as usize)?;
        for y in top.1..bottom.1 {
            let t = (f64::from(y - top.1) + 0.5) / f64::from(bottom.1 - top.1);
            let x = f64::from(top.0) + t * f64::from(bottom.0 - top.0);
            rows.get_mut(y as usize)?.push((x - 0.5).ceil() as i32);
        }
        a = b;
    }
    for (y, mut crossings) in rows.into_iter().enumerate() {
        otter_core::sort::i32s(&mut crossings);
        for pair in crossings.chunks_exact(2) {
            fill(y as i32, pair[0], pair[1])?;
        }
    }
    Some(())
}

fn stroke(
    points: &[Coord],
    radius: i32,
    spans: &mut usize,
    fill: &mut impl FnMut(i32, i32, i32) -> Option<()>,
) -> Option<()> {
    let mut previous = *points.first()?;
    let circle: Vec<i32> = (-radius..=radius)
        .map(|dy| (radius * radius - dy * dy).isqrt())
        .collect();
    for &next in points {
        let dx = next.0 - previous.0;
        let dy = next.1 - previous.1;
        // Sample at least twice per radius so coalesced moves stay connected.
        let spacing = (radius / 2).max(1);
        let steps = ((dx.abs().max(dy.abs()) + spacing - 1) / spacing).max(1);
        *spans = spans.checked_sub(steps as usize * circle.len())?;
        for i in 1..=steps {
            let x = previous.0 + dx * i / steps;
            let y = previous.1 + dy * i / steps;
            for (row, &half) in circle.iter().enumerate() {
                fill(y + row as i32 - radius, x - half, x + half + 1)?;
            }
        }
        previous = next;
    }
    Some(())
}
