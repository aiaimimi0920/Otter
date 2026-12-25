//! Canvas transient gesture lifetime, tool changes and the image-coordinate boundary.
use super::*;

impl Canvas {
    pub fn cancel_gesture(&mut self) -> bool {
        self.inpaint_hover = None;
        self.redaction_snap = None;
        self.highlighter_snap = None;
        let marquee = self.marquee.take().is_some();
        let callout = self.callout_drag.take().is_some()
            | self.text_box_drag.take().is_some()
            | std::mem::take(&mut self.text_sample_armed);
        let cropped = self.crop_drag.take().is_some();
        let pending_scale = self.scale_pending.take().is_some();
        let scaled = self.scale_drag.take().is_some() | pending_scale;
        if pending_scale {
            self.clear_scale_display();
        }
        let rotated = self.rotation_drag.take().is_some();
        let faded = self.opacity_drag.take().is_some();
        self.layer_preview = None;
        let layer_drag =
            self.layer_canvas_drag.take().is_some() | self.layer_edit_pending.take().is_some();
        let erased = self.erase_gesture.take().is_some()
            | self.erase_pending.take().is_some()
            | self.inpaint_draft.take().is_some();
        self.selection_effect_preview = None;
        self.group_translation = None;
        if self.scale_display_revision.is_none() {
            self.group_preview = Vec::new();
        }
        self.drag = None;
        self.draft_pointer = None;
        let handle = self.path_drag.take().is_some();
        let moved = self.selection_drag.take().is_some() || handle;
        self.editor.cancel()
            || moved
            || erased
            || rotated
            || faded
            || layer_drag
            || scaled
            || cropped
            || marquee
            || callout
    }

    /// Shift may constrain freehand drafts to straight lines; keystrokes without Shift append no sample points.
    pub fn refresh_constraints(&mut self, shift: bool, control: bool) -> bool {
        let Some(draft) = self.editor.draft() else {
            return false;
        };
        if !shift
            && matches!(
                draft.tool,
                Tool::Brush | Tool::Highlighter | Tool::Paintbrush
            )
        {
            return false;
        }
        let Some(point) = self.draft_pointer else {
            return false;
        };
        self.pointer_move_at(point, shift, control, self.last_pointer_time)
    }

    pub fn select_tool(&mut self, tool: Tool) -> bool {
        let tool = if tool == Tool::SpotRect {
            self.tool_profiles.spotlight_shape
        } else {
            tool
        };
        if tool == Tool::Magnifier && (self.live_pin || self.image.is_none()) {
            return false;
        }
        let changed = self.cancel_gesture()
            || self.tool != tool
            || self.crop_mode
            || (tool == Tool::Select && !self.selection_enabled)
            || (tool == Tool::Mosaic && self.tool_profiles.solid_redact)
            || (tool == Tool::Text && self.tool_profiles.callout);
        self.crop_mode = false;
        let style = self
            .tool_profiles
            .switch(self.tool, tool, self.editor.style());
        self.editor.set_style(style);
        self.tool = tool;
        if tool == Tool::Select {
            self.selection_enabled = true;
        } else {
            self.layer_tree_edit = false;
        }
        self.selected = None;
        self.multi_selection = None;
        changed
    }

    pub fn select_solid_redact(&mut self) -> bool {
        let changed = self.cancel_gesture()
            || self.tool != Tool::Mosaic
            || !self.tool_profiles.solid_redact
            || self.crop_mode;
        self.crop_mode = false;
        let style = self
            .tool_profiles
            .switch_solid_redact(self.tool, self.editor.style());
        self.editor.set_style(style);
        self.tool = Tool::Mosaic;
        self.selected = None;
        self.multi_selection = None;
        changed
    }

    pub fn select_callout(&mut self) -> bool {
        let changed = self.cancel_gesture()
            || self.tool != Tool::Text
            || !self.tool_profiles.callout
            || self.crop_mode;
        self.crop_mode = false;
        let style = self
            .tool_profiles
            .switch_callout(self.tool, self.editor.style());
        self.editor.set_style(style);
        self.tool = Tool::Text;
        self.selected = None;
        self.multi_selection = None;
        changed
    }

    pub(in crate::desktop) fn image_point(&self, point: Point, clamp: bool) -> Option<Point> {
        let image = self.image.as_ref()?;
        let point = self.viewport.image_point(point);
        if !point.x.is_finite() || !point.y.is_finite() {
            return None;
        }
        let (left, top, right, bottom) = self.editor.annotation_frame().map_or(
            (0.0, 0.0, image.width as f32, image.height as f32),
            |r| {
                (
                    r.x as f32,
                    r.y as f32,
                    (r.x + r.width) as f32,
                    (r.y + r.height) as f32,
                )
            },
        );
        if !clamp && (point.x < left || point.y < top || point.x > right || point.y > bottom) {
            return None;
        }
        Some(Point {
            x: point.x.clamp(left, right),
            y: point.y.clamp(top, bottom),
        })
    }
}
