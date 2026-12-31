//! Pure additive preferences for Wave 2 desktop interactions (pin edge auto-hide, clean rounded
//! window capture, temporary desktop icon hiding, and auto-redaction fill style).
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeHidePrefs {
    pub enabled: bool,
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
    pub seam_guard: bool,
}

impl Default for EdgeHidePrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            left: true,
            right: true,
            top: true,
            bottom: true,
            seam_guard: true,
        }
    }
}

crate::impl_json_object! {
    for EdgeHidePrefs (deny_unknown) {
        def "enabled" => enabled: bool,
        def "left" => left: bool,
        def "right" => right: bool,
        def "top" => top: bool,
        def "bottom" => bottom: bool,
        def "seamGuard" => seam_guard: bool,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowCaptureMode {
    #[default]
    Clean,
    Legacy,
}

crate::impl_json_enum! {
    for WindowCaptureMode {
        "clean" => Clean,
        "legacy" => Legacy,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowCapturePrefs {
    pub mode: WindowCaptureMode,
    pub soft_shadow: bool,
}

impl Default for WindowCapturePrefs {
    fn default() -> Self {
        Self {
            mode: WindowCaptureMode::Clean,
            soft_shadow: true,
        }
    }
}

crate::impl_json_object! {
    for WindowCapturePrefs (deny_unknown) {
        def "mode" => mode: WindowCaptureMode,
        def "softShadow" => soft_shadow: bool,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoRedactStyle {
    #[default]
    SolidBlack,
    AutoMatchFill,
    Mosaic,
}

crate::impl_json_enum! {
    for AutoRedactStyle {
        "solid-black" => SolidBlack,
        "auto-match-fill" => AutoMatchFill,
        "mosaic" => Mosaic,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionExtras {
    pub edge_hide: EdgeHidePrefs,
    pub window_capture: WindowCapturePrefs,
    pub hide_desktop_icons: bool,
    pub auto_copy_ocr_selection: bool,
    pub redact_style: AutoRedactStyle,
}

crate::impl_json_object! {
    for InteractionExtras (deny_unknown) {
        def "edgeHide" => edge_hide: EdgeHidePrefs,
        def "windowCapture" => window_capture: WindowCapturePrefs,
        def "hideDesktopIcons" => hide_desktop_icons: bool,
        def "autoCopyOcrSelection" => auto_copy_ocr_selection: bool,
        def "redactStyle" => redact_style: AutoRedactStyle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_fill_absent_fields_and_round_trip() {
        let empty: InteractionExtras = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, InteractionExtras::default());
        assert!(empty.edge_hide.enabled && empty.edge_hide.seam_guard);
        assert_eq!(empty.window_capture.mode, WindowCaptureMode::Clean);
        assert!(empty.window_capture.soft_shadow);
        assert!(!empty.hide_desktop_icons);
        assert!(!empty.auto_copy_ocr_selection);
        assert_eq!(empty.redact_style, AutoRedactStyle::SolidBlack);

        let custom = InteractionExtras {
            edge_hide: EdgeHidePrefs {
                enabled: false,
                left: true,
                right: false,
                top: true,
                bottom: false,
                seam_guard: false,
            },
            window_capture: WindowCapturePrefs {
                mode: WindowCaptureMode::Legacy,
                soft_shadow: false,
            },
            hide_desktop_icons: true,
            auto_copy_ocr_selection: true,
            redact_style: AutoRedactStyle::AutoMatchFill,
        };
        let json = serde_json::to_string(&custom).unwrap();
        let decoded: InteractionExtras = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, custom);
    }

    #[test]
    fn rejects_unknown_keys_and_invalid_enum_variants() {
        assert!(serde_json::from_str::<InteractionExtras>(r#"{"unknown":1}"#).is_err());
        assert!(serde_json::from_str::<InteractionExtras>(r#"{"redactStyle":"blur"}"#).is_err());
        assert!(
            serde_json::from_str::<InteractionExtras>(r#"{"windowCapture":{"mode":"raw"}}"#)
                .is_err()
        );
    }
}
