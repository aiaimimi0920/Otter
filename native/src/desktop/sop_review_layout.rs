//! One DIP layout for native EDIT placement, painting, list scrolling and pointer coordinates.
use super::{Action, Hit, SopRect};
use otter_core::viewport::{Point, Viewport};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F as Rect;

pub(super) const MIN_W: f32 = 676.;
pub(super) const MIN_H: f32 = 428.;
pub(super) const HEAD: f32 = 56.;
pub(super) const ROW: f32 = 66.;
pub(super) type Pos = (f32, f32);

pub(super) fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}
pub(super) fn contains(r: Rect, (x, y): Pos) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
pub(super) fn inset(r: Rect, d: f32) -> Rect {
    rect(r.left + d, r.top + d, r.right - d, r.bottom - d)
}
pub(super) fn fit(r: Rect, w: u32, h: u32) -> Rect {
    let scale = ((r.right - r.left) / w.max(1) as f32).min((r.bottom - r.top) / h.max(1) as f32);
    let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
    let (dx, dy) = (w as f32 * scale * 0.5, h as f32 * scale * 0.5);
    rect(cx - dx, cy - dy, cx + dx, cy + dy)
}
pub(super) use super::export::viewport as crop;

/// Inspection zoom is relative to fit, not to original pixels. Keep it entirely out of
/// the document so pinning or exporting never silently crops a zoomed-in preview.
#[derive(Default, Clone, Copy)]
pub(super) struct Inspection(Option<Viewport>);
impl Inspection {
    pub fn scale(self) -> f32 {
        self.0.map_or(1., |v| v.scale)
    }
    pub fn image(self, stage: Rect, w: u32, h: u32) -> Rect {
        let base = fit(stage, w, h);
        let Some(v) = self.0 else { return base };
        rect(
            v.origin.x,
            v.origin.y,
            v.origin.x + (base.right - base.left) * v.scale,
            v.origin.y + (base.bottom - base.top) * v.scale,
        )
    }
    pub fn adjust(&mut self, stage: Rect, old: Rect, at: Pos, steps: f32, delta: Pos) {
        let mut view = self.0.unwrap_or(Viewport {
            origin: Point {
                x: old.left,
                y: old.top,
            },
            scale: 1.,
        });
        let initial = view.scale;
        if steps != 0. {
            view.zoom_at(Point { x: at.0, y: at.1 }, steps * 2.);
        }
        if view.scale <= 1.0001 {
            self.0 = None;
            return;
        }
        if view.scale > 16. {
            let point = view.image_point(Point { x: at.0, y: at.1 });
            view.scale = 16.;
            view.origin = Point {
                x: at.0 - point.x * view.scale,
                y: at.1 - point.y * view.scale,
            };
        }
        view.pan(Point {
            x: delta.0,
            y: delta.1,
        });
        // Keep a letterboxed axis centered and never expose a gap along a pannable axis.
        let bound = |start: f32, end: f32, span: f32, pos: f32| {
            let last = end - span * view.scale / initial;
            if last < start {
                pos.clamp(last, start)
            } else {
                (last + start) * 0.5
            }
        };
        view.origin.x = bound(stage.left, stage.right, old.right - old.left, view.origin.x);
        view.origin.y = bound(stage.top, stage.bottom, old.bottom - old.top, view.origin.y);
        self.0 = Some(view);
    }
}

/// Map outward, never inward: a pixel touched by the mask must be obscured.
pub(super) fn source_area(src: SopRect, dst: Rect, a: Pos, b: Pos) -> Option<SopRect> {
    if !contains(dst, a) || src.width == 0 || src.height == 0 {
        return None;
    }
    let x = |p: f32| ((p - dst.left) / (dst.right - dst.left)).clamp(0., 1.) * src.width as f32;
    let y = |p: f32| ((p - dst.top) / (dst.bottom - dst.top)).clamp(0., 1.) * src.height as f32;
    let (left, top) = (
        x(a.0.min(b.0)).floor() as u32,
        y(a.1.min(b.1)).floor() as u32,
    );
    let (right, bottom) = (x(a.0.max(b.0)).ceil() as u32, y(a.1.max(b.1)).ceil() as u32);
    (left < src.width && top < src.height).then(|| SopRect {
        x: src.x + left,
        y: src.y + top,
        width: right.saturating_sub(left).max(1),
        height: bottom.saturating_sub(top).max(1),
    })
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub w: f32,
    pub h: f32,
    pub dpi: f32,
    pub rail: f32,
    pub foot: f32,
    pub list: Rect,
    pub stage: Rect,
    pub fields: [Rect; 4],
    pub tools: [(Action, Rect); 6],
    pub exports: [(Action, Rect); 7],
    pub history: [(Action, Rect); 2],
    pub status: Rect,
}

impl Layout {
    pub fn new(width: i32, height: i32, dpi: u32) -> Self {
        // A small work area may not fit the requested non-client frame, even at minimum size.
        let scale = (dpi.max(1) as f32 / 96.)
            .min(width as f32 / MIN_W)
            .min(height as f32 / MIN_H)
            .max(0.1);
        let (w, h) = (
            (width as f32 / scale).max(MIN_W),
            (height as f32 / scale).max(MIN_H),
        );
        let rail = (w * 0.26).round().clamp(196., 312.);
        let left = rail + 16.;
        let right = w - 16.;
        let compact = h < 550.;
        let stacked = w < 884.;
        let foot = h - if stacked { 82. } else { 58. };
        let note = foot - if compact { 62. } else { 82. };
        let title = note - 42.;
        let fields = [
            rect(left + 92., 11., right - 84., 45.),
            rect(left + 92., title, right - 116., title + 34.),
            rect(left + 92., note, right, foot - 12.),
            rect(right - 54., title, right, title + 34.),
        ];
        let history = [
            (Action::Undo, rect(right - 74., 11., right - 40., 45.)),
            (Action::Redo, rect(right - 34., 11., right, 45.)),
        ];
        let mut x = left;
        let tool_w = ((right - left - 30.) / 6.).floor().min(122.);
        let tools = Action::TOP_BAR.map(|a| {
            if a == Action::DeleteStep {
                x = right - tool_w;
            }
            let r = rect(x, HEAD + 10., x + tool_w, HEAD + 42.);
            x += tool_w + 6.;
            (a, r)
        });
        let extra = 36.; // 32 DIP preview button plus a short gap within each pair
        let exp_w = if stacked {
            ((right - 48. - 2. * extra) / 5.).min(124.).floor()
        } else {
            ((w - 420. - 2. * extra) / 5.).clamp(106., 132.)
        };
        let start = right - 5. * exp_w - 32. - 2. * extra;
        x = start;
        let exports = Action::EXPORTS.map(|a| {
            let width = if matches!(a, Action::PreviewInline | Action::PreviewGuide) {
                32.
            } else {
                exp_w
            };
            let r = rect(x, h - 46., x + width, h - 12.);
            x = r.right
                + if matches!(a, Action::ExportInlinePng | Action::ExportLongPng) {
                    4.
                } else {
                    8.
                };
            (a, r)
        });
        let status = if stacked {
            rect(16., foot + 1., right, foot + 32.)
        } else {
            rect(16., foot + 4., start - 12., h - 4.)
        };
        Self {
            w,
            h,
            dpi: 96. * scale,
            rail,
            foot,
            fields,
            history,
            tools,
            exports,
            status,
            list: rect(0., HEAD + 8., rail, foot - 8.),
            stage: rect(left, HEAD + 52., right, title - 34.),
        }
    }
    pub fn buttons(&self) -> impl Iterator<Item = (Action, Rect)> + '_ {
        self.history
            .into_iter()
            .chain(self.tools)
            .chain(self.exports)
    }
    fn page(&self) -> f32 {
        self.list.bottom - self.list.top
    }
    pub fn max_scroll(&self, len: usize) -> f32 {
        (len as f32 * ROW - self.page()).max(0.)
    }
    pub fn reveal(&self, i: usize, len: usize, scroll: f32) -> f32 {
        let top = i as f32 * ROW;
        scroll
            .min(top)
            .max(top + ROW - self.page())
            .clamp(0., self.max_scroll(len))
    }
    pub fn visible(&self, len: usize, scroll: f32) -> std::ops::Range<usize> {
        ((scroll / ROW).floor() as usize).min(len)
            ..(((scroll + self.page()) / ROW).ceil() as usize).min(len)
    }
    pub fn thumb(&self, len: usize, scroll: f32) -> Option<Rect> {
        let max = self.max_scroll(len);
        if max <= 0. {
            return None;
        }
        let h = (self.page() * self.page() / (max + self.page())).max(24.);
        let top = self.list.top + (self.page() - h) * scroll / max;
        Some(rect(self.rail - 9., top, self.rail - 1., top + h))
    }
    pub fn drag_scroll(&self, len: usize, offset: f32, y: f32) -> f32 {
        let Some(r) = self.thumb(len, 0.) else {
            return 0.;
        };
        self.max_scroll(len) * ((y - offset - r.top) / (self.list.bottom - r.bottom)).clamp(0., 1.)
    }
    pub fn row(&self, i: usize, scroll: f32) -> Rect {
        let top = self.list.top + i as f32 * ROW - scroll;
        rect(8., top, self.rail - 11., top + ROW - 5.)
    }
    pub fn arrows(&self, i: usize, scroll: f32) -> [(Action, Rect); 2] {
        let r = self.row(i, scroll);
        [
            (
                Action::MoveUp,
                rect(r.right - 28., r.top + 3., r.right - 3., r.top + 29.),
            ),
            (
                Action::MoveDown,
                rect(r.right - 28., r.bottom - 29., r.right - 3., r.bottom - 3.),
            ),
        ]
    }
    pub fn hit(&self, p: Pos, len: usize, scroll: f32) -> Option<Hit> {
        for (a, r) in self.buttons() {
            if contains(r, p) {
                return Some(Hit::Button(a));
            }
        }
        if contains(self.stage, p) {
            return Some(Hit::Stage);
        }
        if !contains(self.list, p) {
            return None;
        }
        if self.thumb(len, scroll).is_some_and(|r| contains(r, p)) {
            return Some(Hit::Thumb);
        }
        let i = ((p.1 - self.list.top + scroll) / ROW).floor() as usize;
        if i >= len || !contains(self.row(i, scroll), p) {
            return None;
        }
        for (a, r) in self.arrows(i, scroll) {
            if contains(r, p) {
                return Some(Hit::Arrow(i, a));
            }
        }
        Some(Hit::Row(i))
    }
}
