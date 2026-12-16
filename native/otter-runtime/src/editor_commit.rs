//! Sole draft-commit transaction; materialize smoothing once and retain brush sampling provenance for ordinary brush glow.
use super::*;

impl Editor {
    pub fn commit(&mut self) -> bool {
        self.commit_smoothed(0.0)
    }

    pub fn commit_smoothed(&mut self, smoothing: f32) -> bool {
        self.draft_motion = None;
        let brush_highlighter = std::mem::take(&mut self.draft_brush_highlighter);
        let Some(mut stroke) = self.draft.take() else {
            return false;
        };
        if stroke.effect_rect && !effect_rect::valid(&stroke.points) {
            return false;
        }
        // Single brush clicks retain one point; zero-length lines/zero-area shapes create no history.
        if stroke.tool == Tool::Polyline && stroke.points.len() < 2 {
            return false;
        }
        if !matches!(
            stroke.tool,
            Tool::Brush
                | Tool::Highlighter
                | Tool::Polyline
                | Tool::Paintbrush
                | Tool::Mosaic
                | Tool::Blur
        ) && (stroke.points.len() < 2 || stroke.points.first() == stroke.points.last())
        {
            return false;
        }
        if matches!(
            stroke.tool,
            Tool::Rectangle
                | Tool::SpotRect
                | Tool::Magnifier
                | Tool::SpotRounded
                | Tool::SpotEllipse
                | Tool::RoundedRectangle
                | Tool::Ellipse
                | Tool::Triangle
                | Tool::Polygon
        ) && (stroke.points[0].x == stroke.points[1].x
            || stroke.points[0].y == stroke.points[1].y)
        {
            return false;
        }
        if brush_highlighter || matches!(stroke.tool, Tool::Brush | Tool::Paintbrush) {
            crate::freehand::smooth(&mut stroke.points, smoothing);
        }
        self.retained_points += stroke.points.len();
        let index = self.elements.len();
        self.elements.push(stroke);
        self.register_committed_annotation(index);
        let entry = if self.elements[index].tool == Tool::Serial
            && self.elements[index].review_mark().is_none()
        {
            let old = self.serial_count;
            self.serial_count = old
                .checked_add(1)
                .expect("serial counter admitted with draft");
            Entry::serial_added(index, old)
        } else {
            Entry::added(index)
        };
        // Plain drawing is composed above OCR; sampling effects and privacy masks
        // retain the conservative source-invalidation policy.
        let overlay = matches!(
            self.elements[index].tool,
            Tool::Brush
                | Tool::Highlighter
                | Tool::Paintbrush
                | Tool::Polyline
                | Tool::Line
                | Tool::Arrow
                | Tool::Rectangle
                | Tool::RoundedRectangle
                | Tool::Ellipse
                | Tool::Triangle
                | Tool::Polygon
                | Tool::Bezier
        );
        self.retained_points -= self.history.record(entry.with_overlay(overlay));
        self.revision = self.revision.wrapping_add(1);
        self.overlay_revision = self.overlay_revision.wrapping_add(u64::from(overlay));
        true
    }
}
