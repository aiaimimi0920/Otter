//! Pin (`钉图`)-aligned Text & 3-Stage Callout Bubble gesture state machine for `OverlayBoard`:
//! - **Text (`!callout`)**: click existing text to edit in-place; click empty area for compact unwrapped inline text;
//!   drag `>= 8px` for live `#D9FF38` rounded box preview -> wrapped inline text box (`text_box_gesture.rs` parity).
//! - **Callout (`callout`)**: 3-stage workflow (`annotation_callout_paint.rs` parity):
//!   (1) click `180px` or drag bubble box -> (2) aim 4-side straight tail or draw freehand curve -> (3) inline typing inside bubble!
use crate::{
    desktop::{
        annotation_text,
        overlay_board::{BoardOutcome, OverlayBoard},
    },
    editor::{Stroke, Tool},
    stroke_style::{Color, StrokeStyle},
    text_annotation::{TextAlignH, TextAlignV, TextAnnotation, TextBox, TextFont},
    ui_text::text as tr,
    viewport::Point,
};
use windows::Win32::{
    Foundation::POINT,
    UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN},
};

#[path = "overlay_board_inline_draft.rs"]
mod draft;
pub(in crate::desktop) use draft::InlineDraftSpec;

const TEXT_DRAG_THRESHOLD_PX: f32 = 8.0;
const CALLOUT_DRAG_THRESHOLD_PX: f32 = 6.0;
pub(super) const MIN_TEXT_BOX_W: f32 = 48.0;
const MIN_CALLOUT_W: f32 = 64.0;
const DEFAULT_CALLOUT_W: f32 = 180.0;
pub(super) const BOX_PAD: f32 = 8.0;
const BOX_HIT_PAD_PX: f32 = 6.0;

pub(in crate::desktop) enum TextGesture {
    None,
    TextBoxSizing {
        anchor_client: POINT,
        anchor_doc: Point,
        cur_doc: Point,
        extended: bool,
        font_size: f32,
    },
    CalloutSizing {
        anchor_client: POINT,
        anchor_doc: Point,
        cur_doc: Point,
        extended: bool,
        box_origin: Point,
        box_w: f32,
        box_h: f32,
        min_h: f32,
        style: StrokeStyle,
        preview: Option<Stroke>,
    },
    CalloutAiming {
        box_origin: Point,
        box_w: f32,
        box_h: f32,
        tip: Point,
        curved: bool,
        drawing: bool,
        stroke_origin: Option<Point>,
        path: Vec<Point>,
        leader_color: (Color, f32),
        align_h: TextAlignH,
        align_v: TextAlignV,
        font: TextFont,
        style: StrokeStyle,
        preview: Option<Stroke>,
    },
}

fn callout_box_style(mut st: StrokeStyle) -> StrokeStyle {
    if st.fill().is_none() {
        st = st.with_fill(Some(Color(18, 22, 29)));
    }
    if st.corner_radius() == 0.0 {
        if let Some(rounded) = st.with_corner_radius(6.0) {
            st = rounded;
        }
    }
    st
}

fn build_callout_preview(
    origin: Point,
    w: f32,
    h: f32,
    font: &TextFont,
    align_h: TextAlignH,
    align_v: TextAlignV,
    style: StrokeStyle,
    leader_color: (Color, f32),
    tip: Option<Point>,
    curve: &[Point],
) -> Option<Stroke> {
    let geom = TextBox::new(w, BOX_PAD)?.with_min_height(h)?;
    let mut text = TextAnnotation::new(
        tr("edit-callout-placeholder"),
        font.family(),
        font.font_size(),
        font.bold(),
    )?
    .with_geometry(Some(geom))
    .with_alignment(align_h, align_v)
    .with_leader_color(Some(leader_color))?;
    if let Some(t) = tip {
        text = text.with_callout(t)?.with_curve(curve)?;
    }
    let size = unsafe { annotation_text::measure(&text) }.ok()?;
    Stroke::preview_text(origin, size, text, style).ok()
}

fn contains_box(origin: Point, w: f32, h: f32, p: Point, pad: f32) -> bool {
    p.x >= origin.x - pad
        && p.x <= origin.x + w + pad
        && p.y >= origin.y - pad
        && p.y <= origin.y + h + pad
}

impl OverlayBoard {
    pub fn is_aiming_callout(&self) -> bool {
        matches!(self.text_gesture, TextGesture::CalloutAiming { .. })
    }

    pub fn cancel_text_gesture(&mut self) -> bool {
        let had = !matches!(self.text_gesture, TextGesture::None);
        self.text_gesture = TextGesture::None;
        had
    }

    fn hit_existing_text_spec(&mut self, doc: Point, scale: f32) -> Option<InlineDraftSpec> {
        let idx = self.hit_stroke(doc, 5.0 / scale.max(0.1))?;
        let stroke = &self.canvas.editor.elements()[idx];
        if stroke.tool != Tool::Text {
            return None;
        }
        let text = stroke.text.clone()?;
        let origin = stroke.points.first().copied()?;
        self.canvas.selected = Some((idx, self.canvas.editor.revision()));
        Some(InlineDraftSpec {
            index: Some(idx),
            origin,
            geometry: text.geometry(),
            initial_text: text.content().to_owned(),
            font: text.font().clone(),
            align_h: text.align_h(),
            align_v: text.align_v(),
            style: stroke.style(),
            tip: text.callout(),
            curve: text.curve().to_vec(),
            leader_color: text.leader_color(),
        })
    }

    pub(super) fn pointer_text_or_callout(
        &mut self,
        msg: u32,
        pt: POINT,
        doc: Point,
        left_down: bool,
        scale: f32,
    ) -> BoardOutcome {
        if msg == WM_RBUTTONDOWN {
            return if self.cancel_text_gesture() {
                BoardOutcome::Repaint
            } else {
                BoardOutcome::Idle
            };
        }
        if !self.canvas.tool_profiles.callout {
            return self.pointer_plain_text(msg, pt, doc, left_down, scale);
        }
        self.pointer_callout_3stage(msg, pt, doc, scale)
    }

    fn pointer_plain_text(
        &mut self,
        msg: u32,
        pt: POINT,
        doc: Point,
        left_down: bool,
        scale: f32,
    ) -> BoardOutcome {
        if msg == WM_LBUTTONDOWN {
            if let Some(spec) = self.hit_existing_text_spec(doc, scale) {
                self.begin_inline_draft_state(&spec);
                return BoardOutcome::BeginInlineText(Box::new(spec));
            }
            self.text_gesture = TextGesture::TextBoxSizing {
                anchor_client: pt,
                anchor_doc: doc,
                cur_doc: doc,
                extended: false,
                font_size: self.canvas.tool_profiles.text_font.font_size(),
            };
            return BoardOutcome::Repaint;
        }
        if msg == WM_MOUSEMOVE && left_down {
            if let TextGesture::TextBoxSizing {
                anchor_client,
                cur_doc,
                extended,
                ..
            } = &mut self.text_gesture
            {
                let dist = ((pt.x - anchor_client.x) as f32).hypot((pt.y - anchor_client.y) as f32);
                if dist >= TEXT_DRAG_THRESHOLD_PX {
                    *extended = true;
                }
                *cur_doc = doc;
                return if *extended {
                    BoardOutcome::Repaint
                } else {
                    BoardOutcome::Idle
                };
            }
        }
        if msg == WM_LBUTTONUP {
            let prev = std::mem::replace(&mut self.text_gesture, TextGesture::None);
            if let TextGesture::TextBoxSizing {
                anchor_client,
                anchor_doc,
                mut extended,
                font_size,
                ..
            } = prev
            {
                if ((pt.x - anchor_client.x) as f32).hypot((pt.y - anchor_client.y) as f32)
                    >= TEXT_DRAG_THRESHOLD_PX
                {
                    extended = true;
                }
                let cur_doc = doc;
                let mut style = self.canvas.editor.style();
                let (origin, geometry) = if extended {
                    let left = anchor_doc.x.min(cur_doc.x);
                    let top = anchor_doc.y.min(cur_doc.y);
                    let w = (cur_doc.x - anchor_doc.x)
                        .abs()
                        .round()
                        .clamp(MIN_TEXT_BOX_W, 16384.0);
                    let h = (cur_doc.y - anchor_doc.y)
                        .abs()
                        .max(font_size * 1.35 + BOX_PAD * 2.0);
                    if style.fill().is_some() && style.corner_radius() == 0.0 {
                        if let Some(rounded) = style.with_corner_radius(6.0) {
                            style = rounded;
                        }
                    }
                    (
                        Point { x: left, y: top },
                        TextBox::new(w, BOX_PAD).and_then(|b| b.with_min_height(h)),
                    )
                } else {
                    (anchor_doc, self.canvas.tool_profiles.text_box)
                };
                let spec = InlineDraftSpec {
                    index: None,
                    origin,
                    geometry,
                    initial_text: String::new(),
                    font: self.canvas.tool_profiles.text_font.clone(),
                    align_h: self.canvas.tool_profiles.text_align_h,
                    align_v: self.canvas.tool_profiles.text_align_v,
                    style,
                    tip: None,
                    curve: Vec::new(),
                    leader_color: None,
                };
                self.begin_inline_draft_state(&spec);
                return BoardOutcome::BeginInlineText(Box::new(spec));
            }
        }
        BoardOutcome::Idle
    }

    fn pointer_callout_3stage(
        &mut self,
        msg: u32,
        pt: POINT,
        doc: Point,
        scale: f32,
    ) -> BoardOutcome {
        let hit_pad = (BOX_HIT_PAD_PX / scale.max(0.01)).max(2.0);
        if matches!(self.text_gesture, TextGesture::None) {
            if msg != WM_LBUTTONDOWN {
                return BoardOutcome::Idle;
            }
            if let Some(spec) = self.hit_existing_text_spec(doc, scale) {
                self.begin_inline_draft_state(&spec);
                return BoardOutcome::BeginInlineText(Box::new(spec));
            }
            let font = self.canvas.tool_profiles.text_font.clone();
            let min_h = (font.font_size() * 1.4 + BOX_PAD * 2.0).round().max(36.0);
            let style = callout_box_style(self.canvas.editor.style());
            let lc = (
                self.canvas.tool_profiles.callout_style.leader_color,
                self.canvas.tool_profiles.callout_style.leader_alpha,
            );
            let preview = build_callout_preview(
                doc,
                DEFAULT_CALLOUT_W,
                min_h,
                &font,
                self.canvas.tool_profiles.text_align_h,
                self.canvas.tool_profiles.text_align_v,
                style,
                lc,
                None,
                &[],
            );
            self.text_gesture = TextGesture::CalloutSizing {
                anchor_client: pt,
                anchor_doc: doc,
                cur_doc: doc,
                extended: false,
                box_origin: doc,
                box_w: DEFAULT_CALLOUT_W,
                box_h: min_h,
                min_h,
                style,
                preview,
            };
            return BoardOutcome::Repaint;
        }

        match &mut self.text_gesture {
            TextGesture::CalloutSizing {
                anchor_client,
                anchor_doc,
                cur_doc,
                extended,
                box_origin,
                box_w,
                box_h,
                min_h,
                style,
                preview,
            } => {
                if ((pt.x - anchor_client.x) as f32).hypot((pt.y - anchor_client.y) as f32)
                    >= CALLOUT_DRAG_THRESHOLD_PX
                {
                    *extended = true;
                }
                *cur_doc = doc;
                if *extended {
                    *box_origin = Point {
                        x: anchor_doc.x.min(doc.x),
                        y: anchor_doc.y.min(doc.y),
                    };
                    *box_w = (doc.x - anchor_doc.x)
                        .abs()
                        .round()
                        .clamp(MIN_CALLOUT_W, 16384.0);
                    *box_h = (doc.y - anchor_doc.y).abs().round().max(*min_h);
                } else {
                    *box_origin = *anchor_doc;
                    *box_w = DEFAULT_CALLOUT_W;
                    *box_h = *min_h;
                }
                let lc = (
                    self.canvas.tool_profiles.callout_style.leader_color,
                    self.canvas.tool_profiles.callout_style.leader_alpha,
                );
                *preview = build_callout_preview(
                    *box_origin,
                    *box_w,
                    *box_h,
                    &self.canvas.tool_profiles.text_font,
                    self.canvas.tool_profiles.text_align_h,
                    self.canvas.tool_profiles.text_align_v,
                    *style,
                    lc,
                    None,
                    &[],
                );
                if msg == WM_LBUTTONUP {
                    let (bo, bw, bh, st, pv) =
                        (*box_origin, *box_w, *box_h, *style, preview.take());
                    self.text_gesture = TextGesture::CalloutAiming {
                        box_origin: bo,
                        box_w: bw,
                        box_h: bh,
                        tip: doc,
                        curved: self.canvas.tool_profiles.curved_callout,
                        drawing: false,
                        stroke_origin: None,
                        path: Vec::new(),
                        leader_color: lc,
                        align_h: self.canvas.tool_profiles.text_align_h,
                        align_v: self.canvas.tool_profiles.text_align_v,
                        font: self.canvas.tool_profiles.text_font.clone(),
                        style: st,
                        preview: pv,
                    };
                }
                BoardOutcome::Repaint
            }
            TextGesture::CalloutAiming {
                box_origin,
                box_w,
                box_h,
                tip,
                curved,
                drawing,
                stroke_origin,
                path,
                leader_color,
                align_h,
                align_v,
                font,
                style,
                preview,
            } => {
                *curved = self.canvas.tool_profiles.curved_callout;
                let outside = !contains_box(*box_origin, *box_w, *box_h, doc, hit_pad);
                if msg == WM_LBUTTONDOWN {
                    *drawing = true;
                    *tip = doc;
                    *stroke_origin = Some(doc);
                    path.clear();
                    *preview = build_callout_preview(
                        *box_origin,
                        *box_w,
                        *box_h,
                        font,
                        *align_h,
                        *align_v,
                        *style,
                        *leader_color,
                        outside.then_some(doc),
                        path,
                    );
                    return BoardOutcome::Repaint;
                }
                if msg == WM_MOUSEMOVE {
                    if *drawing && *curved {
                        let origin = stroke_origin.unwrap_or(*tip);
                        if *tip != doc && (*tip != origin || !path.is_empty()) {
                            if path.len() >= 128 {
                                path.remove(1);
                            }
                            path.push(*tip);
                        }
                    }
                    *tip = doc;
                    *preview = build_callout_preview(
                        *box_origin,
                        *box_w,
                        *box_h,
                        font,
                        *align_h,
                        *align_v,
                        *style,
                        *leader_color,
                        outside.then_some(doc),
                        path,
                    );
                    return BoardOutcome::Repaint;
                }
                if msg == WM_LBUTTONUP && *drawing {
                    let curve = if outside && *curved {
                        std::mem::take(path)
                    } else {
                        Vec::new()
                    };
                    let geom =
                        TextBox::new(*box_w, BOX_PAD).and_then(|b| b.with_min_height(*box_h));
                    let spec = InlineDraftSpec {
                        index: None,
                        origin: *box_origin,
                        geometry: geom,
                        initial_text: String::new(),
                        font: font.clone(),
                        align_h: *align_h,
                        align_v: *align_v,
                        style: *style,
                        tip: outside.then_some(doc),
                        curve,
                        leader_color: Some(*leader_color),
                    };
                    self.text_gesture = TextGesture::None;
                    self.begin_inline_draft_state(&spec);
                    return BoardOutcome::BeginInlineText(Box::new(spec));
                }
                BoardOutcome::Idle
            }
            _ => BoardOutcome::Idle,
        }
    }
}
