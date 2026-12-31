//! Pointer gesture execution for `OverlayBoard` backed by Pin's `Canvas` (`Editor` + `ToolProfiles` + `path_handles` + `selection_hit`).
use super::{BoardOutcome, OverlayBoard, OverlaySpecial};
use crate::annotation_input::{self, Sample, Surface};
#[cfg(test)]
use crate::stroke_style::Color;
use crate::{
    desktop::selection_hit,
    editor::{Stroke, Tool},
    viewport::{Point, Viewport},
};
use windows::Win32::{
    Foundation::{HWND, POINT},
    UI::{
        Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT},
        WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN},
    },
};

impl OverlayBoard {
    fn client_to_doc(viewport: Viewport, pt: POINT) -> Point {
        let s = viewport.scale.max(0.01);
        Point {
            x: (pt.x as f32 - viewport.origin.x) / s,
            y: (pt.y as f32 - viewport.origin.y) / s,
        }
    }

    /// Hit-test committed vector strokes using Pin's `selection_hit::pick` (with segment/bbox fallback).
    pub fn hit_stroke(&self, p: Point, tolerance: f32) -> Option<usize> {
        if let Ok(Some(idx)) =
            unsafe { selection_hit::pick(&self.canvas.factory, &self.canvas.editor, p, tolerance) }
        {
            return Some(idx);
        }
        self.canvas
            .editor
            .elements()
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| stroke_hits(s, p, tolerance).then_some(i))
    }

    pub fn erase_at(&mut self, doc: Point) -> bool {
        let radius = (self.canvas.editor.style().width() * 0.5).max(8.0);
        let mut erased = false;
        while let Some(idx) = self.hit_stroke(doc, radius) {
            if !self.canvas.editor.remove(idx) {
                break;
            }
            if self.canvas.selected.is_some_and(|(s, _)| s == idx) {
                self.canvas.selected = None;
            }
            erased = true;
        }
        erased
    }

    pub unsafe fn handle_canvas_pointer(
        &mut self,
        _owner: HWND,
        viewport: Viewport,
        msg: u32,
        pt: POINT,
        left_down: bool,
        _screen_pt: POINT,
        now_ms: u64,
    ) -> BoardOutcome {
        if self.pass_through() || self.prompt_active {
            self.cursor_doc = None;
            return BoardOutcome::Idle;
        }
        self.canvas.viewport = viewport;
        let doc = Self::client_to_doc(viewport, pt);
        self.cursor_doc = Some(doc);
        if msg == WM_RBUTTONDOWN {
            return self.pointer_text_or_callout(msg, pt, doc, left_down, viewport.scale);
        }
        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;

        if self.special == OverlaySpecial::Laser {
            return match msg {
                WM_LBUTTONDOWN => {
                    self.trail.begin(pt.x as i16, pt.y as i16, now_ms);
                    BoardOutcome::Repaint
                }
                WM_MOUSEMOVE if left_down => {
                    self.trail.motion(pt.x as i16, pt.y as i16, now_ms);
                    BoardOutcome::Repaint
                }
                _ => {
                    let had_trail = self.trail.points().next().is_some();
                    self.trail.lift();
                    if had_trail {
                        BoardOutcome::Repaint
                    } else {
                        BoardOutcome::Idle
                    }
                }
            };
        }

        let screen_f = Point {
            x: pt.x as f32,
            y: pt.y as f32,
        };
        if self.canvas.path_drag.is_some() {
            return match msg {
                WM_MOUSEMOVE if left_down => {
                    if self.canvas.move_path_handle_preview(screen_f) {
                        BoardOutcome::Repaint
                    } else {
                        BoardOutcome::Idle
                    }
                }
                WM_LBUTTONUP => {
                    self.canvas.move_path_handle_preview(screen_f);
                    self.canvas.commit_path_handle();
                    BoardOutcome::Repaint
                }
                _ => BoardOutcome::Idle,
            };
        }
        if msg == WM_LBUTTONDOWN
            && (self.canvas.tool == Tool::Select || self.canvas.tool == Tool::Bezier)
            && self.canvas.selected_index().is_some()
            && self.canvas.begin_path_handle(screen_f)
        {
            return BoardOutcome::Repaint;
        }

        match self.canvas.tool {
            Tool::Eraser => match msg {
                WM_LBUTTONDOWN => {
                    self.erasing = true;
                    let _ = self.erase_at(doc);
                    BoardOutcome::Repaint
                }
                WM_MOUSEMOVE if self.erasing && left_down => {
                    let _ = self.erase_at(doc);
                    BoardOutcome::Repaint
                }
                WM_LBUTTONUP if self.erasing => {
                    self.erasing = false;
                    BoardOutcome::Repaint
                }
                _ => BoardOutcome::Idle,
            },
            Tool::Select => self.pointer_select(msg, doc, left_down, viewport.scale),
            Tool::Text => self.pointer_text_or_callout(msg, pt, doc, left_down, viewport.scale),
            Tool::Serial => self.pointer_serial(msg, doc, left_down, shift),
            _ => self.pointer_stroke(msg, doc, left_down, shift, ctrl, now_ms),
        }
    }

    fn pointer_select(
        &mut self,
        msg: u32,
        doc: Point,
        left_down: bool,
        scale: f32,
    ) -> BoardOutcome {
        match msg {
            WM_LBUTTONDOWN => {
                let hit = self.hit_stroke(doc, 6.0 / scale.max(0.1));
                self.canvas.selected = hit.map(|i| (i, self.canvas.editor.revision()));
                self.drag_select = hit.map(|idx| (idx, doc, Point::default()));
                BoardOutcome::Repaint
            }
            WM_MOUSEMOVE if left_down => {
                if let Some((_, start, ref mut delta)) = self.drag_select {
                    *delta = Point {
                        x: doc.x - start.x,
                        y: doc.y - start.y,
                    };
                    return BoardOutcome::Repaint;
                }
                BoardOutcome::Idle
            }
            WM_LBUTTONUP => {
                if let Some((idx, _, delta)) = self.drag_select.take() {
                    if delta.x.abs() > 0.5 || delta.y.abs() > 0.5 {
                        if self.canvas.editor.translate(idx, delta).unwrap_or(false) {
                            self.canvas.selected = Some((idx, self.canvas.editor.revision()));
                        }
                    }
                    return BoardOutcome::Repaint;
                }
                BoardOutcome::Idle
            }
            _ => BoardOutcome::Idle,
        }
    }

    #[cfg(test)]
    pub fn finish_prompt_text(
        &mut self,
        start: Point,
        doc: Point,
        is_callout: bool,
        typed: Option<String>,
    ) -> BoardOutcome {
        self.prompt_active = false;
        if let Some(content) = typed {
            let (box_pos, tip, min_w) = if is_callout {
                let tip = ((doc.x - start.x).hypot(doc.y - start.y) >= 8.0).then_some(start);
                (doc, tip, None)
            } else {
                let dx = (doc.x - start.x).abs();
                let origin = Point {
                    x: start.x.min(doc.x),
                    y: start.y.min(doc.y),
                };
                (origin, None, (dx >= 24.0).then_some(dx))
            };
            let leader = is_callout.then_some((
                self.canvas.tool_profiles.callout_style.leader_color,
                self.canvas.tool_profiles.callout_style.leader_alpha,
            ));
            if let Some((ann, size)) = crate::desktop::overlay_board_text::build_text_annotation(
                &content,
                &self.canvas.tool_profiles.text_font,
                self.canvas.tool_profiles.text_align_h,
                self.canvas.tool_profiles.text_align_v,
                leader,
                tip,
                min_w,
            ) {
                let mut st = self.canvas.editor.style();
                if is_callout && st.fill().is_none() {
                    st = st.with_fill(Some(Color(18, 22, 29)));
                }
                if let Ok(Some(idx)) = self
                    .canvas
                    .editor
                    .insert_text_with_style(box_pos, size, ann, st)
                {
                    self.canvas.selected = Some((idx, self.canvas.editor.revision()));
                }
            }
        }
        BoardOutcome::Repaint
    }

    fn pointer_serial(
        &mut self,
        msg: u32,
        doc: Point,
        left_down: bool,
        shift: bool,
    ) -> BoardOutcome {
        match msg {
            WM_LBUTTONDOWN => {
                self.canvas.editor.cancel();
                if let Err(error) = annotation_input::begin(
                    &mut self.canvas.editor,
                    &self.canvas.tool_profiles,
                    Surface::Board,
                    Tool::Serial,
                    doc,
                    0.,
                ) {
                    eprintln!("native-serial: {error:?}");
                }
                BoardOutcome::Repaint
            }
            WM_MOUSEMOVE if left_down && self.canvas.editor.draft().is_some() => {
                if self
                    .canvas
                    .editor
                    .extend_constrained(doc, shift)
                    .unwrap_or(false)
                {
                    BoardOutcome::Repaint
                } else {
                    BoardOutcome::Idle
                }
            }
            WM_LBUTTONUP if self.canvas.editor.draft().is_some() => {
                let _ = self.canvas.editor.extend_constrained(doc, shift);
                let _ = self.canvas.editor.commit();
                BoardOutcome::Repaint
            }
            _ => BoardOutcome::Idle,
        }
    }

    fn pointer_stroke(
        &mut self,
        msg: u32,
        doc: Point,
        left_down: bool,
        shift: bool,
        ctrl: bool,
        now_ms: u64,
    ) -> BoardOutcome {
        let tool = self.canvas.tool;
        let t = now_ms as f64;
        match msg {
            WM_LBUTTONDOWN => {
                self.canvas.editor.cancel();
                self.canvas.selected = None;
                match annotation_input::begin(
                    &mut self.canvas.editor,
                    &self.canvas.tool_profiles,
                    Surface::Board,
                    tool,
                    doc,
                    t,
                ) {
                    Ok(true) => BoardOutcome::Repaint,
                    Ok(false) => BoardOutcome::Idle,
                    Err(error) => {
                        eprintln!("native-edit: {error:?}");
                        BoardOutcome::Idle
                    }
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONUP
                if (left_down || msg == WM_LBUTTONUP) && self.canvas.editor.draft().is_some() =>
            {
                let changed = match Sample::board(doc).extend(
                    &mut self.canvas.editor,
                    &self.canvas.tool_profiles,
                    shift,
                    ctrl,
                    t,
                ) {
                    Ok(changed) => changed,
                    Err(error) => {
                        eprintln!("native-edit: {error:?}; sample discarded");
                        false
                    }
                };
                if msg == WM_MOUSEMOVE {
                    return if changed {
                        BoardOutcome::Repaint
                    } else {
                        BoardOutcome::Idle
                    };
                }
                let smooth = self.canvas.tool_profiles.smoothing(self.canvas.tool) as f32;
                if self.canvas.editor.commit_smoothed(smooth) && tool == Tool::Bezier {
                    let idx = self.canvas.editor.elements().len() - 1;
                    self.canvas.selected = Some((idx, self.canvas.editor.revision()));
                }
                BoardOutcome::Repaint
            }
            _ => BoardOutcome::Idle,
        }
    }
}

fn stroke_hits(s: &Stroke, p: Point, extra: f32) -> bool {
    let pad = (s.width * 0.5 + extra).max(10.0);
    if s.points.is_empty() {
        return false;
    }
    if matches!(
        s.tool,
        Tool::Brush | Tool::Paintbrush | Tool::Highlighter | Tool::Polyline | Tool::Bezier
    ) && s.points.len() >= 2
    {
        return s.points.windows(2).any(|w| seg_dist(p, w[0], w[1]) <= pad);
    }
    if matches!(s.tool, Tool::Line | Tool::Arrow) && s.points.len() >= 2 {
        return seg_dist(p, s.points[0], *s.points.last().unwrap()) <= pad;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for q in &s.points {
        min_x = min_x.min(q.x);
        min_y = min_y.min(q.y);
        max_x = max_x.max(q.x);
        max_y = max_y.max(q.y);
    }
    p.x >= min_x - pad && p.x <= max_x + pad && p.y >= min_y - pad && p.y <= max_y + pad
}

fn seg_dist(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.001 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    (p.x - (a.x + t * dx)).hypot(p.y - (a.y + t * dy))
}
