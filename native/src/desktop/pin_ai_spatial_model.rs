//! Pure data model, target identity, task queue (with exclusive `PresetFlow` and `@rXXXX`
//! dual-index `DraftRef`s), and per-task spatial region compositing for O2 Spatial AI.
use super::{composer::layout::preset_label, refs::DraftRef};
use crate::{
    ai_flow_contract::PresetFlow,
    ai_flow_scene::FlowCleanup,
    desktop::pin_palette_source::Evidence,
    desktop::{image::Image, pin_palette_source::buffer},
    editor::DocumentStamp,
    loom_image_task::Fault,
    pixels::Pixels,
    ui_text::{self, text as tr},
};
use zeroize::Zeroizing;

#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum AiTarget {
    WholePin,
    Controls {
        key: String,
        indices: Vec<usize>,
        layer_ids: Vec<u64>,
        label: String,
        image_bounds: Option<[u32; 4]>,
    },
}

impl AiTarget {
    pub(in crate::desktop) fn key(&self) -> &str {
        match self {
            Self::WholePin => "__whole_pin__",
            Self::Controls { key, .. } => key.as_str(),
        }
    }

    pub(in crate::desktop) fn label(&self) -> String {
        match self {
            Self::WholePin => tr("pin-ai-whole-pin").to_owned(),
            Self::Controls { label, .. } => label.clone(),
        }
    }

    pub(in crate::desktop) fn is_whole_pin(&self) -> bool {
        matches!(self, Self::WholePin)
    }

    pub(in crate::desktop) fn image_bounds(&self) -> Option<[u32; 4]> {
        match self {
            Self::WholePin => None,
            Self::Controls { image_bounds, .. } => *image_bounds,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum TaskStatus {
    Editing,
    Queued,
    Running,
    Review { approved: bool },
    DoneExpanded,
    Failed,
}

/// Only typed, display-safe reasons cross the worker/UI boundary. Never display
/// transport errors, prompts, gateway addresses or server response bodies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) enum TaskFailure {
    Loom(Fault),
    Source,
    Apply,
    Busy,
    MaskHint,
    Worker,
}

impl TaskFailure {
    fn label(self) -> &'static str {
        tr(match self {
            Self::Loom(Fault::Offline) => "pin-ai-error-offline",
            Self::Loom(Fault::Denied) => "pin-ai-error-denied",
            Self::Loom(Fault::Changed) => "pin-ai-error-changed",
            Self::Loom(Fault::Invalid) => "pin-ai-error-invalid",
            Self::Loom(Fault::Limit) => "pin-ai-error-limit",
            Self::Loom(Fault::Unknown) => "pin-ai-error-unknown",
            Self::Loom(Fault::Stopped) => "pin-ai-error-stopped",
            Self::Loom(Fault::Timeout) => "pin-ai-error-timeout",
            Self::Loom(Fault::Failed) => "pin-ai-error-failed",
            Self::Source => "pin-ai-error-source",
            Self::Apply => "pin-ai-error-apply",
            Self::Busy => "pin-ai-error-busy",
            Self::MaskHint => "pin-ai-error-mask",
            Self::Worker => "pin-ai-error-worker",
        })
    }
}

#[derive(Clone)]
pub(in crate::desktop) struct AiTask {
    pub id: u64,
    pub target: AiTarget,
    pub prompt: Zeroizing<String>,
    pub preset: PresetFlow,
    pub references: Vec<DraftRef>,
    pub status: TaskStatus,
    pub failure: Option<TaskFailure>,
}

impl AiTask {
    pub(in crate::desktop) fn fail(&mut self, reason: TaskFailure) {
        self.status = TaskStatus::Failed;
        self.failure = Some(reason);
    }

    pub(in crate::desktop) fn failure_reason(&self) -> Option<&'static str> {
        (self.status == TaskStatus::Failed)
            .then(|| self.failure.unwrap_or(TaskFailure::Worker).label())
    }

    pub(in crate::desktop) fn editable(&self) -> bool {
        !self.is_review() && self.status != TaskStatus::Running
    }

    pub(in crate::desktop) fn is_review(&self) -> bool {
        matches!(self.status, TaskStatus::Review { .. })
    }

    pub(in crate::desktop) fn is_approved(&self) -> bool {
        matches!(self.status, TaskStatus::Review { approved: true })
    }

    pub(in crate::desktop) fn summary_prompt(&self) -> String {
        match self.preset {
            PresetFlow::None => (*self.prompt).clone(),
            PresetFlow::SplitLayers { count } => {
                format!(
                    "[{}·{}] {}",
                    preset_label(self.preset),
                    count,
                    &*self.prompt
                )
            }
            other => format!("[{}] {}", preset_label(other), &*self.prompt),
        }
    }
}

pub(in crate::desktop) struct TaskRegionOutput {
    pub task_id: u64,
    pub cleanup: FlowCleanup,
    pub targeted_annotation_ids: Vec<String>,
    pub region: Option<[u32; 4]>,
    pub image: Image,
}

pub(in crate::desktop) struct InPlaceReview {
    pub before_preview: Image,
    pub clean_base: Image,
    pub stamp: DocumentStamp,
    pub evidence: Evidence,
    pub outputs: Vec<TaskRegionOutput>,
    pub composite: Image,
    pub split_ratio: f32,
}

impl InPlaceReview {
    pub(in crate::desktop) fn new(
        before_preview: Image,
        clean_base: Image,
        stamp: DocumentStamp,
        evidence: Evidence,
        outputs: Vec<TaskRegionOutput>,
        tasks: &[AiTask],
    ) -> Option<Self> {
        let composite = compose_approved_image(&clean_base, &outputs, tasks)?;
        Some(Self {
            before_preview,
            clean_base,
            stamp,
            evidence,
            outputs,
            composite,
            split_ratio: 0.5,
        })
    }

    pub(in crate::desktop) fn refresh_composite(&mut self, tasks: &[AiTask]) -> bool {
        if let Some(next) = compose_approved_image(&self.clean_base, &self.outputs, tasks) {
            self.composite = next;
            true
        } else {
            false
        }
    }
}

/// Sanitize user multiline prompt text into a valid wire prompt (`<= 4096` UTF-8 bytes,
/// collapsing newlines/tabs into single spaces and stripping control/bidi-override chars).
pub(in crate::desktop) fn sanitize_wire_prompt(raw: &str) -> Option<Zeroizing<String>> {
    let mut out = String::with_capacity(raw.len().min(4096));
    let mut prev_space = true;
    for ch in raw.chars() {
        if matches!(ch, '\r' | '\n' | '\t' | ' ') {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            continue;
        }
        if out.len() + ch.len_utf8() > 3800 {
            break;
        }
        out.push(ch);
        prev_space = false;
    }
    let trimmed = out.trim().to_owned();
    (!trimmed.is_empty()).then(|| Zeroizing::new(trimmed))
}

/// Sanitize UI display prompt (keeps comfortable Shift+Enter newlines for editing, bounded to 4096 bytes).
pub(in crate::desktop) fn sanitize_ui_prompt(raw: &str) -> Option<Zeroizing<String>> {
    let mut out = String::with_capacity(raw.len().min(4096));
    for ch in raw.chars() {
        if ch == '\r' {
            continue;
        }
        if ch != '\n'
            && ch != '\t'
            && (ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        {
            continue;
        }
        if out.len() + ch.len_utf8() > 4000 {
            break;
        }
        out.push(ch);
    }
    let trimmed = out.trim().to_owned();
    (!trimmed.is_empty()).then(|| Zeroizing::new(trimmed))
}

/// Build an OpenAI/Otter PBGRA mask (`alpha = 0` inside union of editable bounds, `alpha = 255` outside).
/// Returns `None` if the padded editable union covers the entire image (so `alpha = 255` exists too).
pub(in crate::desktop) fn build_region_mask(
    size: (u32, u32),
    regions: &[[u32; 4]],
) -> Option<Pixels> {
    if regions.is_empty() || size.0 == 0 || size.1 == 0 {
        return None;
    }
    let len = (size.0 as usize)
        .checked_mul(size.1 as usize)?
        .checked_mul(4)?;
    let (mut bytes, lease) = buffer(len).ok()?;
    bytes.fill(255);
    let pad_x = (size.0 / 32).clamp(2, 18);
    let pad_y = (size.1 / 32).clamp(2, 18);
    let mut cleared = 0usize;
    let total_px = size.0 as usize * size.1 as usize;
    for &[rx, ry, rw, rh] in regions {
        if rw == 0 || rh == 0 {
            continue;
        }
        let x0 = rx.saturating_sub(pad_x).min(size.0);
        let y0 = ry.saturating_sub(pad_y).min(size.1);
        let x1 = rx.saturating_add(rw).saturating_add(pad_x).min(size.0);
        let y1 = ry.saturating_add(rh).saturating_add(pad_y).min(size.1);
        for y in y0..y1 {
            let row_start = (y as usize * size.0 as usize) * 4;
            for x in x0..x1 {
                let idx = row_start + x as usize * 4;
                if bytes[idx + 3] != 0 {
                    bytes[idx..idx + 4].fill(0);
                    cleared += 1;
                }
            }
        }
    }
    if cleared == 0 || cleared >= total_px {
        return None;
    }
    Some(Pixels::from_reserved(bytes, lease))
}

/// Composite `original` with every `Review { approved: true }` task output.
pub(in crate::desktop) fn compose_approved_image(
    original: &Image,
    outputs: &[TaskRegionOutput],
    tasks: &[AiTask],
) -> Option<Image> {
    let (w, h) = (original.width, original.height);
    let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if original.pixels.len() != len {
        return None;
    }
    let (mut acc, lease) = buffer(len).ok()?;
    acc.copy_from_slice(&original.pixels);

    let mut applied = false;
    for entry in outputs {
        let approved = tasks
            .iter()
            .find(|t| t.id == entry.task_id)
            .is_some_and(AiTask::is_approved);
        if !approved || entry.image.width == 0 || entry.image.height == 0 {
            continue;
        }
        // Each task was generated against the same clean base. A later
        // unmasked edit must not reset earlier changes at untouched pixels.
        if (entry.image.width, entry.image.height) == (w, h) {
            if !applied && entry.region.is_none() {
                acc.copy_from_slice(&entry.image.pixels);
                applied = true;
                continue;
            }
            let [x, y, right, bottom] = entry.region.map_or([0, 0, w, h], |[x, y, rw, rh]| {
                let dx = (w / 32).clamp(2, 18);
                let dy = (h / 32).clamp(2, 18);
                [
                    x.saturating_sub(dx),
                    y.saturating_sub(dy),
                    x.saturating_add(rw).saturating_add(dx).min(w),
                    y.saturating_add(rh).saturating_add(dy).min(h),
                ]
            });
            for row in y..bottom {
                for col in x..right {
                    let i = (row as usize * w as usize + col as usize) * 4;
                    let pixel = &entry.image.pixels[i..i + 4];
                    if pixel != &original.pixels[i..i + 4] {
                        acc[i..i + 4].copy_from_slice(pixel);
                    }
                }
            }
            applied = true;
            continue;
        }
        applied = true;
        match entry.region {
            None => {
                blit_scaled(&mut acc, (w, h), &entry.image, [0, 0, w, h], 0);
            }
            Some([rx, ry, rw, rh]) => {
                let pad = 12u32;
                let x0 = rx.saturating_sub(pad).min(w);
                let y0 = ry.saturating_sub(pad).min(h);
                let x1 = rx.saturating_add(rw).saturating_add(pad).min(w);
                let y1 = ry.saturating_add(rh).saturating_add(pad).min(h);
                if x1 > x0 && y1 > y0 {
                    blit_scaled(
                        &mut acc,
                        (w, h),
                        &entry.image,
                        [x0, y0, x1 - x0, y1 - y0],
                        6,
                    );
                }
            }
        }
    }

    Some(Image {
        width: w,
        height: h,
        pixels: Pixels::from_reserved(acc, lease),
    })
}

fn blit_scaled(dst: &mut [u8], (dw, dh): (u32, u32), src: &Image, box_rc: [u32; 4], feather: u32) {
    let [bx, by, bw, bh] = box_rc;
    let (sw, sh) = (src.width, src.height);
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 || bw == 0 || bh == 0 {
        return;
    }
    for y in by..(by + bh).min(dh) {
        let sy = ((y as u64 * sh as u64) / dh as u64).min(sh.saturating_sub(1) as u64) as usize;
        let wy = edge_weight(y - by, (by + bh).saturating_sub(1 + y), feather);
        for x in bx..(bx + bw).min(dw) {
            let sx = ((x as u64 * sw as u64) / dw as u64).min(sw.saturating_sub(1) as u64) as usize;
            let wx = edge_weight(x - bx, (bx + bw).saturating_sub(1 + x), feather);
            let alpha = (wx * wy) / 255;
            let s_idx = (sy * sw as usize + sx) * 4;
            let d_idx = (y as usize * dw as usize + x as usize) * 4;
            if alpha >= 255 {
                dst[d_idx..d_idx + 4].copy_from_slice(&src.pixels[s_idx..s_idx + 4]);
            } else if alpha > 0 {
                let inv = 255 - alpha;
                for c in 0..4 {
                    dst[d_idx + c] = ((u32::from(src.pixels[s_idx + c]) * alpha
                        + u32::from(dst[d_idx + c]) * inv
                        + 127)
                        / 255) as u8;
                }
            }
        }
    }
}

fn edge_weight(dist_start: u32, dist_end: u32, feather: u32) -> u32 {
    if feather == 0 {
        return 255;
    }
    let d = dist_start.min(dist_end);
    if d >= feather {
        255
    } else {
        ((d + 1) * 255) / (feather + 1)
    }
}

pub(in crate::desktop) fn send_all_caption(queued: usize) -> String {
    if queued > 0 {
        ui_text::format1("pin-ai-send-all-count", "count", queued)
    } else {
        tr("pin-ai-send-all").to_owned()
    }
}
