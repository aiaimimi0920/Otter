//! Mainline window-restore metadata; validate candidates only, without monitor access or HWND creation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
otter_core::impl_json_object! {
    for Rect (allow_unknown) {
        req "x" => x: f64,
        req "y" => y: f64,
        req "w" => w: f64,
        req "h" => h: f64,
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offset {
    pub x: f64,
    pub y: f64,
}
otter_core::impl_json_object! {
    for Offset (allow_unknown) {
        req "x" => x: f64,
        req "y" => y: f64,
    }
}
impl Offset {
    fn valid(self) -> bool {
        [self.x, self.y]
            .iter()
            .all(|value| value.is_finite() && value.abs() <= i32::MAX as f64)
    }
}
impl Rect {
    pub fn valid(&self) -> bool {
        [self.x, self.y, self.w, self.h]
            .iter()
            .all(|value| value.is_finite())
            && self.w > 0.0
            && self.h > 0.0
            && [self.x, self.y, self.x + self.w, self.y + self.h]
                .iter()
                .all(|value| *value >= i32::MIN as f64 && *value <= i32::MAX as f64)
            && self.w <= i32::MAX as f64
            && self.h <= i32::MAX as f64
    }
}
#[derive(Debug, Clone)]
pub struct Window<'a> {
    pub id: String,
    pub group_id: Option<String>,
    pub node_type: Option<String>,
    pub art_id: Option<String>,
    pub otter_native_local_art: bool,
    pub otter_native_local_art_ports: Option<&'a serde_json::value::RawValue>,
    pub port_visibility: Option<&'a serde_json::value::RawValue>,
    pub hide_collapsed_endpoints: Option<bool>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub minified: Option<bool>,
    pub saved_rect: Option<Rect>,
    pub crop_offset: Option<Offset>,
    pub opacity_normal: Option<f64>,
    pub pin_locked: bool,
    pub opacity_mini: Option<f64>,
    pub src: Option<std::borrow::Cow<'a, str>>,
    pub preview_src: Option<std::borrow::Cow<'a, str>>,
    pub rasterized_annotation_layer_src: Option<std::borrow::Cow<'a, str>>,
    pub file_path: Option<std::borrow::Cow<'a, str>>,
    pub params: Option<&'a serde_json::value::RawValue>,
    pub outputs: Option<&'a serde_json::value::RawValue>,
    pub execution_config: Option<&'a serde_json::value::RawValue>,
    pub image_edit_state: Option<&'a serde_json::value::RawValue>,
    pub sticker_edit_propagation: Option<&'a serde_json::value::RawValue>,
    pub extension_state: Option<&'a serde_json::value::RawValue>,
    pub translation_user_edits: Option<&'a serde_json::value::RawValue>,
    pub ocr_result: Option<&'a serde_json::value::RawValue>,
    pub translation_result: Option<&'a serde_json::value::RawValue>,
    pub annotation_state: Option<&'a serde_json::value::RawValue>,
    pub otter_native_projection_edit: Option<&'a serde_json::value::RawValue>,
    pub(crate) otter_native_pin_layers: Option<crate::session_document::pin_layers::Manifest>,
    pub capture_meta: Option<&'a serde_json::value::RawValue>,
    pub otter_native_capture_original_src: Option<std::borrow::Cow<'a, str>>,
}
pub(crate) struct OptionalTextSeed<'a>(core::marker::PhantomData<&'a ()>);
impl<'a> OptionalTextSeed<'a> {
    pub(crate) const fn new() -> Self {
        Self(core::marker::PhantomData)
    }
}
impl<'de: 'a, 'a> serde::de::DeserializeSeed<'de> for OptionalTextSeed<'a> {
    type Value = Option<std::borrow::Cow<'a, str>>;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        crate::session_assets::optional_text(d)
    }
}
// Missing fields support legacy ordinary workspaces; explicit null still reaches record validation rather than silently dropping collaboration identity.
otter_core::impl_json_object! {
    for Window<'a> (allow_unknown) {
        req "id" => id: String,
        def "groupId" => group_id: Option<String>,
        def "type" => node_type: Option<String>,
        def "artId" => art_id: Option<String>,
        def "otterNativeLocalArt" => otter_native_local_art: bool,
        def "otterNativeLocalArtPorts" => otter_native_local_art_ports: Option<&'a serde_json::value::RawValue>,
        def "portVisibility" => port_visibility: Option<&'a serde_json::value::RawValue> [seed otter_core::json_obj::SomeValue::<&'a serde_json::value::RawValue>::new()],
        def "hideCollapsedEndpoints" => hide_collapsed_endpoints: Option<bool>,
        req "x" => x: f64,
        req "y" => y: f64,
        req "w" => w: f64,
        req "h" => h: f64,
        def "minified" => minified: Option<bool>,
        def "savedRect" => saved_rect: Option<Rect>,
        def "cropOffset" => crop_offset: Option<Offset>,
        def "opacityNormal" => opacity_normal: Option<f64>,
        def "pinLocked" => pin_locked: bool,
        def "opacityMini" => opacity_mini: Option<f64>,
        def "src" => src: Option<std::borrow::Cow<'a, str>> [seed OptionalTextSeed::new()],
        def "previewSrc" => preview_src: Option<std::borrow::Cow<'a, str>> [seed OptionalTextSeed::new()],
        def "rasterizedAnnotationLayerSrc" => rasterized_annotation_layer_src: Option<std::borrow::Cow<'a, str>> [seed OptionalTextSeed::new()],
        def "filePath" => file_path: Option<std::borrow::Cow<'a, str>> [seed OptionalTextSeed::new()],
        def "params" => params: Option<&'a serde_json::value::RawValue>,
        def "outputs" => outputs: Option<&'a serde_json::value::RawValue>,
        def "executionConfig" => execution_config: Option<&'a serde_json::value::RawValue>,
        def "imageEditState" => image_edit_state: Option<&'a serde_json::value::RawValue>,
        def "stickerEditPropagation" => sticker_edit_propagation: Option<&'a serde_json::value::RawValue>,
        def "extensionState" => extension_state: Option<&'a serde_json::value::RawValue> [seed otter_core::json_obj::SomeValue::<&'a serde_json::value::RawValue>::new()],
        def "translationUserEdits" => translation_user_edits: Option<&'a serde_json::value::RawValue>,
        def "ocrResult" => ocr_result: Option<&'a serde_json::value::RawValue>,
        def "translationResult" => translation_result: Option<&'a serde_json::value::RawValue>,
        def "annotationState" => annotation_state: Option<&'a serde_json::value::RawValue>,
        def "otterNativeProjectionEdit" => otter_native_projection_edit: Option<&'a serde_json::value::RawValue> [seed otter_core::json_obj::SomeValue::<&'a serde_json::value::RawValue>::new()],
        def "otterNativePinLayers" => otter_native_pin_layers: Option<crate::session_document::pin_layers::Manifest> [with crate::session_document::pin_layers::present],
        def "captureMeta" => capture_meta: Option<&'a serde_json::value::RawValue>,
        def "otterNativeCaptureOriginalSrc" => otter_native_capture_original_src: Option<std::borrow::Cow<'a, str>> [seed OptionalTextSeed::new()],
    }
}
impl Window<'_> {
    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
        }
    }
    pub fn is_art(&self) -> bool {
        self.node_type.as_deref() == Some("art")
    }
    pub fn is_minified(&self) -> bool {
        self.minified.unwrap_or(false)
    }
    pub fn opacity(&self, minified: bool) -> f64 {
        if minified {
            self.opacity_mini.unwrap_or(0.9)
        } else {
            self.opacity_normal.unwrap_or(1.0)
        }
    }
    pub fn valid(&self) -> bool {
        if !self.rect().valid() {
            return false;
        }
        let Ok(capture) = self.capture_metadata() else {
            return false;
        };
        self.otter_native_capture_original_src
            .as_deref()
            .is_none_or(|source| {
                source.len() <= crate::session_document::MAX_SESSION_BYTES
                    && source.starts_with("data:image/png;base64,")
                    && capture.as_ref().is_some_and(|metadata| {
                        metadata.dynamic_range == Some(crate::session_capture::Range::Hdr)
                    })
            })
            && self.saved_rect.is_none_or(|rect| rect.valid())
            && self.crop_offset.is_none_or(Offset::valid)
            && self.expanded_rect().is_some()
            && [self.opacity(false), self.opacity(true)]
                .iter()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
            && self
                .art_id
                .as_ref()
                .is_none_or(|id| id.len() <= 256 && !id.chars().any(char::is_control))
            && self
                .node_type
                .as_ref()
                .is_none_or(|kind| kind.len() <= 256 && !kind.chars().any(char::is_control))
    }
    /// Parse source metadata only; grant no filePath, resource-loading, or HDR-original export authority.
    pub fn capture_metadata(
        &self,
    ) -> Result<Option<crate::session_capture::Metadata<'_>>, crate::session_capture::Error> {
        self.capture_meta
            .map(|value| crate::session_capture::decode(value.get()))
            .transpose()
    }
    /// Match mainline computeRestoredMinifiedStickerWindow; moved minimized windows retain their current position.
    /// Without savedRect, preserve the current frame rather than guessing expanded size; never automatically move HWNDs during reads.
    pub fn expanded_rect(&self) -> Option<Rect> {
        expanded_rect(
            self.rect(),
            self.is_minified(),
            self.saved_rect,
            self.crop_offset,
        )
    }
}
pub fn expanded_rect(
    current: Rect,
    minified: bool,
    saved: Option<Rect>,
    offset: Option<Offset>,
) -> Option<Rect> {
    let result = if minified {
        saved
            .map(|saved| match offset {
                Some(offset) => Rect {
                    x: current.x - offset.x,
                    y: current.y - offset.y,
                    ..saved
                },
                None => saved,
            })
            .unwrap_or(current)
    } else {
        current
    };
    result.valid().then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window() -> Window<'static> {
        serde_json::from_str(r#"{"id":"s","x":-1920.5,"y":-100.25,"w":800.5,"h":600.25}"#).unwrap()
    }
    #[test]
    fn missing_defaults_and_explicit_zero_match_main_mapping() {
        let mut value = window();
        assert!(value.valid());
        assert!(!value.is_art() && !value.is_minified());
        assert_eq!((value.opacity(false), value.opacity(true)), (1.0, 0.9));
        value.opacity_normal = Some(0.0);
        value.opacity_mini = Some(0.0);
        assert!(value.valid());
        assert_eq!((value.opacity(false), value.opacity(true)), (0.0, 0.0));
        value.node_type = Some("art".into());
        value.minified = Some(true);
        assert!(value.is_art() && value.is_minified());
        value.saved_rect = Some(value.rect());
        assert!(value.valid());
    }
    #[test]
    fn inline_original_requires_valid_hdr_metadata_but_metadata_alone_is_allowed() {
        for (metadata, inline, expected) in [
            ("", false, true),
            ("", true, false),
            (
                r#", "captureMeta":{"dynamicRange":"hdr","bitDepth":16}"#,
                true,
                true,
            ),
            (
                r#", "captureMeta":{"dynamicRange":"sdr","bitDepth":8}"#,
                true,
                false,
            ),
            (
                r#", "captureMeta":{"dynamicRange":"sdr","bitDepth":8}"#,
                false,
                true,
            ),
            (
                r#", "captureMeta":{"dynamicRange":"hdr","bitDepth":8}"#,
                false,
                false,
            ),
        ] {
            let original = if inline {
                r#", "otterNativeCaptureOriginalSrc":"data:image/png;base64,AA==""#
            } else {
                ""
            };
            let raw = format!(r#"{{"id":"s","x":0,"y":0,"w":1,"h":1{metadata}{original}}}"#);
            let parsed: Window<'_> = serde_json::from_str(&raw).unwrap();
            assert_eq!(parsed.valid(), expected, "{raw}");
        }
    }
    #[test]
    fn invalid_geometry_and_opacity_are_rejected_before_hwnd_conversion() {
        for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0, i32::MAX as f64 + 1.0] {
            let mut value = window();
            value.w = bad;
            assert!(!value.valid());
        }
        let mut value = window();
        value.x = i32::MAX as f64;
        assert!(!value.valid());
        for bad in [-0.1, 1.1, f64::NAN] {
            let mut value = window();
            value.opacity_mini = Some(bad);
            assert!(!value.valid());
        }
    }
    #[test]
    fn moved_minified_window_expands_relative_to_current_position() {
        let json = r#"{"id":"s","x":-800,"y":50,"w":100,"h":100,"minified":true,
            "savedRect":{"x":-1200,"y":-200,"w":800,"h":600},"cropOffset":{"x":150,"y":75}}"#;
        let mut value: Window<'_> = serde_json::from_str(json).unwrap();
        assert!(value.valid());
        assert_eq!(
            value.expanded_rect(),
            Some(Rect {
                x: -950.0,
                y: -25.0,
                w: 800.0,
                h: 600.0
            })
        );
        value.crop_offset = None;
        assert_eq!(value.expanded_rect(), value.saved_rect);
        value.minified = Some(false);
        assert_eq!(value.expanded_rect(), Some(value.rect()));
        value.minified = Some(true);
        value.saved_rect = None;
        assert_eq!(value.expanded_rect(), Some(value.rect()));
    }
    #[test]
    fn minified_offset_does_not_overflow_native_window_coordinates() {
        let mut value = window();
        value.minified = Some(true);
        value.saved_rect = Some(value.rect());
        value.crop_offset = Some(Offset {
            x: i32::MAX as f64,
            y: 0.0,
        });
        assert!(!value.valid());
        value.crop_offset = Some(Offset {
            x: f64::NAN,
            y: 0.0,
        });
        assert!(!value.valid());
        value.crop_offset = Some(Offset { x: -25.0, y: -10.0 });
        assert!(value.valid());
    }
}
