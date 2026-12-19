//! Local, mutually exclusive flow contracts and queue planning. No window or transport state.
use crate::{
    image_decode::Image,
    loom_image_task::{Fault, MAX_REFS, MAX_SIDE},
    pixels::{self, Pixels},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) enum PresetFlow {
    #[default]
    None,
    SplitLayers {
        #[serde(default = "default_count")]
        count: u8,
    },
    ExtractAndFill,
    ExtractSubject,
    MaskRedraw,
}
fn default_count() -> u8 {
    4
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    ReplaceCanvas,
    MountSceneLayers,
    ExtractAndInpaint,
    SpawnIndependentPins,
}
otter_core::impl_json_enum! {
    for Action {
        "replace_canvas" => ReplaceCanvas,
        "mount_scene_layers" => MountSceneLayers,
        "extract_and_inpaint" => ExtractAndInpaint,
        "spawn_independent_pins" => SpawnIndependentPins,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PostFlow {
    pub action: Action,
    /// Number of upstream PNGs, before joining the two halves of a cutout.
    pub expected_count: u8,
    pub require_transparent_foreground: bool,
}
otter_core::impl_json_object! {
    for PostFlow (deny_unknown) {
        req "action" => action: Action,
        req "expected_count" => expected_count: u8,
        req "require_transparent_foreground" => require_transparent_foreground: bool,
    }
}

impl PresetFlow {
    pub(crate) fn contract(self) -> PostFlow {
        use Action::*;
        let (action, expected_count, require_transparent_foreground) = match self {
            Self::None | Self::MaskRedraw => (ReplaceCanvas, 1, false),
            Self::SplitLayers { count } => (MountSceneLayers, count.clamp(2, 6), true),
            Self::ExtractAndFill => (ExtractAndInpaint, 3, true),
            Self::ExtractSubject => (ReplaceCanvas, 1, true),
        };
        PostFlow {
            action,
            expected_count,
            require_transparent_foreground,
        }
    }

    pub(crate) fn instruction(self) -> String {
        match self {
            Self::None => String::new(),
            Self::SplitLayers { .. } => format!(
                "Decompose into exactly {} separate registered full-canvas PNG layers, bottom to top. First an opaque fully inpainted background, then distinct transparent RGBA foregrounds at their original coordinates and scale. No alternatives.",
                self.contract().expected_count
            ),
            Self::ExtractAndFill => concat!(
                "Return exactly 3 registered full-canvas PNG layers at original scale and coordinates: ",
                "(1) opaque background with only the requested objects removed and occlusions inpainted; ",
                "(2) transparent RGBA LEFT half of those objects; (3) transparent RGBA RIGHT half. ",
                "Split each object's bounding box vertically at its midpoint, not the canvas midpoint. ",
                "Both halves visible and complementary; no gap, overlap, divider, duplicate, crop or recentering."
            ).into(),
            Self::ExtractSubject => "Extract only the requested subject on one transparent full-canvas RGBA PNG at its exact original coordinates and scale.".into(),
            Self::MaskRedraw => "Redraw only the white editable mask area. Preserve all black protected pixels. Return one registered full-canvas PNG.".into(),
        }
    }
}

pub(crate) enum FlowOutcome {
    CanvasEdit {
        edited: Image,
    },
    IndependentPins {
        images: Vec<Image>,
    },
    SceneLayers {
        background: Image,
        foregrounds: Vec<Image>,
    },
    ExtractAndInpaint {
        background: Image,
        extracted: Image,
    },
    ExtractedSubject {
        subject: Image,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefBinding {
    pub uid: String,
    pub label: String,
}
pub(crate) type ReferenceEntry = (RefBinding, Image);

/// A monotonically increasing seed is unique over one 16-bit cycle.
pub(crate) fn next_ref_uid(seed: u64) -> String {
    format!("@r{:04x}", seed as u16)
}
pub(crate) fn unused_ref_uid(seed: u64, refs: &[ReferenceEntry]) -> Result<String, Fault> {
    (0..=refs.len().min(u16::MAX as usize))
        .map(|i| next_ref_uid(seed.wrapping_add(i as u64)))
        .find(|uid| !refs.iter().any(|(r, _)| r.uid.eq_ignore_ascii_case(uid)))
        .ok_or(Fault::Limit)
}

fn validate_refs(refs: &[ReferenceEntry], max: usize) -> Result<(), Fault> {
    if refs.len() > MAX_REFS.min(max) {
        return Err(Fault::Limit);
    }
    for (i, (r, _)) in refs.iter().enumerate() {
        let hex = r.uid.strip_prefix("@r").ok_or(Fault::Invalid)?;
        if !(3..=4).contains(&hex.len())
            || !hex.bytes().all(|c| c.is_ascii_hexdigit())
            || refs[..i]
                .iter()
                .any(|(other, _)| r.uid.eq_ignore_ascii_case(&other.uid))
        {
            return Err(Fault::Invalid);
        }
    }
    Ok(())
}

// Bind ordinals before a batch merge can change their meaning. Never send local
// file labels (which may carry paths or instructions) as part of the legend.
fn bind(raw: &str, refs: &[ReferenceEntry]) -> Result<String, Fault> {
    if raw.trim().is_empty() || raw.len() > 4096 {
        return Err(Fault::Invalid);
    }
    let mut text = raw.to_owned();
    for (i, (zh, en, suffix)) in [
        ("一", "first", "st"),
        ("二", "second", "nd"),
        ("三", "third", "rd"),
        ("四", "fourth", "th"),
    ]
    .iter()
    .enumerate()
    {
        let n = i + 1;
        let Some((binding, _)) = refs.get(i) else {
            break;
        };
        for phrase in [
            format!("第{zh}张参考图"),
            format!("第{zh}张图"),
            format!("第{n}张参考图"),
            format!("第{n}张图"),
            format!("参考图{n}"),
            format!("图{n}"),
            format!("{en} reference image"),
            format!("{en} image"),
            format!("{en} picture"),
            format!("{en} reference"),
            format!("{n}{suffix} image"),
            format!("reference image {n}"),
            format!("reference {n}"),
            format!("image #{n}"),
            format!("image {n}"),
        ] {
            let lower = text.to_ascii_lowercase();
            for (start, _) in lower
                .match_indices(&phrase)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                let end = start + phrase.len();
                if text[end..].starts_with(|c: char| c.is_ascii_alphanumeric())
                    || (phrase.is_ascii()
                        && text[..start].ends_with(|c: char| c.is_ascii_alphanumeric()))
                {
                    continue;
                }
                text.replace_range(start..end, &binding.uid);
            }
        }
    }
    for token in text.split("@r").skip(1) {
        let len = token.bytes().take_while(u8::is_ascii_hexdigit).count();
        if len >= 3
            && !refs
                .iter()
                .any(|(r, _)| r.uid[2..].eq_ignore_ascii_case(&token[..len]))
        {
            return Err(Fault::Invalid);
        }
    }
    Ok(text)
}

pub(crate) fn resolve_prompt_references(
    raw_prompt: &str,
    refs: &[ReferenceEntry],
    max_refs: usize,
) -> Result<(String, Vec<Image>), Fault> {
    resolve_with_slots(raw_prompt, refs, max_refs, false)
}

pub(crate) fn resolve_with_slots(
    raw_prompt: &str,
    refs: &[ReferenceEntry],
    max_refs: usize,
    guide: bool,
) -> Result<(String, Vec<Image>), Fault> {
    validate_refs(refs, max_refs)?;
    let mut text = bind(raw_prompt, refs)?;
    if !refs.is_empty() {
        text.push_str(" | First input = target canvas, NOT a reference. Added images in order:");
        for (i, (binding, _)) in refs.iter().enumerate() {
            let n = i + 1;
            text.push_str(&format!(
                " {}=第{n}张参考图=Reference Image {n} (input #{});",
                binding.uid,
                n + 1 + usize::from(guide)
            ));
        }
    }
    if text.len() > 4096 {
        return Err(Fault::Limit);
    }
    Ok((text, refs.iter().map(|(_, image)| image.clone()).collect()))
}

pub(crate) struct BatchTaskSpec {
    pub task_id: u64,
    pub targeted_annotation_ids: Vec<String>,
    pub pin_id: u64,
    pub preset: PresetFlow,
    pub prompt: String,
    /// x, y, width, height in source pixels.
    pub region: Option<[u32; 4]>,
    pub references: Vec<ReferenceEntry>,
}
pub(crate) struct BatchExecutionPlan {
    pub task_ids: Vec<u64>,
    pub targeted_annotation_ids: Vec<String>,
    pub pin_id: u64,
    pub preset: PresetFlow,
    pub prompt: Result<String, Fault>,
    pub references: Vec<ReferenceEntry>,
    pub regions: Option<Vec<[u32; 4]>>,
}
impl BatchExecutionPlan {
    /// Materialize only the running group's union. Mixed whole/region groups have no mask.
    pub(crate) fn mask(&self, (w, h): (u32, u32)) -> Result<Option<Pixels>, Fault> {
        if !matches!(self.preset, PresetFlow::None | PresetFlow::MaskRedraw) {
            return Ok(None);
        }
        let Some(regions) = &self.regions else {
            return Ok(None);
        };
        if w.min(h) == 0 || w.max(h) > MAX_SIDE {
            return Err(Fault::Limit);
        }
        let len = (w * h * 4) as usize;
        let lease = pixels::reserve(len).ok_or(Fault::Limit)?;
        let mut bytes = vec![255; len];
        for &[x, y, rw, rh] in regions {
            if rw == 0 || rh == 0 || x.saturating_add(rw) > w || y.saturating_add(rh) > h {
                return Err(Fault::Invalid);
            }
            for row in y..y + rh {
                let start = ((row * w + x) * 4) as usize;
                bytes[start..start + rw as usize * 4].fill(0);
            }
        }
        Ok(Some(Pixels::from_reserved(bytes, lease)))
    }
}

/// A different pin, an exclusive preset, conflicting UID or a full reference
/// strip is a queue barrier. Never drop a pending edit to make a batch fit.
pub(crate) fn plan_batch_groups(tasks: &[BatchTaskSpec]) -> Vec<BatchExecutionPlan> {
    let mut out: Vec<BatchExecutionPlan> = Vec::new();
    for t in tasks {
        let prompt = validate_refs(&t.references, MAX_REFS)
            .and_then(|_| bind(&t.prompt, &t.references))
            .map(|s| match t.region {
                Some([x, y, w, h]) => format!("Region (x={x},y={y},w={w},h={h}): {s}"),
                None => s,
            });
        if let (Some(last), Ok(next)) = (out.last_mut(), &prompt) {
            if last.pin_id == t.pin_id
                && last.preset == PresetFlow::None
                && t.preset == PresetFlow::None
            {
                let mut merged = last.references.clone();
                let compatible = t.references.iter().all(|(binding, image)| {
                    if let Some((_, old)) = merged
                        .iter()
                        .find(|(r, _)| r.uid.eq_ignore_ascii_case(&binding.uid))
                    {
                        return (old.width, old.height) == (image.width, image.height)
                            && old.pixels == image.pixels;
                    }
                    merged.push((binding.clone(), image.clone()));
                    merged.len() <= MAX_REFS
                });
                if let Ok(prev) = &last.prompt {
                    let instruction = if last.task_ids.len() == 1 {
                        "Keep lighting and composition coherent. "
                    } else {
                        ""
                    };
                    let combined = format!("{instruction}{prev} | {next}");
                    if compatible && resolve_prompt_references(&combined, &merged, MAX_REFS).is_ok()
                    {
                        last.prompt = Ok(combined);
                        last.task_ids.push(t.task_id);
                        for id in &t.targeted_annotation_ids {
                            if !last.targeted_annotation_ids.contains(id) {
                                last.targeted_annotation_ids.push(id.clone());
                            }
                        }
                        last.references = merged;
                        if let (Some(regions), Some(region)) = (&mut last.regions, t.region) {
                            regions.push(region)
                        } else {
                            last.regions = None
                        }
                        continue;
                    }
                }
            }
        }
        out.push(BatchExecutionPlan {
            task_ids: vec![t.task_id],
            targeted_annotation_ids: t.targeted_annotation_ids.clone(),
            pin_id: t.pin_id,
            preset: t.preset,
            prompt,
            references: t.references.clone(),
            regions: t.region.map(|r| vec![r]),
        });
    }
    out
}
