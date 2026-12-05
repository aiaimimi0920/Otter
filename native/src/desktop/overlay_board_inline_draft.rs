//! Inline draft lifecycle (`InlineDraftSpec`), live DirectWrite frame sync, commit/cancel
//! persistence, and D2D preview rendering for `OverlayBoard` text & 3-stage callout bubbles.
use super::{TextGesture, BOX_PAD, MIN_TEXT_BOX_W};
use crate::{
    desktop::{
        annotation_text,
        overlay_board::{BoardOutcome, OverlayBoard},
    },
    editor::Stroke,
    stroke_style::{Color, StrokeStyle},
    text_annotation::{TextAlignH, TextAlignV, TextAnnotation, TextBox, TextFont},
    viewport::{Point, Viewport},
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct InlineDraftSpec {
    pub index: Option<usize>,
    pub origin: Point,
    pub geometry: Option<TextBox>,
    pub initial_text: String,
    pub font: TextFont,
    pub align_h: TextAlignH,
    pub align_v: TextAlignV,
    pub style: StrokeStyle,
    pub tip: Option<Point>,
    pub curve: Vec<Point>,
    pub leader_color: Option<(Color, f32)>,
}

impl InlineDraftSpec {
    pub fn is_callout(&self) -> bool {
        self.tip.is_some() || self.leader_color.is_some()
    }
}

impl OverlayBoard {
    pub fn begin_inline_draft_state(&mut self, spec: &InlineDraftSpec) {
        self.prompt_active = true;
        self.inline_hidden = spec.index;
        let _ = self.sync_inline_frame(spec, &spec.initial_text);
    }

    pub fn sync_inline_frame(&mut self, spec: &InlineDraftSpec, content: &str) -> Point {
        let probe = if content.is_empty() { "M" } else { content };
        let measured = TextAnnotation::restored(
            probe,
            spec.font.family(),
            spec.font.font_size(),
            spec.font.bold(),
        )
        .map(|t| {
            t.with_geometry(spec.geometry)
                .with_alignment(spec.align_h, spec.align_v)
        })
        .and_then(|mut ann| {
            let size = unsafe { annotation_text::measure(&ann) }.ok()?;
            if spec.is_callout() {
                if let Some(tip) = spec.tip {
                    ann = ann.with_callout(tip)?.with_curve(&spec.curve)?;
                }
                if spec.leader_color.is_some() {
                    ann = ann.with_leader_color(spec.leader_color)?;
                }
                self.inline_callout_frame =
                    Stroke::preview_text(spec.origin, size, ann, spec.style).ok();
            } else {
                self.inline_callout_frame = None;
            }
            Some(size)
        });
        measured.unwrap_or(Point {
            x: spec
                .geometry
                .map_or(spec.font.font_size() * 6.0 + 16.0, |g| g.width()),
            y: (spec.font.font_size() * 1.45 + 12.0).max(28.0),
        })
    }

    pub fn finish_inline_draft(
        &mut self,
        spec: &InlineDraftSpec,
        raw_content: &str,
        commit: bool,
    ) -> BoardOutcome {
        self.prompt_active = false;
        self.inline_hidden = None;
        self.inline_callout_frame = None;
        if !commit {
            return BoardOutcome::Repaint;
        }
        let normalized = raw_content.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.trim().is_empty() {
            if let Some(idx) = spec.index {
                self.canvas.selected = None;
                let _ = self.canvas.editor.remove(idx);
            }
            return BoardOutcome::Repaint;
        }
        let ctor = if spec.index.is_some() {
            TextAnnotation::restored
        } else {
            TextAnnotation::new
        };
        let Some(mut ann) = ctor(
            &normalized,
            spec.font.family(),
            spec.font.font_size(),
            spec.font.bold(),
        ) else {
            return BoardOutcome::Repaint;
        };
        ann = ann
            .with_geometry(spec.geometry)
            .with_alignment(spec.align_h, spec.align_v);
        if let Some(tip) = spec.tip {
            let Some(called) = ann
                .with_callout(tip)
                .and_then(|t| t.with_curve(&spec.curve))
                .and_then(|t| t.with_leader_color(spec.leader_color))
            else {
                return BoardOutcome::Repaint;
            };
            ann = called;
        } else if spec.leader_color.is_some() {
            let Some(colored) = ann.with_leader_color(spec.leader_color) else {
                return BoardOutcome::Repaint;
            };
            ann = colored;
        }
        let Ok(size) = (unsafe { annotation_text::measure(&ann) }) else {
            return BoardOutcome::Repaint;
        };
        if let Some(idx) = spec.index {
            if self
                .canvas
                .editor
                .replace_text(idx, size, ann)
                .unwrap_or(false)
            {
                self.canvas.selected = Some((idx, self.canvas.editor.revision()));
            }
        } else if let Ok(Some(idx)) =
            self.canvas
                .editor
                .insert_text_with_style(spec.origin, size, ann, spec.style)
        {
            self.canvas.selected = Some((idx, self.canvas.editor.revision()));
        }
        BoardOutcome::Repaint
    }

    pub unsafe fn draw_text_and_callout_previews(
        &mut self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        viewport: Viewport,
    ) {
        if let Some(frame) = &self.inline_callout_frame {
            let _ = crate::desktop::text_input::callout::draw_inline_frame(
                target, brush, frame, viewport,
            );
        }
        match &self.text_gesture {
            TextGesture::None => {}
            TextGesture::TextBoxSizing {
                anchor_doc,
                cur_doc,
                extended: true,
                font_size,
                ..
            } => {
                let left = anchor_doc.x.min(cur_doc.x);
                let top = anchor_doc.y.min(cur_doc.y);
                let w = (cur_doc.x - anchor_doc.x)
                    .abs()
                    .round()
                    .clamp(MIN_TEXT_BOX_W, 16384.0);
                let h = (cur_doc.y - anchor_doc.y)
                    .abs()
                    .max(*font_size * 1.35 + BOX_PAD * 2.0);
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: viewport.origin.x + left * viewport.scale,
                        top: viewport.origin.y + top * viewport.scale,
                        right: viewport.origin.x + (left + w) * viewport.scale,
                        bottom: viewport.origin.y + (top + h) * viewport.scale,
                    },
                    radiusX: 6.0 * viewport.scale,
                    radiusY: 6.0 * viewport.scale,
                };
                brush.SetColor(&D2D1_COLOR_F {
                    r: 0.85,
                    g: 1.0,
                    b: 0.22,
                    a: 0.14,
                });
                target.FillRoundedRectangle(&rr, brush);
                brush.SetColor(&D2D1_COLOR_F {
                    r: 0.85,
                    g: 1.0,
                    b: 0.22,
                    a: 0.92,
                });
                target.DrawRoundedRectangle(&rr, brush, 1.5, None);
            }
            TextGesture::CalloutSizing {
                preview: Some(stroke),
                ..
            }
            | TextGesture::CalloutAiming {
                preview: Some(stroke),
                ..
            } => {
                let Color(r, g, b) = stroke.color;
                brush.SetColor(&D2D1_COLOR_F {
                    r: r as f32 / 255.0,
                    g: g as f32 / 255.0,
                    b: b as f32 / 255.0,
                    a: stroke.paint_alpha.stroke(),
                });
                let _ = annotation_text::draw_cached(
                    target,
                    brush,
                    stroke,
                    viewport,
                    false,
                    &mut self.cache.annotations,
                );
            }
            _ => {}
        }
    }
}
