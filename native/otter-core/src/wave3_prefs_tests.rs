//! Unit tests for Wave 3 additive preference models.
use super::*;

#[test]
fn defaults_fill_absent_fields_and_round_trip() {
    let empty: QuickAccessPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, QuickAccessPrefs::default());
    assert_eq!(empty.after_capture, AfterCaptureAction::PinInPlace);
    assert_eq!(empty.max_count, 5);
    assert!(empty.hover_expand && !empty.mirror_captures && !empty.collect_clipboard);
    assert_eq!(empty.auto_fold, AutoFoldTimeout::Seconds8);
    assert_eq!(empty.auto_fold.duration_ms(), Some(8_000));
    assert!(empty.validate().is_ok());

    for (value, canonical, legacy) in [
        (AutoFoldTimeout::Seconds5, "5s", "seconds5"),
        (AutoFoldTimeout::Seconds8, "8s", "seconds8"),
        (AutoFoldTimeout::Seconds15, "15s", "seconds15"),
        (AutoFoldTimeout::Never, "never", "never"),
    ] {
        let prefs = QuickAccessPrefs {
            auto_fold: value,
            ..empty
        };
        let saved = serde_json::to_value(prefs).unwrap();
        assert_eq!(saved["autoFold"], canonical, "{value:?}");
        assert_eq!(
            serde_json::from_value::<QuickAccessPrefs>(saved).unwrap(),
            prefs
        );
        let old = serde_json::json!({"autoFold": legacy});
        assert_eq!(
            serde_json::from_value::<QuickAccessPrefs>(old).unwrap(),
            prefs
        );
    }

    let custom = QuickAccessPrefs {
        corner: DockCorner::TopLeft,
        after_capture: AfterCaptureAction::QuickAccess,
        max_count: 12,
        auto_fold: AutoFoldTimeout::Never,
        hover_expand: false,
        mirror_captures: true,
        collect_clipboard: true,
    };
    let json = serde_json::to_string(&custom).unwrap();
    let decoded: QuickAccessPrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, custom);
    assert_eq!(decoded.auto_fold.duration_ms(), None);
    assert!(decoded.validate().is_ok());
}

#[test]
fn rejects_unknown_keys_invalid_enums_and_out_of_range_max_count() {
    assert!(serde_json::from_str::<QuickAccessPrefs>(r#"{"extra":true}"#).is_err());
    assert!(serde_json::from_str::<QuickAccessPrefs>(r#"{"afterCapture":"save"}"#).is_err());
    assert!(serde_json::from_str::<QuickAccessPrefs>(r#"{"autoFold":"10s"}"#).is_err());
    for bad in [0u8, 21, u8::MAX] {
        let prefs = QuickAccessPrefs {
            max_count: bad,
            ..Default::default()
        };
        assert!(prefs.validate().is_err(), "expected error for {bad}");
    }
    for good in [MIN_MAX_COUNT, DEFAULT_MAX_COUNT, MAX_MAX_COUNT] {
        let prefs = QuickAccessPrefs {
            max_count: good,
            ..Default::default()
        };
        assert!(prefs.validate().is_ok(), "expected ok for {good}");
    }
}

#[test]
fn auto_zoom_prefs_defaults_round_trip_and_bounds() {
    let empty: AutoZoomPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, AutoZoomPrefs::default());
    assert!(!empty.enabled);
    assert!(empty.smooth_cursor);
    assert_eq!(empty.default_scale, ZoomScalePreset::X18);
    assert!(!empty.beautify_enabled);
    assert_eq!(empty.beautify_preset, 0);
    assert_eq!(empty.aspect_ratio, VideoAspectRatio::Original);
    assert!(empty.validate().is_ok());

    let custom = AutoZoomPrefs {
        enabled: true,
        smooth_cursor: false,
        default_scale: ZoomScalePreset::X25,
        beautify_enabled: true,
        beautify_preset: 5,
        aspect_ratio: VideoAspectRatio::Ratio16x9,
    };
    let json = serde_json::to_string(&custom).unwrap();
    let decoded: AutoZoomPrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, custom);
    assert!(decoded.validate().is_ok());
    assert!(serde_json::from_str::<AutoZoomPrefs>(r#"{"unknown":1}"#).is_err());
    assert!(serde_json::from_str::<AutoZoomPrefs>(r#"{"defaultScale":"3.0"}"#).is_err());
    assert!(serde_json::from_str::<AutoZoomPrefs>(r#"{"aspectRatio":"21:9"}"#).is_err());
    assert!(AutoZoomPrefs {
        beautify_preset: 6,
        ..Default::default()
    }
    .validate()
    .is_err());
}

#[test]
fn long_capture_prefs_defaults_crop_cycle_and_round_trip() {
    let empty: LongCapturePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, LongCapturePrefs::default());
    assert_eq!(empty.last_mode, LongCaptureMode::Auto1D);
    assert!(empty.sticky_filter && empty.trim_auto_snap);
    let legacy: LongCapturePrefs =
        serde_json::from_str(r#"{"lastMode":"2d","stickyFilter":false}"#).unwrap();
    assert!(legacy.trim_auto_snap && !legacy.sticky_filter);
    assert_eq!(empty.crop_mode, PanoramicCropMode::MaxCompleteRect);

    let c1 = PanoramicCropMode::MaxCompleteRect.next();
    let c2 = c1.next();
    let c3 = c2.next();
    assert_eq!(c1, PanoramicCropMode::FullEnvelopeTransparent);
    assert_eq!(c2, PanoramicCropMode::FullEnvelopeBackgroundFill);
    assert_eq!(c3, PanoramicCropMode::MaxCompleteRect);

    let custom = LongCapturePrefs {
        last_mode: LongCaptureMode::Panoramic2D,
        sticky_filter: false,
        trim_auto_snap: false,
        crop_mode: PanoramicCropMode::FullEnvelopeBackgroundFill,
    };
    let json = serde_json::to_string(&custom).unwrap();
    let decoded: LongCapturePrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, custom);
    assert!(serde_json::from_str::<LongCapturePrefs>(r#"{"lastMode":"3d"}"#).is_err());
    assert!(serde_json::from_str::<LongCapturePrefs>(r#"{"extra":false}"#).is_err());
}

#[test]
fn step_capture_prefs_defaults_toggle_and_round_trip() {
    let empty: StepCapturePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, StepCapturePrefs::default());
    assert_eq!(empty.scope, StepCaptureScope::Window);
    assert_eq!(empty.crop_mode, StepCropMode::Focus);
    assert_eq!(empty.scope.toggle(), StepCaptureScope::Region);
    assert_eq!(empty.crop_mode.toggle(), StepCropMode::Full);

    let custom = StepCapturePrefs {
        scope: StepCaptureScope::Region,
        crop_mode: StepCropMode::Full,
    };
    let json = serde_json::to_string(&custom).unwrap();
    let decoded: StepCapturePrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, custom);
    assert!(serde_json::from_str::<StepCapturePrefs>(r#"{"scope":"all"}"#).is_err());
    assert!(serde_json::from_str::<StepCapturePrefs>(r#"{"extra":1}"#).is_err());
}

#[test]
fn vault_export_prefs_defaults_validation_and_single_pass_markdown() {
    let empty: VaultExportPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, VaultExportPrefs::default());
    assert!(!empty.is_configured());
    assert_eq!(empty.template, "![[{{name}}]]");
    assert_eq!(empty.format, VaultImageFormat::Png);
    assert!(empty.validate().is_ok());

    let custom = VaultExportPrefs {
        directory: r"D:\Obsidian\Assets".into(),
        template: VAULT_PRESET_MARKDOWN.into(),
        format: VaultImageFormat::Webp,
    };
    let json = serde_json::to_string(&custom).unwrap();
    let decoded: VaultExportPrefs = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, custom);
    assert!(decoded.is_configured());
    assert_eq!(decoded.format.extension(), "webp");
    assert!(decoded.validate().is_ok());

    // Single-pass prevents {{stem}} containing {{name}} from double-expanding.
    assert_eq!(
        decoded.format_markdown("shot.webp", "{{name}}"),
        "![{{name}}](./assets/shot.webp)"
    );
    assert_eq!(
        VaultExportPrefs::default().format_markdown("Otter_1.png", "Otter_1"),
        "![[Otter_1.png]]"
    );

    assert!(serde_json::from_str::<VaultExportPrefs>(r#"{"extra":true}"#).is_err());
    assert!(serde_json::from_str::<VaultExportPrefs>(r#"{"format":"jpg"}"#).is_err());
    for bad_dir in [
        "relative\\dir",
        r"D:\Obsidian\..\secret",
        r"D:\Obsidian\NUL.txt",
        r"D:\Obsidian\.. \secret",
        r"D:\Obsidian\CONIN$",
        r"\\server\share\vault",
        r"\\?\D:\vault",
        "D:\\vault\nbad",
    ] {
        let p = VaultExportPrefs {
            directory: bad_dir.into(),
            ..Default::default()
        };
        assert!(p.validate().is_err(), "expected error for {bad_dir:?}");
    }
}

#[test]
fn ai_vision_prefs_defaults_to_optimal_1568_and_round_trips() {
    let empty: AiVisionPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, AiVisionPrefs::default());
    assert_eq!(empty.max_long_edge, AiMaxLongEdge::Optimal1568);
    assert_eq!(empty.max_long_edge.limit_px(), Some(1568));
    assert!(empty.trim_solid_margins);
    assert!(empty.validate().is_ok());

    let compact = AiVisionPrefs {
        max_long_edge: AiMaxLongEdge::Compact1092,
        trim_solid_margins: false,
    };
    assert_eq!(compact.max_long_edge.limit_px(), Some(1092));
    assert_eq!(
        serde_json::from_str::<AiVisionPrefs>(&serde_json::to_string(&compact).unwrap()).unwrap(),
        compact
    );
    let orig = AiVisionPrefs {
        max_long_edge: AiMaxLongEdge::Original,
        trim_solid_margins: false,
    };
    assert_eq!(orig.max_long_edge.limit_px(), None);
    assert!(serde_json::from_str::<AiVisionPrefs>(r#"{"extra":1}"#).is_err());
    assert!(serde_json::from_str::<AiVisionPrefs>(r#"{"maxLongEdge":"2048"}"#).is_err());
}

#[test]
fn delay_capture_legacy_and_bounds() {
    use super::*;
    let legacy: DelayCapturePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(
        legacy,
        DelayCapturePrefs {
            mode: DelayCaptureMode::DelayThenFreeze,
            seconds: 3
        }
    );
    for seconds in 0..=100 {
        let p = DelayCapturePrefs {
            mode: DelayCaptureMode::RegionFirst,
            seconds,
        };
        assert_eq!(
            p.validate().is_ok(),
            (1..=99).contains(&seconds),
            "{seconds}"
        );
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("region-first"));
        assert_eq!(serde_json::from_str::<DelayCapturePrefs>(&json).unwrap(), p);
    }
}
