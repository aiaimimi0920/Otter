//! Frozen, transport-independent scene data. Only visible non-private IDs can be consumed.
use crate::ai_flow_contract::PresetFlow;
use serde::Serialize;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BasePlane {
    #[default]
    Clean,
    Composited,
}
otter_core::impl_json_enum! {
    for BasePlane {
        "clean" => Clean,
        "composited" => Composited,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct FlowCleanup {
    pub consume_annotation_ids: Vec<String>,
    pub consume_translation_overlay: bool,
    pub region_clipped: bool,
}
otter_core::impl_json_object! {
    for FlowCleanup (allow_unknown) {
        req "consume_annotation_ids" => consume_annotation_ids: Vec<String>,
        req "consume_translation_overlay" => consume_translation_overlay: bool,
        req "region_clipped" => region_clipped: bool,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ControlCategory {
    RoiShape,
    Spotlight,
    Highlighter,
    Pointer,
    Trajectory,
    FreehandBrush,
    TextNote,
    SerialBadge,
    Magnifier,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SceneControlSpec {
    pub annotation_id: String,
    pub tool: String,
    pub category: ControlCategory,
    pub targeted: bool,
    pub color_hex: String,
    pub filled: bool,
    pub has_arrow: bool,
    pub bounds: [u32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<[[i32; 2]; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial_number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pointer_tip: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnifier_zoom_pct: Option<u16>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct TranslationBlockSpec {
    pub index: usize,
    pub rect: [u32; 4],
    pub source_text: String,
    pub translated_text: String,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct TranslationManifest {
    pub mode: String,
    pub blocks: Vec<TranslationBlockSpec>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct SceneManifest {
    pub canvas_size: (u32, u32),
    pub controls: Vec<SceneControlSpec>,
    pub translation: Option<TranslationManifest>,
    pub baked_redaction_count: usize,
}

impl SceneManifest {
    pub fn sanitize_consumed_ids(&self, raw: &[String]) -> Vec<String> {
        let mut allowed: HashSet<_> = self
            .controls
            .iter()
            .map(|c| c.annotation_id.as_str())
            .collect();
        raw.iter()
            .filter(|id| allowed.remove(id.as_str()))
            .cloned()
            .collect()
    }
    pub fn has_overlay_differences(&self) -> bool {
        !self.controls.is_empty() || self.translation.is_some()
    }
    pub fn with_targeted_ids(&self, ids: &[String]) -> Self {
        let mut scene = self.clone();
        let wanted: HashSet<_> = ids.iter().collect();
        for c in &mut scene.controls {
            c.targeted = wanted.contains(&c.annotation_id);
        }
        scene
    }
    pub fn targeted_are_pure_closed_roi(&self) -> bool {
        use ControlCategory::*;
        let mut selected = self.controls.iter().filter(|c| c.targeted).peekable();
        selected.peek().is_some()
            && selected.all(|c| matches!(c.category, RoiShape | Spotlight | Highlighter))
    }
    /// Composited artwork replaces its editable original. Whole-pin means every visible control.
    pub fn baked_ids(&self) -> impl Iterator<Item = String> + '_ {
        let whole = !self.controls.iter().any(|c| c.targeted);
        self.controls
            .iter()
            .filter(move |c| whole || c.targeted)
            .map(|c| c.annotation_id.clone())
    }
    pub fn direct_fallback(
        &self,
        preset: PresetFlow,
        candidate: bool,
    ) -> (BasePlane, bool, bool, FlowCleanup) {
        use ControlCategory::*;
        use PresetFlow::*;
        let mut cleanup = FlowCleanup::default();
        if self.translation.is_some() && matches!(preset, SplitLayers { .. } | ExtractAndFill) {
            cleanup.consume_translation_overlay = true;
            return (BasePlane::Clean, true, false, cleanup);
        }
        let targeted = self.controls.iter().any(|c| c.targeted);
        let artwork = self
            .controls
            .iter()
            .any(|c| c.targeted && matches!(c.category, FreehandBrush | TextNote));
        cleanup.consume_annotation_ids = self.baked_ids().collect();
        if !targeted && self.has_overlay_differences() {
            cleanup.consume_translation_overlay = self.translation.is_some();
            return (BasePlane::Composited, false, false, cleanup);
        }
        if artwork && preset != MaskRedraw {
            return (BasePlane::Composited, false, false, cleanup);
        }
        let masked = candidate
            && (preset == MaskRedraw || (preset == None && self.targeted_are_pure_closed_roi()));
        cleanup.region_clipped = masked;
        (BasePlane::Clean, targeted, masked, cleanup)
    }
}
