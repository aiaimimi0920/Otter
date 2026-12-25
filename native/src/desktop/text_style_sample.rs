//! One-shot style pickup. The gesture never inserts, edits, or erases source text.
use super::*;
use crate::{crop_geometry::Rect, stroke_style::StrokeStyle, text_annotation::TextFont};
use desktop::{edit_properties, pin_palette_source::Source};

fn sample(s: &State, r: Rect) -> Option<(TextFont, StrokeStyle)> {
    let (source, evidence) = Source::capture_document(s)?;
    let c = s.canvas.borrow();
    // Prefer the actual font of a visible native label to a raster estimate.
    let center = Point {
        x: (r.x + r.width / 2.) as f32,
        y: (r.y + r.height / 2.) as f32,
    };
    // Hit testing skips locked strokes. If a mask could cover the label, only
    // the composed display (not the editable object under it) is authoritative.
    let hit = if c
        .editor
        .elements()
        .iter()
        .any(crate::editor::is_privacy_redaction)
    {
        None
    } else {
        unsafe { desktop::selection_hit::pick(&c.factory, &c.editor, center, 0.) }.ok()?
    };
    if let Some(index) = hit {
        let stroke = &c.editor.elements()[index];
        if stroke.tool == Tool::Text
            && stroke.opacity > 0.
            && c.editor.element_effective_visible(index)
        {
            let text = stroke.text.as_ref()?;
            let font = TextFont::new(text.family(), text.font_size(), text.bold())?;
            return Some((font, stroke.style()));
        }
    }
    drop(c);
    let image = source.text_region(r)?;
    let (font, color) =
        crate::editor::inpaint::sample_text_style(&image.pixels, image.width as usize)?;
    if !evidence.current(s) {
        return None;
    }
    Some((font, StrokeStyle::default().with_color(color)))
}

pub(super) unsafe fn finish(hwnd: HWND, s: &State, mut drag: Drag, screen: Point) {
    let c = s.canvas.borrow();
    if !s.lifetime.owns(hwnd)
        || !drag.stamp.matches(&c.editor)
        || c.tool != Tool::Text
        || c.tool_profiles.callout
        || c.crop_mode
    {
        return;
    }
    let Some(end) = c.image_point(screen, true) else {
        return;
    };
    drop(c);
    drag.cur_img = end;
    let (x, y, w, h) = drag.box_bounds();
    let r = Rect {
        x: x.round().into(),
        y: y.round().into(),
        width: ((x + w).round() - x.round()).into(),
        height: ((y + h).round() - y.round()).into(),
    };
    let matched = if r.width >= 3. && r.height >= 6. {
        sample(s, r)
    } else {
        None
    };
    if !s.lifetime.owns(hwnd) {
        return;
    }
    if let Some((font, style)) = matched {
        let mut c = s.canvas.borrow_mut();
        if !drag.stamp.matches(&c.editor) || c.tool != Tool::Text || c.tool_profiles.callout {
            return;
        }
        c.tool_profiles.text_font = font;
        c.editor.set_style(style);
        drop(c);
        if let Err(err) = edit_properties::finish(hwnd, s, edit_properties::TEXT_SAMPLE) {
            eprintln!("native-text-sample: {err}");
        }
    } else {
        use desktop::silent_capture_toast::{self, Action, Tone};
        let _ = silent_capture_toast::show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text("edit-text-sample-miss"),
            "",
            Action::None,
            Some(2400),
        );
    }
}
