//! Pure additive preferences for Wave 3 (Quick Access, Auto-Zoom Recording, and Long Capture).
use serde::Serialize;

pub const MIN_MAX_COUNT: u8 = 1;
pub const DEFAULT_MAX_COUNT: u8 = 5;
pub const MAX_MAX_COUNT: u8 = 20;
pub const MAX_VIDEO_BEAUTIFY_PRESETS: u8 = 6;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AfterCaptureAction {
    #[default]
    PinInPlace,
    QuickAccess,
}

crate::impl_json_enum! {
    for AfterCaptureAction {
        "pin-in-place" => PinInPlace,
        "quick-access" => QuickAccess,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoFoldTimeout {
    #[serde(rename = "5s")]
    Seconds5,
    #[default]
    #[serde(rename = "8s")]
    Seconds8,
    #[serde(rename = "15s")]
    Seconds15,
    Never,
}

impl AutoFoldTimeout {
    pub const ALL: [Self; 4] = [Self::Seconds5, Self::Seconds8, Self::Seconds15, Self::Never];

    pub fn duration_ms(self) -> Option<u64> {
        match self {
            Self::Seconds5 => Some(5_000),
            Self::Seconds8 => Some(8_000),
            Self::Seconds15 => Some(15_000),
            Self::Never => None,
        }
    }
}

// Accept the spellings written by early internal builds, but only write the canonical ones.
crate::impl_json_enum! {
    for AutoFoldTimeout {
        "5s" | "seconds5" => Seconds5,
        "8s" | "seconds8" => Seconds8,
        "15s" | "seconds15" => Seconds15,
        "never" => Never,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DockCorner {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
    TopCenter,
}
crate::impl_json_enum! {
    for DockCorner { "bottomRight" => BottomRight, "bottomLeft" => BottomLeft, "topRight" => TopRight, "topLeft" => TopLeft, "topCenter" => TopCenter }
}
impl DockCorner {
    pub const ALL: [Self; 5] = [
        Self::BottomRight,
        Self::BottomLeft,
        Self::TopRight,
        Self::TopLeft,
        Self::TopCenter,
    ];
    pub fn left(self) -> bool {
        matches!(self, Self::BottomLeft | Self::TopLeft)
    }
    pub fn top(self) -> bool {
        matches!(self, Self::TopRight | Self::TopLeft | Self::TopCenter)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickAccessPrefs {
    pub corner: DockCorner,
    pub after_capture: AfterCaptureAction,
    pub max_count: u8,
    pub auto_fold: AutoFoldTimeout,
    pub hover_expand: bool,
    pub mirror_captures: bool,
    pub collect_clipboard: bool,
}

impl Default for QuickAccessPrefs {
    fn default() -> Self {
        Self {
            after_capture: AfterCaptureAction::PinInPlace,
            corner: DockCorner::default(),
            max_count: DEFAULT_MAX_COUNT,
            auto_fold: AutoFoldTimeout::Seconds8,
            hover_expand: true,
            mirror_captures: false,
            collect_clipboard: false,
        }
    }
}

impl QuickAccessPrefs {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(MIN_MAX_COUNT..=MAX_MAX_COUNT).contains(&self.max_count) {
            return Err("quick_access_max_count_out_of_range");
        }
        Ok(())
    }
}

crate::impl_json_object! {
    for QuickAccessPrefs (deny_unknown) {
        def "corner" => corner: DockCorner,
        def "afterCapture" => after_capture: AfterCaptureAction,
        def "maxCount" => max_count: u8 [default DEFAULT_MAX_COUNT],
        def "autoFold" => auto_fold: AutoFoldTimeout,
        def "hoverExpand" => hover_expand: bool [default true],
        def "mirrorCaptures" => mirror_captures: bool,
        def "collectClipboard" => collect_clipboard: bool,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum VideoAspectRatio {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "16:9")]
    Ratio16x9,
    #[serde(rename = "4:3")]
    Ratio4x3,
    #[serde(rename = "1:1")]
    Ratio1x1,
    #[serde(rename = "9:16")]
    Ratio9x16,
}

impl VideoAspectRatio {
    pub const ALL: [Self; 5] = [
        Self::Original,
        Self::Ratio16x9,
        Self::Ratio4x3,
        Self::Ratio1x1,
        Self::Ratio9x16,
    ];

    pub fn ratio(self) -> Option<(u32, u32)> {
        match self {
            Self::Original => None,
            Self::Ratio16x9 => Some((16, 9)),
            Self::Ratio4x3 => Some((4, 3)),
            Self::Ratio1x1 => Some((1, 1)),
            Self::Ratio9x16 => Some((9, 16)),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Original => "Orig",
            Self::Ratio16x9 => "16:9",
            Self::Ratio4x3 => "4:3",
            Self::Ratio1x1 => "1:1",
            Self::Ratio9x16 => "9:16",
        }
    }
}

crate::impl_json_enum! {
    for VideoAspectRatio {
        "original" => Original,
        "16:9" => Ratio16x9,
        "4:3" => Ratio4x3,
        "1:1" => Ratio1x1,
        "9:16" => Ratio9x16,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum ZoomScalePreset {
    #[serde(rename = "1.5")]
    X15,
    #[default]
    #[serde(rename = "1.8")]
    X18,
    #[serde(rename = "2.2")]
    X22,
    #[serde(rename = "2.5")]
    X25,
}

impl ZoomScalePreset {
    pub const ALL: [Self; 4] = [Self::X15, Self::X18, Self::X22, Self::X25];

    pub fn as_f32(self) -> f32 {
        match self {
            Self::X15 => 1.5,
            Self::X18 => 1.8,
            Self::X22 => 2.2,
            Self::X25 => 2.5,
        }
    }

    pub fn from_f32(scale: f32) -> Self {
        if scale < 1.65 {
            Self::X15
        } else if scale < 2.0 {
            Self::X18
        } else if scale < 2.35 {
            Self::X22
        } else {
            Self::X25
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X15 => "1.5×",
            Self::X18 => "1.8×",
            Self::X22 => "2.2×",
            Self::X25 => "2.5×",
        }
    }
}

crate::impl_json_enum! {
    for ZoomScalePreset {
        "1.5" => X15,
        "1.8" => X18,
        "2.2" => X22,
        "2.5" => X25,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoZoomPrefs {
    pub enabled: bool,
    pub smooth_cursor: bool,
    pub default_scale: ZoomScalePreset,
    pub beautify_enabled: bool,
    pub beautify_preset: u8,
    pub aspect_ratio: VideoAspectRatio,
}

impl Default for AutoZoomPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            smooth_cursor: true,
            default_scale: ZoomScalePreset::X18,
            beautify_enabled: false,
            beautify_preset: 0,
            aspect_ratio: VideoAspectRatio::Original,
        }
    }
}

impl AutoZoomPrefs {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.beautify_preset >= MAX_VIDEO_BEAUTIFY_PRESETS {
            return Err("auto_zoom_beautify_preset_out_of_range");
        }
        Ok(())
    }
}

crate::impl_json_object! {
    for AutoZoomPrefs (deny_unknown) {
        def "enabled" => enabled: bool [default false],
        def "smoothCursor" => smooth_cursor: bool [default true],
        def "defaultScale" => default_scale: ZoomScalePreset,
        def "beautifyEnabled" => beautify_enabled: bool [default false],
        def "beautifyPreset" => beautify_preset: u8 [default 0],
        def "aspectRatio" => aspect_ratio: VideoAspectRatio,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum LongCaptureMode {
    #[default]
    #[serde(rename = "1d")]
    Auto1D,
    #[serde(rename = "2d")]
    Panoramic2D,
}

crate::impl_json_enum! {
    for LongCaptureMode {
        "1d" => Auto1D,
        "2d" => Panoramic2D,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PanoramicCropMode {
    #[default]
    MaxCompleteRect,
    FullEnvelopeTransparent,
    FullEnvelopeBackgroundFill,
}

impl PanoramicCropMode {
    pub fn next(self) -> Self {
        match self {
            Self::MaxCompleteRect => Self::FullEnvelopeTransparent,
            Self::FullEnvelopeTransparent => Self::FullEnvelopeBackgroundFill,
            Self::FullEnvelopeBackgroundFill => Self::MaxCompleteRect,
        }
    }
}

crate::impl_json_enum! {
    for PanoramicCropMode {
        "max-complete-rect" => MaxCompleteRect,
        "full-envelope-transparent" => FullEnvelopeTransparent,
        "full-envelope-background-fill" => FullEnvelopeBackgroundFill,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LongCapturePrefs {
    pub last_mode: LongCaptureMode,
    pub sticky_filter: bool,
    pub crop_mode: PanoramicCropMode,
    pub trim_auto_snap: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DelayCaptureMode {
    #[default]
    DelayThenFreeze,
    RegionFirst,
}
crate::impl_json_enum! {
    for DelayCaptureMode { "delay-then-freeze" => DelayThenFreeze, "region-first" => RegionFirst }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct DelayCapturePrefs {
    pub mode: DelayCaptureMode,
    pub seconds: u32,
}
impl Default for DelayCapturePrefs {
    fn default() -> Self {
        Self {
            mode: Default::default(),
            seconds: 3,
        }
    }
}
impl DelayCapturePrefs {
    pub fn validate(&self) -> Result<(), &'static str> {
        (1..=99)
            .contains(&self.seconds)
            .then_some(())
            .ok_or("invalid_delay_seconds")
    }
}
crate::impl_json_object! {
    for DelayCapturePrefs (deny_unknown) {
        def "mode" => mode: DelayCaptureMode,
        def "seconds" => seconds: u32 [default 3],
    }
}

impl Default for LongCapturePrefs {
    fn default() -> Self {
        Self {
            last_mode: LongCaptureMode::Auto1D,
            sticky_filter: true,
            crop_mode: PanoramicCropMode::MaxCompleteRect,
            trim_auto_snap: true,
        }
    }
}

impl LongCapturePrefs {
    pub fn validate(&self) -> Result<(), &'static str> {
        Ok(())
    }
}

crate::impl_json_object! {
    for LongCapturePrefs (deny_unknown) {
        def "lastMode" => last_mode: LongCaptureMode,
        def "stickyFilter" => sticky_filter: bool [default true],
        def "cropMode" => crop_mode: PanoramicCropMode,
        def "trimAutoSnap" => trim_auto_snap: bool [default true],
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepCropMode {
    #[default]
    Focus,
    Full,
}

impl StepCropMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Focus => Self::Full,
            Self::Full => Self::Focus,
        }
    }
}

crate::impl_json_enum! {
    for StepCropMode {
        "focus" => Focus,
        "full" => Full,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepCaptureScope {
    #[default]
    Window,
    Region,
}

impl StepCaptureScope {
    pub fn toggle(self) -> Self {
        match self {
            Self::Window => Self::Region,
            Self::Region => Self::Window,
        }
    }
}

crate::impl_json_enum! {
    for StepCaptureScope {
        "window" => Window,
        "region" => Region,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepCapturePrefs {
    pub scope: StepCaptureScope,
    pub crop_mode: StepCropMode,
}

impl StepCapturePrefs {
    pub fn validate(&self) -> Result<(), &'static str> {
        Ok(())
    }
}

crate::impl_json_object! {
    for StepCapturePrefs (deny_unknown) {
        def "scope" => scope: StepCaptureScope,
        def "cropMode" => crop_mode: StepCropMode,
    }
}

#[path = "wave3_prefs_w36.rs"]
mod w36;
pub use w36::*;

#[cfg(test)]
#[path = "wave3_prefs_tests.rs"]
mod tests;
