//! Text-input transactions; in-place drafts do not modify documents, and commit verifies document identity/version.
use super::canvas::Canvas;
use super::State;
use crate::tool_profiles::inpaint::MagicEraserMode;
use crate::{editor::Tool, text_annotation::TextAnnotation, viewport::Point};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, LoadCursorW, SetCursor, HTCLIENT, IDC_CROSS, MB_ICONERROR, MB_OK,
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_SETCURSOR,
};
#[path = "text_box_gesture.rs"]
pub(super) mod box_drag;
#[path = "annotation_callout_paint.rs"]
pub(super) mod callout;
#[path = "text_inline.rs"]
pub(super) mod inline;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "text_input_tests.rs"]
mod tests;

pub(super) struct Pending {
    curve: Vec<Point>,
    tip: Option<Point>,
    leader_color: Option<(crate::stroke_style::Color, f32)>,
    align_h: crate::text_annotation::TextAlignH,
    align_v: crate::text_annotation::TextAlignV,
    index: Option<usize>,
    point: Point,
    pixels: crate::pixels::Pixels,
    stamp: crate::editor::DocumentStamp,
    text: Option<TextAnnotation>,
    geometry: Option<crate::text_annotation::TextBox>,
    tool: Tool,
    font: crate::text_annotation::TextFont,
    style: crate::stroke_style::StrokeStyle,
}
impl Pending {
    fn refill(canvas: &Canvas, mode: MagicEraserMode) -> windows::core::Result<Option<Self>> {
        if canvas.tool != Tool::MagicEraser
            || !canvas.tool_profiles.magic_eraser.auto_refill
            || canvas.tool_profiles.magic_eraser.mode != mode
            || canvas.minified.is_some()
            || canvas.display_waiting
            || canvas.crop_mode
            || canvas.blocks_wheel()
        {
            return Ok(None);
        }
        let Some(image) = &canvas.image else {
            return Ok(None);
        };
        let Some(stroke) = canvas
            .editor
            .elements()
            .last()
            .filter(|s| s.tool == Tool::MagicEraser)
        else {
            return Ok(None);
        };
        let hint = canvas
            .editor
            .refill_hint(&image.pixels, (image.width, image.height));
        let profile = &canvas.tool_profiles.text_font;
        let (point, font, color) = if let Some(hint) = hint {
            // Free text includes padding. Align with the actual exported baseline.
            let (sample, bold) = match hint.grid_bold {
                Some(bold) => ("国", bold),
                None => ("0", profile.bold()),
            };
            let Some(probe) = TextAnnotation::new(sample, profile.family(), hint.font_size, bold)
            else {
                return Ok(None);
            };
            let metrics = super::annotation_text::measure_flip_metrics(&probe)?;
            (
                Point {
                    x: hint.baseline.x - metrics.left_inset,
                    y: hint.baseline.y - metrics.baseline_from_top,
                },
                probe.font().clone(),
                hint.color,
            )
        } else {
            // A blank field, multi-line selection or irregular stroke still needs
            // a usable draft. Anchor it to the top left, independent of drag direction.
            let mut origin = Point {
                x: image.width as f32,
                y: image.height as f32,
            };
            for p in &stroke.points {
                origin.x = origin.x.min(p.x);
                origin.y = origin.y.min(p.y);
            }
            let Some(layer) = &stroke.inpaint else {
                return Ok(None);
            };
            let radius = match &layer.spec {
                crate::editor::inpaint::InpaintSpec::MagicEraser {
                    mode: MagicEraserMode::Brush,
                    brush_size,
                    ..
                } => *brush_size * 0.5,
                _ => 0.,
            };
            // Captured brush motion may extend past a nonzero crop origin.
            let frame = canvas.editor.annotation_frame();
            origin.x = (origin.x - radius).max(frame.map_or(0., |f| f.x as f32));
            origin.y = (origin.y - radius).max(frame.map_or(0., |f| f.y as f32));
            // Try the brush contact first. A linear stride can land only on
            // transparent padding when it is a multiple of the patch width.
            let dark = layer
                .patches
                .first()
                .and_then(|patch| {
                    let r = patch.rect;
                    let contact = stroke.points.first().and_then(|p| {
                        let x = (p.x as usize).checked_sub(r.x)?;
                        let y = (p.y as usize).checked_sub(r.y)?;
                        if x >= r.width || y >= r.height {
                            return None;
                        }
                        let i = (y * r.width + x) * 4;
                        patch.pixels.get(i..i + 4).filter(|p| p[3] == 255)
                    });
                    contact.or_else(|| {
                        patch
                            .pixels
                            .chunks_exact(r.width * 4)
                            .step_by(r.height.div_ceil(16))
                            .flat_map(|row| row.chunks_exact(4).step_by(r.width.div_ceil(16)))
                            .find(|p| p[3] == 255)
                    })
                })
                .is_some_and(|p| {
                    u32::from(p[2]) * 3 + u32::from(p[1]) * 6 + u32::from(p[0]) < 1280
                });
            let v = if dark { 245 } else { 24 };
            (origin, profile.clone(), crate::stroke_style::Color(v, v, v))
        };
        Ok(Some(Self {
            point,
            pixels: image.pixels.clone(),
            stamp: canvas.editor.document_stamp(),
            tool: Tool::MagicEraser,
            font,
            style: crate::stroke_style::StrokeStyle::default().with_color(color),
            align_h: Default::default(),
            align_v: Default::default(),
            tip: None,
            curve: Vec::new(),
            leader_color: None,
            index: None,
            text: None,
            geometry: None,
        }))
    }

    fn at_point(canvas: &mut Canvas, screen: Point) -> windows::core::Result<Option<Self>> {
        let Some(point) = canvas.image_point(screen, false) else {
            return Ok(None);
        };
        let index = unsafe {
            super::selection_hit::pick(
                &canvas.factory,
                &canvas.editor,
                point,
                5.0 / canvas.viewport.scale,
            )
        }?;
        let Some(index) = index.filter(|index| {
            let tool = canvas.editor.elements()[*index].tool;
            canvas.can_select_annotation(*index)
                && (tool == Tool::Text || (canvas.tool == Tool::Select && tool == Tool::Serial))
        }) else {
            return Ok(None);
        };
        canvas.selected = Some((index, canvas.editor.revision()));
        canvas.multi_selection = None;
        Ok(Self::selected(canvas))
    }
    pub(super) fn selected(canvas: &Canvas) -> Option<Self> {
        let index = canvas.selected_index()?;
        let stroke = &canvas.editor.elements()[index];
        let text = stroke.text.clone()?;
        if !matches!(stroke.tool, Tool::Text | Tool::Serial) {
            return None;
        }
        Some(Self {
            tip: text.callout(),
            curve: text.curve().to_vec(),
            leader_color: text.leader_color(),
            align_h: text.align_h(),
            align_v: text.align_v(),
            index: Some(index),
            point: stroke.points[0],
            pixels: canvas.image.as_ref()?.pixels.clone(),
            stamp: canvas.editor.document_stamp(),
            font: text.font().clone(),
            style: stroke.style(),
            geometry: text.geometry(),
            text: Some(text),
            tool: canvas.tool,
        })
    }
    pub(super) fn commit(
        &self,
        canvas: &mut Canvas,
        text: TextAnnotation,
        size: Point,
    ) -> windows::core::Result<bool> {
        if !self.stamp.matches(&canvas.editor)
            || canvas.tool != self.tool
            || !canvas
                .image
                .as_ref()
                .is_some_and(|image| image.pixels.same_storage(&self.pixels))
        {
            return Ok(false);
        }
        if let Some(index) = self.index {
            // Without content/font changes, remeasurement must not alter manually adjusted text boxes.
            if self.text.as_ref() == Some(&text) {
                return Ok(false);
            }
            let changed = canvas
                .editor
                .replace_text(index, size, text)
                .map_err(edit_error)?;
            if changed {
                canvas.selected = Some((index, canvas.editor.revision()));
            }
            Ok(changed)
        } else {
            let index = canvas
                .editor
                .insert_text_with_style(self.point, size, text, self.style)
                .map_err(edit_error)?;
            if let Some(index) = index {
                canvas.select_created_annotation(index);
            }
            Ok(index.is_some())
        }
    }
    pub(super) fn text(&self) -> Option<&TextAnnotation> {
        self.text.as_ref()
    }
}
fn edit_error(error: crate::editor::EditError) -> windows::core::Error {
    windows::core::Error::new(E_FAIL, format!("Text edit rejected: {error:?}"))
}
pub(super) unsafe fn after_erase(hwnd: HWND, state: &State, mode: MagicEraserMode) {
    if state.inline_text.borrow().is_some()
        || state.pin_locked.get()
        || state.group_hidden.get()
        || !IsWindowVisible(hwnd).as_bool()
    {
        return;
    }
    let pending = Pending::refill(&state.canvas.borrow(), mode);
    match pending {
        Ok(Some(pending)) => run(hwnd, state, pending),
        Ok(None) => {}
        Err(error) => eprintln!("native-text-refill: {error}"),
    }
}
pub(super) unsafe fn edit_selected(hwnd: HWND, state: &State) {
    if !super::display_edit::prepare(state) {
        return;
    }
    let pending = {
        let mut canvas = state.canvas.borrow_mut();
        canvas.cancel_gesture();
        Pending::selected(&canvas)
    };
    if let Some(pending) = pending {
        run(hwnd, state, pending);
    }
}
pub(super) unsafe fn edit_at(hwnd: HWND, state: &State, point: Point) {
    if !super::display_edit::prepare_text_at(state, point) {
        return;
    }
    let pending = {
        let mut canvas = state.canvas.borrow_mut();
        canvas.cancel_gesture();
        Pending::at_point(&mut canvas, point)
    };
    match pending {
        Ok(Some(pending)) => run(hwnd, state, pending),
        Ok(None) => {}
        Err(error) => eprintln!("native-text-hit: {error}"),
    }
}
pub(super) unsafe fn insert(hwnd: HWND, state: &State, point: Point) {
    if !super::display_edit::prepare_text_at(state, point) {
        return;
    }
    let existing = {
        let mut canvas = state.canvas.borrow_mut();
        canvas.cancel_gesture();
        Pending::at_point(&mut canvas, point)
    };
    match existing {
        Ok(Some(pending)) => {
            run(hwnd, state, pending);
            return;
        }
        Err(error) => {
            eprintln!("native-text-hit: {error}");
            return;
        }
        Ok(None) => {}
    }
    let pending = {
        let mut canvas = state.canvas.borrow_mut();
        canvas.cancel_gesture();
        canvas.image_point(point, false).and_then(|point| {
            canvas.image.as_ref().map(|image| Pending {
                tip: None,
                curve: Vec::new(),
                leader_color: None,
                align_h: canvas.tool_profiles.text_align_h,
                align_v: canvas.tool_profiles.text_align_v,
                index: None,
                point,
                pixels: image.pixels.clone(),
                stamp: canvas.editor.document_stamp(),
                text: None,
                geometry: canvas.tool_profiles.text_box,
                tool: Tool::Text,
                font: canvas.tool_profiles.text_font.clone(),
                style: canvas.editor.style(),
            })
        })
    };
    let Some(pending) = pending else {
        return;
    };
    run(hwnd, state, pending);
}
unsafe fn run(hwnd: HWND, state: &State, pending: Pending) {
    if let Err(error) = inline::begin(hwnd, state, pending) {
        crate::desktop::modal_message::show(
            Some(hwnd),
            &HSTRING::from(crate::ui_text::format(
                "action-text-failed",
                &[("error", error.to_string().into())],
            )),
            w!("Otter"),
            MB_OK | MB_ICONERROR,
        );
    }
}
unsafe fn commit_content(
    state: &State,
    pending: &Pending,
    content: &str,
) -> windows::core::Result<()> {
    if pending.text.as_ref().is_some_and(|text| {
        text.content().replace("\r\n", "\n").replace('\r', "\n")
            == content.replace("\r\n", "\n").replace('\r', "\n")
            && text.align_h() == pending.align_h
            && text.align_v() == pending.align_v
            && text.leader_color() == pending.leader_color
    }) {
        return Ok(());
    }
    let constructor = if pending.text.is_some() {
        TextAnnotation::restored
    } else {
        TextAnnotation::new
    };
    // Cancelling an empty new annotation is intentional. A nonempty draft
    // rejected by allocation or validation is not an empty successful edit.
    if pending.text.is_none() && content.trim().is_empty() {
        return Ok(());
    }
    let text = constructor(
        content,
        pending.font.family(),
        pending.font.font_size(),
        pending.font.bold(),
    )
    .ok_or_else(|| {
        windows::core::Error::new(E_FAIL, crate::ui_text::text("action-text-draft-rejected"))
    })?;
    let text = text
        .with_geometry(pending.geometry)
        .with_alignment(pending.align_h, pending.align_v);
    let text = if let Some(tip) = pending.tip {
        text.with_callout(tip)
            .and_then(|t| t.with_curve(&pending.curve))
            .and_then(|t| t.with_leader_color(pending.leader_color))
            .ok_or_else(|| edit_error(crate::editor::EditError::InvalidPoint))?
    } else if pending.leader_color.is_some() {
        text.with_leader_color(pending.leader_color)
            .ok_or_else(|| edit_error(crate::editor::EditError::InvalidPoint))?
    } else {
        text
    };
    let size = super::annotation_text::measure(&text)?;
    // The session format carries bold only on boxed text. Fit after typing so
    // the draft can grow freely and its original inset survives a round trip.
    let text = if matches!(pending.tool, Tool::MagicEraser | Tool::Text)
        && pending.index.is_none()
        && text.geometry().is_none()
        && text.bold()
    {
        let geometry = crate::text_annotation::TextBox::new(size.x, text.padding())
            .ok_or_else(|| edit_error(crate::editor::EditError::InvalidPoint))?;
        text.with_geometry(Some(geometry))
    } else {
        text
    };
    pending.commit(&mut state.canvas.borrow_mut(), text, size)?;
    Ok(())
}
