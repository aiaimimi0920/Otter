//! Unit tests for additive local network, proxy, and Wave 3 runtime preferences.
use super::*;

#[test]
fn rejects_proxy_credentials_and_invalid_authorities_even_when_inactive() {
    for mode in [ProxyMode::Custom, ProxyMode::System, ProxyMode::Disabled] {
        for address in [
            "user:secret@example.com:443",
            "host/path:80",
            "host:0",
            "host:+1",
            "host:65536",
            "host:80\r",
            "::1:80",
            "1.2.3.999:80",
        ] {
            let mut doc = Document::decode(b"{}").unwrap();
            let bad = ProxySettings {
                mode,
                address: address.into(),
                ..Default::default()
            };
            assert!(doc.set_network_proxy(bad).is_err());
            assert_eq!(doc.network_proxy().unwrap(), ProxySettings::default());
        }
    }
    for address in ["[::1]:3128", "localhost:1080", "my-proxy.test:8443"] {
        assert!(ProxySettings {
            mode: ProxyMode::Custom,
            address: address.into(),
            ..Default::default()
        }
        .validate()
        .is_ok());
    }
}

#[test]
fn network_proxy_and_runtime_prefs_round_trip_and_validate() {
    let mut doc = Document::decode(br#"{"foreign":{"keep":true}}"#).unwrap();
    assert_eq!(doc.network_proxy().unwrap(), ProxySettings::default());
    assert_eq!(doc.log_level().unwrap(), LogLevel::Info);
    assert!(doc.close_to_tray().unwrap());
    assert!(!doc.auto_update().unwrap());
    assert_eq!(
        doc.ai_vision_prefs().unwrap(),
        otter_core::wave3_prefs::AiVisionPrefs::default()
    );
    assert_eq!(
        doc.vault_export_prefs().unwrap(),
        otter_core::wave3_prefs::VaultExportPrefs::default()
    );

    let custom = ProxySettings {
        mode: ProxyMode::Custom,
        protocol: ProxyProtocol::Socks5,
        address: "127.0.0.1:7890".into(),
    };
    let vault = otter_core::wave3_prefs::VaultExportPrefs {
        directory: r"D:\Notes\Assets".into(),
        template: otter_core::wave3_prefs::VAULT_PRESET_MARKDOWN.into(),
        format: otter_core::wave3_prefs::VaultImageFormat::Webp,
    };
    let ai_vision = otter_core::wave3_prefs::AiVisionPrefs {
        max_long_edge: otter_core::wave3_prefs::AiMaxLongEdge::Compact1092,
        trim_solid_margins: false,
    };
    doc.set_local_runtime_prefs(LocalRuntimePrefs {
        proxy: custom.clone(),
        log_level: LogLevel::Debug,
        close_to_tray: false,
        auto_update: true,
        interactions: Default::default(),
        quick_access: otter_core::wave3_prefs::QuickAccessPrefs {
            after_capture: otter_core::wave3_prefs::AfterCaptureAction::QuickAccess,
            max_count: 9,
            corner: Default::default(),
            auto_fold: otter_core::wave3_prefs::AutoFoldTimeout::Seconds15,
        },
        auto_zoom: otter_core::wave3_prefs::AutoZoomPrefs {
            enabled: true,
            smooth_cursor: true,
            default_scale: otter_core::wave3_prefs::ZoomScalePreset::X22,
            beautify_enabled: true,
            beautify_preset: 3,
            aspect_ratio: otter_core::wave3_prefs::VideoAspectRatio::Ratio16x9,
        },
        long_capture: otter_core::wave3_prefs::LongCapturePrefs {
            last_mode: otter_core::wave3_prefs::LongCaptureMode::Panoramic2D,
            sticky_filter: true,
            crop_mode: otter_core::wave3_prefs::PanoramicCropMode::FullEnvelopeBackgroundFill,
        },
        step_capture: otter_core::wave3_prefs::StepCapturePrefs {
            scope: otter_core::wave3_prefs::StepCaptureScope::Region,
            crop_mode: otter_core::wave3_prefs::StepCropMode::Full,
        },
        vault_export: vault.clone(),
        ai_vision,
    })
    .unwrap();
    let reloaded = Document::decode(&doc.encode().unwrap()).unwrap();
    assert_eq!(reloaded.network_proxy().unwrap(), custom);
    assert_eq!(reloaded.log_level().unwrap(), LogLevel::Debug);
    assert!(!reloaded.close_to_tray().unwrap());
    assert!(reloaded.auto_update().unwrap());
    assert_eq!(reloaded.vault_export_prefs().unwrap(), vault);
    assert_eq!(reloaded.ai_vision_prefs().unwrap(), ai_vision);
    assert_eq!(
        reloaded.quick_access_prefs().unwrap(),
        otter_core::wave3_prefs::QuickAccessPrefs {
            after_capture: otter_core::wave3_prefs::AfterCaptureAction::QuickAccess,
            max_count: 9,
            corner: Default::default(),
            auto_fold: otter_core::wave3_prefs::AutoFoldTimeout::Seconds15,
        }
    );

    for bad_count in [0u8, 21] {
        let mut bad_doc = Document::decode(b"{}").unwrap();
        assert!(bad_doc
            .set_quick_access_prefs(otter_core::wave3_prefs::QuickAccessPrefs {
                max_count: bad_count,
                ..Default::default()
            })
            .is_err());
    }
    // decode validates the complete runtime snapshot, not just its root fields.
    assert_eq!(
        Document::decode(br#"{"quickAccess":{"maxCount":0}}"#)
            .err()
            .as_deref(),
        Some("quick_access_max_count_out_of_range")
    );
    assert_eq!(
        Document::decode(br#"{"vaultExport":{"directory":"relative/dir"}}"#)
            .err()
            .as_deref(),
        Some("vault_directory_must_be_local_absolute")
    );
    let before = doc.encode().unwrap();
    let mut invalid = LocalRuntimePrefs::default();
    invalid.vault_export.directory = "relative/dir".into();
    assert!(doc.set_local_runtime_prefs(invalid).is_err());
    assert_eq!(doc.encode().unwrap(), before);

    let bad = ProxySettings {
        mode: ProxyMode::Custom,
        protocol: ProxyProtocol::Http,
        address: "no-port".into(),
    };
    assert!(doc.set_network_proxy(bad).is_err());
}
