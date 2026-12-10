//! Apply a family to selected objects as one history entry, including asynchronous redaction pixels.
use super::{preset_capture, preset_values as values, Canvas};
use crate::{
    blur::Region,
    blur_image::BlurImage,
    blur_job::Request,
    editor::{Stroke, Tool},
    text_annotation::TextFont,
    viewport::Point,
};
use otter_core::tool_style_presets::{PresetFamily, StylePresetSlot};
use windows::{
    core::{Error, Result},
    Win32::Foundation::E_INVALIDARG,
};

pub(in crate::desktop) struct Pending {
    indices: Vec<usize>,
    slot: StylePresetSlot,
    revision: u64,
    tool: Tool,
    first_blur: usize,
}

pub(super) enum Plan {
    Immediate,
    Prepare(Request, Pending),
}

fn invalid() -> Error {
    Error::new(E_INVALIDARG, "Invalid annotation geometry or preset")
}
pub(super) fn prepare(c: &Canvas, tool: Tool, slot: StylePresetSlot) -> Result<Plan> {
    let StylePresetSlot::Redact(s) = slot else {
        return Ok(Plan::Immediate);
    };
    let selected = c.selected_indices_ref();
    let Some(first_blur) = selected.iter().copied().find(|&i| {
        c.editor.elements()[i]
            .blur
            .as_ref()
            .is_some_and(|old| old.strength() != s.blur_strength)
    }) else {
        return Ok(Plan::Immediate);
    };
    let image = c.image.as_ref().ok_or_else(invalid)?;
    let revision = c.editor.revision();
    Ok(Plan::Prepare(
        Request {
            stamp: c.editor.document_stamp(),
            target: Some(first_blur),
            annotation_frame: c.editor.annotation_frame(),
            base_projection: c.editor.raster_base_projection(),
            source: c.editor.layers().ok_or_else(invalid)?.clone(),
            size: (image.width, image.height),
            area: Region {
                x: 0,
                y: 0,
                width: image.width,
                height: image.height,
            },
            sigma: s.blur_strength,
            revision,
        },
        Pending {
            indices: selected.to_vec(),
            revision,
            slot,
            tool,
            first_blur,
        },
    ))
}
impl Pending {
    pub(in crate::desktop) fn matches(&self, c: &Canvas, r: &Request) -> bool {
        self.revision == r.revision
            && r.target == Some(self.first_blur)
            && c.selected_indices_ref() == self.indices
            && preset_capture::target(c)
                .is_some_and(|(tool, _, f)| tool == self.tool && f == PresetFamily::Redact)
    }
    pub(in crate::desktop) unsafe fn apply(self, c: &mut Canvas, image: BlurImage) -> Result<bool> {
        let changed = apply(c, self.slot, Some(&image))?;
        values::update_profile(c, self.tool, false, self.slot);
        Ok(changed)
    }
}

pub(super) unsafe fn apply(
    c: &mut Canvas,
    slot: StylePresetSlot,
    blur: Option<&BlurImage>,
) -> Result<bool> {
    let indices = c.selected_indices();
    let changed = c.editor.apply_style_preset_batch(
        &indices,
        |error| Error::new(E_INVALIDARG, format!("Style preset: {error:?}")),
        |original, next| edit(original, next, slot, blur),
    )?;
    if changed {
        let revision = c.editor.revision();
        c.selected = Some((indices[0], revision));
        if let Some((_, version)) = &mut c.multi_selection {
            *version = revision;
        }
    }
    Ok(changed)
}

unsafe fn edit(
    old: &Stroke,
    next: &mut Stroke,
    slot: StylePresetSlot,
    blur: Option<&BlurImage>,
) -> Result<bool> {
    let base = old.style();
    let mut pixels_changed = false;
    let style = match slot {
        StylePresetSlot::Geometry(s) => {
            if matches!(old.tool, Tool::Arrow | Tool::Line) {
                next.tool = if s.arrow_mode {
                    Tool::Arrow
                } else {
                    Tool::Line
                };
            }
            values::geometry(s, base)
        }
        StylePresetSlot::CalloutSerial(s) if old.tool == Tool::Serial => {
            let [a, b] = old.points[..] else {
                return Err(invalid());
            };
            let center = Point {
                x: (a.x + b.x) / 2.,
                y: (a.y + b.y) / 2.,
            };
            let r = s.serial_radius;
            next.points[0] = Point {
                x: center.x - r,
                y: center.y - r,
            };
            next.points[1] = Point {
                x: center.x + r,
                y: center.y + r,
            };
            s.serial_style.apply(base)
        }
        StylePresetSlot::CalloutSerial(s) => {
            let mut t = old
                .text
                .clone()
                .ok_or_else(invalid)?
                .with_leader_color(Some((s.leader_color, s.leader_alpha)))
                .ok_or_else(invalid)?;
            if let Some(tip) = t.callout() {
                if !s.curved_callout && !t.curve().is_empty() {
                    t = t.with_curve(&[]).ok_or_else(invalid)?;
                } else if s.curved_callout && t.curve().is_empty() {
                    let origin = old.points[0];
                    let dx = tip.x - origin.x;
                    let dy = tip.y - origin.y;
                    let mid = Point {
                        x: origin.x + 0.5 * dx - 0.1 * dy,
                        y: origin.y + 0.5 * dy + 0.1 * dx,
                    };
                    t = t.with_curve(&[origin, mid, tip]).ok_or_else(invalid)?;
                }
            }
            next.text = Some(t);
            s.bubble
                .apply(base)
                .with_corner_radius_value(s.radius)
                .unwrap()
        }
        StylePresetSlot::Text(s) => {
            let text = old.text.as_ref().ok_or_else(invalid)?;
            let font = TextFont::new(text.family(), s.font_size, s.bold).ok_or_else(invalid)?;
            let (h, v) = values::text_align(s);
            let t = text
                .with_font(font)
                .with_geometry(values::text_box(s))
                .with_alignment(h, v);
            if &t != text {
                let size = super::super::annotation_text::measure(&t)?;
                let origin = old.points[0];
                next.points[1] = Point {
                    x: origin.x + size.x,
                    y: origin.y + size.y,
                };
                otter_core::rotation::preserve_center(&old.points, &mut next.points, old.rotation);
                next.text = Some(t);
            }
            s.paint
                .apply(base)
                .with_corner_radius_value(s.radius)
                .unwrap()
        }
        StylePresetSlot::Redact(s) => {
            let changed = |b: &&BlurImage| b.strength() != s.blur_strength;
            if let Some(old) = old.blur.as_ref().filter(changed) {
                let prepared = blur
                    .filter(|img| img.width() == old.width() && img.height() == old.height())
                    .ok_or_else(invalid)?;
                next.blur = Some(prepared.clone());
                pixels_changed = true;
            }
            // A preset may change future mask geometry, never the coverage of an existing mask.
            values::redact(s, base, old.tool)
        }
    };
    next.apply_style(style);
    Ok(pixels_changed
        || next.style() != base
        || next.tool != old.tool
        || next.text != old.text
        || next.points != old.points)
}
