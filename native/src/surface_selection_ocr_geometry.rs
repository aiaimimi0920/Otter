//! A pin's OCR boxes need visual reading order, not engine enumeration order.
//! Keep only indices; ordinary Surface selection stays in scene order.
use super::*;
use crate::surface_clip::Rect;

struct Row {
    top: f32,
    bottom: f32,
    span: Range<usize>,
}

pub(super) struct Order {
    rows: Vec<Row>,
    indices: Vec<usize>,
    ranks: Vec<usize>,
}

fn center(r: Rect) -> f32 {
    (r.top + r.bottom) * 0.5
}

fn same_line(a: Rect, b: Rect) -> bool {
    let height = (a.bottom - a.top).min(b.bottom - b.top);
    a.bottom.min(b.bottom) - a.top.max(b.top) >= height * 0.5
}

fn distance(v: f32, start: f32, end: f32) -> f32 {
    (v - v.clamp(start, end)).abs()
}

pub(super) fn visible(item: &TextItem) -> bool {
    item.selectable() && ocr::run(item) && !item.clip().empty()
}

impl Order {
    // Build once on mouse down or reflow. Never sort or clone text on pointer moves.
    pub(super) fn new(text: &TextFrame) -> Self {
        let items = text.items();
        let bounds = |i: &usize| items[*i].clip();
        let mut indices: Vec<_> = (0..items.len()).filter(|&i| visible(&items[i])).collect();
        indices.sort_by(|a, b| center(bounds(a)).total_cmp(&center(bounds(b))));
        let mut rows = Vec::new();
        let mut start = 0;
        while start < indices.len() {
            let anchor = bounds(&indices[start]);
            let mut end = start + 1;
            let (mut top, mut bottom) = (anchor.top, anchor.bottom);
            while let Some(r) = indices
                .get(end)
                .map(bounds)
                .filter(|r| same_line(anchor, *r))
            {
                top = top.min(r.top);
                bottom = bottom.max(r.bottom);
                end += 1;
            }
            indices[start..end].sort_by(|a, b| bounds(a).left.total_cmp(&bounds(b).left));
            rows.push(Row {
                top,
                bottom,
                span: start..end,
            });
            start = end;
        }
        let mut ranks = vec![usize::MAX; items.len()];
        for (rank, &index) in indices.iter().enumerate() {
            ranks[index] = rank;
        }
        Self {
            rows,
            indices,
            ranks,
        }
    }

    pub(super) fn rank(&self, index: usize) -> Option<usize> {
        self.ranks.get(index).copied().filter(|&i| i != usize::MAX)
    }

    // Reflow can reorder indices or change their owner. Never reuse an index
    // against another text frame without checking identity and reading order.
    pub(super) fn reconcile(&mut self, current: &TextFrame, next: &TextFrame) -> bool {
        let order = Self::new(next);
        if self.indices.len() != order.indices.len()
            || !self
                .runs()
                .zip(order.runs())
                .all(|((row, i), (new_row, j))| {
                    let a = &current.items()[i];
                    let b = &next.items()[j];
                    row == new_row && a.node_id() == b.node_id() && a.layout().same_text(b.layout())
                })
        {
            return false;
        }
        *self = order;
        true
    }

    pub(super) fn runs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.rows.iter().enumerate().flat_map(move |(line, row)| {
            self.indices[row.span.clone()]
                .iter()
                .map(move |&i| (line, i))
        })
    }

    pub(super) fn target<'a>(&self, text: &'a TextFrame, [x, y]: [f32; 2]) -> Option<&'a TextItem> {
        // A short second line must still own its entire trailing whitespace,
        // even when a much longer first line is directly above the pointer.
        let dy = |row: &Row| distance(y, row.top, row.bottom);
        let row = self.rows.iter().min_by(|a, b| dy(a).total_cmp(&dy(b)))?;
        let dx = |r: Rect| distance(x, r.left, r.right);
        self.indices[row.span.clone()]
            .iter()
            .map(|&i| &text.items()[i])
            .min_by(|a, b| {
                dx(a.clip()).total_cmp(&dx(b.clip())).then_with(|| {
                    distance(y, a.clip().top, a.clip().bottom).total_cmp(&distance(
                        y,
                        b.clip().top,
                        b.clip().bottom,
                    ))
                })
            })
    }
}

// WinRT may split one expression into several boxes. Allow a press a short
// distance outside a box without turning the rest of the pin into an I-beam.
pub(super) fn hit_box(r: Rect) -> Rect {
    let height = r.bottom - r.top;
    let dx = (height * 0.75).clamp(4., 16.);
    let dy = (height * 0.2).clamp(2., 5.);
    Rect {
        left: r.left - dx,
        top: r.top - dy,
        right: r.right + dx,
        bottom: r.bottom + dy,
    }
}

impl Presentation {
    pub(crate) fn ocr_nearby_run(&self, [x, y]: [f32; 2]) -> Option<&str> {
        let cost = |r: Rect| {
            let dx = distance(x, r.left, r.right);
            let dy = distance(y, r.top, r.bottom);
            dx * dx + 4. * dy * dy
        };
        self.text
            .items()
            .iter()
            .filter(|item| {
                if !visible(item) {
                    return false;
                }
                let r = hit_box(item.clip());
                x >= r.left && x < r.right && y >= r.top && y < r.bottom
            })
            .min_by(|a, b| cost(a.clip()).total_cmp(&cost(b.clip())))
            .map(TextItem::node_id)
    }

    pub(crate) fn ocr_hit_boxes(&self) -> impl Iterator<Item = Rect> + '_ {
        self.text
            .items()
            .iter()
            .filter(|item| visible(item))
            .map(|item| hit_box(item.clip()))
    }
}

// OCR text is invisible. The measured fallback font often stops well before
// the last source glyph. Invert this same mapping for hits, paint and copy.
fn scale(item: &TextItem) -> f32 {
    let layout = item.layout();
    let width = layout.size()[0];
    if layout.line_count() == 1
        && width > 0.
        && item.allocated()[0] > 0.
        && item.node_id().starts_with("ocr-text-")
    {
        item.allocated()[0] / width
    } else {
        1.
    }
}

pub(super) fn layout_point(item: &TextItem, [x, y]: [f32; 2]) -> [f32; 2] {
    let [left, top] = item.origin();
    let r = item.clip();
    let layout = item.layout();
    let y = if layout.line_count() == 1 {
        center(r)
    } else if x >= left + item.allocated()[0] - 0.01 && item.node_id().starts_with("ocr-text-") {
        // An edit can run out of safe paper. Dragging past the right edge of
        // its last visible row must still reach the end of the saved text.
        // Interior hits and the ends of earlier rows remain character-accurate.
        let height = layout.size()[1];
        let pitch = height / layout.line_count().max(1) as f32;
        let available = item.allocated()[1];
        if height > available + 0.5 && y >= top + available - pitch {
            top + height - pitch * 0.5
        } else {
            y
        }
    } else {
        y
    };
    [left + (x.clamp(r.left, r.right) - left) / scale(item), y]
}

pub(super) fn frame_rect(item: &TextItem, r: Rect) -> Rect {
    let [x, y] = item.origin();
    let sx = scale(item);
    Rect {
        left: x + r.left * sx,
        top: y + r.top,
        right: x + r.right * sx,
        bottom: y + r.bottom,
    }
    .intersect(item.clip())
}
