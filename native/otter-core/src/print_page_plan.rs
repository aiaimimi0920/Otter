//! Physical printer geometry and bounded pagination of a single flattened raster.
use crate::image_smart_split::{plan_for_ideal_span_cancellable, Failure};
#[path = "print_paper.rs"]
mod paper;
pub use paper::{Device, MarginPreset, Orientation, PaperKind, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaginationMode {
    SmartSplit,
    FitOne,
    ActualSize,
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub paper: PaperKind,
    pub orientation: Orientation,
    pub margins: MarginPreset,
    pub mode: PaginationMode,
    pub footer: bool,
}
impl Settings {
    pub fn recommend(w: u32, h: u32) -> Self {
        let width = u64::from(w) * 10;
        let height = u64::from(h);
        Self {
            paper: PaperKind::A4,
            orientation: if width >= height * 14 && width <= height * 25 {
                Orientation::Landscape
            } else {
                Orientation::Portrait
            },
            margins: MarginPreset::Normal,
            mode: PaginationMode::SmartSplit,
            footer: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub source: Rect,
    pub target: Rect,
}
#[derive(Clone)]
pub struct Plan {
    pub pages: Vec<Page>,
    pub content: Rect,
    pub footer: Option<Rect>,
}

pub fn plan(
    [w, h]: [u32; 2],
    pixels: &[u8],
    settings: Settings,
    device: Device,
    stop: impl Fn() -> bool,
) -> Result<Plan, Failure> {
    if stop() {
        return Err(Failure::Cancelled);
    }
    if crate::viewport::checked_image_bytes(w, h) != Some(pixels.len()) {
        return Err(Failure::Dimensions);
    }
    let (content, footer) = device.content_area(settings)?;
    let pages = if settings.mode == PaginationMode::ActualSize {
        let (columns, rows) = (w.div_ceil(content.w), h.div_ceil(content.h));
        if u64::from(columns) * u64::from(rows) > 512 {
            return Err(Failure::TooManyParts);
        }
        let mut pages = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                if stop() {
                    return Err(Failure::Cancelled);
                }
                let (x, y) = (column * content.w, row * content.h);
                let source = Rect {
                    x,
                    y,
                    w: (w - x).min(content.w),
                    h: (h - y).min(content.h),
                };
                pages.push(Page {
                    source,
                    target: Rect {
                        x: content.x,
                        y: content.y,
                        ..source
                    },
                });
            }
        }
        pages
    } else {
        let [dx, dy] = device.dpi.map(f64::from);
        let ideal = (f64::from(content.h) * f64::from(w) * dx / (f64::from(content.w) * dy))
            .floor()
            .max(1.) as u32;
        let ranges = if settings.mode == PaginationMode::SmartSplit
            && u64::from(h) * 100 > u64::from(ideal) * 108
        {
            plan_for_ideal_span_cancellable(w, h, ideal, pixels, &stop)?.parts
        } else {
            std::iter::once(0..h).collect()
        };
        let longest = ranges
            .iter()
            .map(|r| r.end - r.start)
            .max()
            .ok_or(Failure::Dimensions)?;
        // Keep the same scale across pages, including cuts just past the theoretical target.
        let scale = (f64::from(content.w) / (f64::from(w) * dx))
            .min(f64::from(content.h) / (f64::from(longest) * dy));
        let width = ((scale * dx * f64::from(w)).round() as u32).clamp(1, content.w);
        ranges
            .into_iter()
            .map(|r| {
                let rows = r.end - r.start;
                Page {
                    source: Rect {
                        x: 0,
                        y: r.start,
                        w,
                        h: rows,
                    },
                    target: Rect {
                        x: content.x + (content.w - width) / 2,
                        y: content.y,
                        w: width,
                        h: ((scale * dy * f64::from(rows)).round() as u32).clamp(1, content.h),
                    },
                }
            })
            .collect()
    };
    Ok(Plan {
        pages,
        content,
        footer,
    })
}

#[cfg(test)]
#[path = "print_page_plan_tests.rs"]
mod tests;
