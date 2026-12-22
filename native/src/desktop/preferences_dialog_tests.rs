use super::{
    preferences_actions, preferences_beautify_modal,
    preferences_geometry::compute_layout,
    preferences_layout::{EditSlot, Hit, UpdateUi},
    preferences_shortcuts_catalog::{Category, CATALOG},
    preferences_theme,
    preferences_window::create_window,
    *,
};
use crate::{
    app_settings_document::{LocalRuntimePrefs, LogLevel, ProxyMode, ProxyProtocol},
    app_updater::ReleaseInfo,
    desktop::export::watermark::Settings as WatermarkSettings,
    shortcut_policy::{Binding, Chord, Policy, Scope, ALT, CTRL},
};
use otter_core::{
    invisible_watermark::{Algorithm, Config as InvisibleConfig, Strength},
    pin_interaction_policy::PinDoubleClickAction,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::VK_BACK, WindowsAndMessaging::*},
};

#[test]
fn preferences_cache_megabytes_round_trip_every_byte_without_rounding() {
    for bytes in [0u64, 1, 33_554_433, 256_000_000, 17_179_869_184] {
        let values = preferences_selects::with_current(&[256 * 1024 * 1024, 0], bytes);
        assert_eq!(values.iter().filter(|&&v| v == bytes).count(), 1);
    }
}

#[test]
fn local_watermark_write_round_trips_both_visible_and_invisible_config() {
    let dir = std::env::temp_dir().join(format!("otter-wm-local-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let desired = WatermarkSettings {
        enabled: true,
        pattern: "Otter {date}".into(),
        position: 0,
        angle: -20,
        step: [180, 120],
        size: 28,
        rgb: 0x38BDF8,
        opacity: 45,
        invisible: InvisibleConfig {
            enabled: true,
            algorithm: Algorithm::Dwt,
            pattern: "OtterTrace".into(),
            strength: Strength::Robust,
            key: "k123".into(),
        },
    };
    use crate::desktop::paired_watermark::profile::write_local_settings;
    let initial = WatermarkSettings::default();
    let change = write_local_settings(&dir, &initial, &desired).unwrap();
    assert!(write_local_settings(&dir, &initial, &initial).is_err());
    let loaded = crate::desktop::export_job::ExportPreference::load(Some(&dir)).unwrap();
    assert_eq!(loaded.mark, desired);
    let path = dir.join("static-export-policy.json");
    let published = std::fs::read(&path).unwrap();
    std::fs::rename(&path, dir.join("old.json")).unwrap();
    std::fs::write(&path, &published).unwrap();
    assert!(change.rollback().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), published);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preferences_shortcuts_catalog_matches_loom_56_item_5_section_structure() {
    assert_eq!(CATALOG.len(), 63);
    assert_eq!(CATALOG.iter().filter(|e| e.editable()).count(), 36);
    for (cat, count) in [
        (Category::Capture, 16),
        (Category::Sticker, 13),
        (Category::Annotate, 19),
        (Category::Edit, 13),
        (Category::Art, 2),
    ] {
        assert_eq!(CATALOG.iter().filter(|e| e.category == cat).count(), count);
    }
    for (action, global) in [
        ("capture.quick-access", true),
        ("capture.tutorial", true),
        ("tool.spot.rect", false),
        ("tool.spot.round", false),
        ("tool.spot.ellipse", false),
        ("pin.group-new", false),
        ("pin.export-vault", false),
        ("group.switch-next", true),
        ("group.show-all", true),
    ] {
        assert!(CATALOG
            .iter()
            .any(|e| e.policy_action() == Some((action, global))));
    }
}

#[test]
fn preferences_window_keeps_fixed_height_renders_loom_d2d_and_validates_all_ten_refinements() {
    unsafe {
        let mut custom_saved_shortcuts = Policy::default();
        custom_saved_shortcuts.bindings.push(Binding {
            action: "capture.region".into(),
            chord: Some(Chord {
                key: b'9',
                modifiers: CTRL | ALT,
            }),
        });
        let initial = Draft {
            general: GeneralDraft {
                autostart: Some(false),
                beautify_template: Some(preferences_beautify_modal::default_template()),
                ..Default::default()
            },
            watermark: WatermarkSettings::default(),
            interactions: InteractionsDraft::default(),
            naming: Default::default(),
            cache: Default::default(),
            recycle: Default::default(),
            shortcuts: custom_saved_shortcuts.clone(),
            runtime_prefs: LocalRuntimePrefs::default(),
            storage_stats: StorageStats {
                profile_dir: None,
                temp_bytes: 2048,
                temp_files: 3,
                recycle_count: 5,
                favorite_count: 2,
                history_count: 11,
            },
            storage_clears: StorageClears::default(),
            restart_for_update: None,
        };
        for dpi in [96, 120, 144, 192] {
            let client = RECT {
                right: preferences_theme::px(dpi, 860),
                bottom: preferences_theme::px(dpi, 580),
                ..Default::default()
            };
            for page in Page::TABS {
                let state = preferences_layout::PrefsState::new(page, initial.clone());
                let layout = compute_layout(&state, client, dpi);
                for (hit, rc) in &layout.hits {
                    assert!(
                        rc.left >= 0
                            && rc.right <= client.right
                            && rc.top >= 0
                            && rc.bottom <= client.bottom,
                        "{page:?} {dpi} {hit:?} {rc:?}"
                    );
                }
            }
        }
        let (hwnd, mut host) = create_window(
            HWND::default(),
            Page::General,
            Some(POINT { x: 640, y: 480 }),
            initial,
        )
        .unwrap();
        let _window = crate::desktop::Window(hwnd);

        let measure = || {
            let mut rc = RECT::default();
            GetWindowRect(hwnd, &mut rc).unwrap();
            (rc.right - rc.left, rc.bottom - rc.top)
        };
        let initial_size = measure();

        let render_pixels = |target: HWND| -> (i32, Vec<u32>) {
            let mut client = RECT::default();
            GetClientRect(target, &mut client).unwrap();
            let (cw, ch) = (client.right, client.bottom);
            let mem = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: cw,
                    biHeight: -ch,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib =
                CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(mem, HGDIOBJ(dib.0));
            SendMessageW(
                target,
                WM_PRINTCLIENT,
                Some(WPARAM(mem.0 as usize)),
                Some(LPARAM(PRF_CLIENT as isize)),
            );
            let out = std::slice::from_raw_parts(bits as *const u32, (cw * ch) as usize).to_vec();
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(mem);
            (cw, out)
        };

        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client).unwrap();
        let (cw, pixels) = render_pixels(hwnd);
        let px_rgb = |buf: &[u32], x: i32, y: i32| buf[(y * cw + x) as usize] & 0x00ff_ffff;
        let lay = compute_layout(&(*host).state, client, host.dpi);
        assert_eq!(px_rgb(&pixels, 10, 80), preferences_theme::SURFACE);
        let apply_rc = lay.rect_of(Hit::Apply).unwrap();
        assert_eq!(
            px_rgb(&pixels, apply_rc.left + 4, apply_rc.top + 4),
            preferences_theme::SIGNAL
        );
        // General tab splits basic and special preferences into two cards.
        assert_eq!(lay.cards.len(), 2);
        assert_eq!(lay.cards[0].top, lay.rows[0].top);
        assert_eq!(lay.cards[0].bottom, lay.rows[3].bottom);
        assert!(lay.cards[1].top > lay.cards[0].bottom);
        assert_eq!(lay.cards[1].top, lay.rows[4].top);
        assert_eq!(lay.cards[1].bottom, lay.rows[13].bottom);
        // The 12 DIP gap between Basic and Special cards must reveal SURFACE (#090C11) obsidian canvas.
        let gap_y = (lay.cards[0].bottom + lay.cards[1].top) / 2;
        assert_eq!(
            px_rgb(&pixels, lay.cards[0].left + 24, gap_y),
            preferences_theme::SURFACE
        );
        for h in [
            Hit::CloseToTrayToggle,
            Hit::RedactToggle,
            Hit::OpacityLockToggle,
            Hit::RulerKindSelect,
            Hit::BeautifyConfig,
            Hit::BeautifyToggle,
            Hit::WmConfig,
        ] {
            assert!(lay.rect_of(h).is_some(), "General missing {h:?}");
        }

        // Switch across all 7 tabs and prove fixed size never jumps.
        for i in 0..Page::TABS.len() {
            (*host).handle_hit(hwnd, Hit::Tab(i), RECT::default());
            assert_eq!(measure(), initial_size, "tab {i} resized window");
        }

        // General tab: toggle close_to_tray, redaction, watermark (detail-only modal, no inline sub-rows), clear beautify.
        (*host).switch_page(hwnd, Page::General);
        assert!(compute_layout(&(*host).state, client, host.dpi)
            .edits
            .is_empty());
        (*host).handle_hit(hwnd, Hit::CloseToTrayToggle, RECT::default());
        (*host).handle_hit(hwnd, Hit::RedactToggle, RECT::default());
        (*host).handle_hit(hwnd, Hit::WmToggle, RECT::default());
        assert_eq!(measure(), initial_size);
        let wm_lay = compute_layout(&(*host).state, client, host.dpi);
        assert!(wm_lay.scroll_thumb.is_some());
        assert!(wm_lay.edits.is_empty());
        assert_eq!(wm_lay.rows.len(), 14);
        (*host).state.draft.watermark.pattern = "Internal {date}".into();
        (*host).state.draft.watermark.position = 0;
        // Toggle Beautify switch OFF: keeps saved template fields intact while setting enabled=false.
        (*host).handle_hit(hwnd, Hit::BeautifyToggle, RECT::default());
        assert!((*host)
            .state
            .draft
            .general
            .beautify_template
            .as_ref()
            .is_some_and(|t| !t.enabled));

        // Interactions tab: pin double-click and default capture action.
        (*host).switch_page(hwnd, Page::Interactions);
        let ilay = compute_layout(&(*host).state, client, host.dpi);
        assert_eq!(ilay.rows.len(), 2);
        assert!(ilay.rect_of(Hit::DblClickSelect).is_some());
        assert!(ilay.rect_of(Hit::RedactToggle).is_none());
        assert!(ilay.rect_of(Hit::EdgeHideToggle).is_none());
        (*host).handle_hit(hwnd, Hit::QaAfterQuickAccess, RECT::default());
        let _ = render_pixels(hwnd);
        (*host).handle_hit(hwnd, Hit::QaAfterPin, RECT::default());
        (*host)
            .state
            .draft
            .interactions
            .pin_interaction
            .double_click_action = PinDoubleClickAction::CopyAndClose;

        // Naming tab: preset selector, reset button, 10 variable chips, rich .png preview.
        (*host).switch_page(hwnd, Page::Naming);
        let original = host.state.draft.naming.clone();
        let custom = host.state.custom_naming.clone();
        host.state.draft.naming.sticker_save_pattern = "one".into();
        host.state.draft.naming.drag_export_pattern = "two".into();
        host.state.draft.naming.clipboard_file_pattern = "three".into();
        host.sync_naming_edits();
        assert_eq!(host.read_edit(EditSlot::NameDrag), "two");
        assert_eq!(host.read_edit(EditSlot::NameClip), "three");
        assert!(host.state.custom_naming == custom);
        host.state.draft.naming = original;
        host.sync_naming_edits();
        let nlay = compute_layout(&(*host).state, client, host.dpi);
        assert!(nlay.rect_of(Hit::NamingPresetSelect).is_some());
        assert!(nlay.rect_of(Hit::NamingReset).is_some());
        for i in 0..10 {
            assert!(nlay.rect_of(Hit::NamingChip(i)).is_some());
        }
        assert!((*host).state.naming_preview.ends_with(".png"));

        // Cache tab: queue recycle & history clears.
        (*host).switch_page(hwnd, Page::Cache);
        (*host).handle_hit(hwnd, Hit::RecycleClear, RECT::default());
        (*host).handle_hit(hwnd, Hit::HistoryClear, RECT::default());

        // Shortcuts tab: 6 categories (incl. Art), preset dropdown (Custom/Otter/Snipaste/WeChat)
        // where Custom defaults to Otter on a clean policy, and Reset restores last saved config.
        (*host).switch_page(hwnd, Page::Shortcuts);
        for i in 0..6 {
            (*host).handle_hit(hwnd, Hit::ShortcutCat(i), RECT::default());
            assert_eq!(measure(), initial_size, "category {i} resized window");
        }
        let slay = compute_layout(&(*host).state, client, host.dpi);
        assert!(slay.rect_of(Hit::ShortcutPresetSelect).is_some());
        assert_eq!((*host).state.shortcut_preset_idx, 0);
        // Switch preset dropdown to WeChat (idx 3), then back to Custom (idx 0), then Otter (idx 1).
        preferences_actions::select_shortcut_preset(&mut (*host).state, 3);
        assert_eq!((*host).state.shortcut_preset_idx, 3);
        assert_eq!(
            (*host).state.draft.shortcuts.chord("capture.region"),
            Some(Chord {
                key: b'A',
                modifiers: ALT
            })
        );
        preferences_actions::select_shortcut_preset(&mut (*host).state, 0);
        assert_eq!((*host).state.shortcut_preset_idx, 0);
        assert_eq!(
            (*host).state.draft.shortcuts.chord("capture.region"),
            Some(Chord {
                key: b'9',
                modifiers: CTRL | ALT
            })
        );
        preferences_actions::select_shortcut_preset(&mut (*host).state, 1);
        assert_eq!((*host).state.shortcut_preset_idx, 1);
        assert_eq!(
            (*host).state.draft.shortcuts.chord("capture.region"),
            Some(Chord {
                key: b'1',
                modifiers: CTRL
            })
        );
        // Reset must restore the last saved custom shortcut (Ctrl+Alt+9), NOT factory Ctrl+1!
        (*host).handle_hit(hwnd, Hit::ShortcutReset, RECT::default());
        assert_eq!((*host).state.shortcut_preset_idx, 0);
        assert_eq!(
            (*host).state.draft.shortcuts.chord("capture.region"),
            Some(Chord {
                key: b'9',
                modifiers: CTRL | ALT
            })
        );
        let spot_round_slot = CATALOG
            .iter()
            .position(|e| e.policy_action() == Some(("tool.spot.round", false)))
            .unwrap();
        (*host).handle_hit(hwnd, Hit::ShortcutCell(spot_round_slot), RECT::default());
        preferences_actions::record_shortcut_key(hwnd, &mut (*host).state, b'H' as u32, 0, false);
        assert_eq!((*host).state.shortcut_preset_idx, 0);
        assert_eq!(
            (*host).state.draft.shortcuts.chord("tool.spot.round"),
            Some(Chord {
                key: b'H',
                modifiers: 0
            })
        );
        let live_slot = CATALOG
            .iter()
            .position(|e| e.policy_action() == Some(("capture.live", true)))
            .unwrap();
        (*host).handle_hit(hwnd, Hit::ShortcutCell(live_slot), RECT::default());
        preferences_actions::record_shortcut_key(
            hwnd,
            &mut (*host).state,
            VK_BACK.0 as u32,
            0,
            false,
        );
        assert_eq!((*host).state.draft.shortcuts.chord("capture.live"), None);

        // Verify Custom defaults to Otter bindings when starting from default policy.
        let mut clean_state = preferences_layout::PrefsState::new(
            Page::Shortcuts,
            Draft {
                general: GeneralDraft::default(),
                watermark: WatermarkSettings::default(),
                interactions: InteractionsDraft::default(),
                naming: Default::default(),
                cache: Default::default(),
                recycle: Default::default(),
                shortcuts: Policy::default(),
                runtime_prefs: LocalRuntimePrefs::default(),
                storage_stats: StorageStats::default(),
                storage_clears: StorageClears::default(),
                restart_for_update: None,
            },
        );
        assert_eq!(clean_state.shortcut_preset_idx, 1);
        preferences_actions::select_shortcut_preset(&mut clean_state, 0);
        assert_eq!(clean_state.shortcut_preset_idx, 0);
        assert_eq!(
            clean_state.draft.shortcuts.chord("capture.region"),
            Some(Chord {
                key: b'1',
                modifiers: CTRL
            })
        );

        // Network tab: Custom mode mounts address edit & validates host:port.
        (*host).switch_page(hwnd, Page::Network);
        (*host).state.draft.runtime_prefs.proxy.mode = ProxyMode::Custom;
        (*host).state.draft.runtime_prefs.proxy.protocol = ProxyProtocol::Socks5;
        (*host).sync_edits(hwnd);
        (*host).set_edit(EditSlot::NetAddress, "missing-port");
        assert_eq!((*host).parse_draft().err(), Some(Page::Network));
        host.state.draft.runtime_prefs.proxy.mode = ProxyMode::Disabled;
        assert!(host
            .parse_draft()
            .unwrap()
            .runtime_prefs
            .proxy
            .address
            .is_empty());
        host.state.draft.runtime_prefs.proxy.mode = ProxyMode::Custom;
        host.set_edit(EditSlot::NetAddress, "127.0.0.1:7890");
        host.state.draft.watermark.step = [10, 10];
        assert_eq!(host.parse_draft().err(), Some(Page::General));
        host.state.draft.watermark.step = [260, 180];
        assert!(host.parse_draft().is_ok());

        // About tab (Scheme B): compact 4-row baseline when Idle/UpToDate, and 5th conditional
        // PANEL_SUB strip when Available/Downloading/Failed with lime primary Update CTA or Retry.
        (*host).switch_page(hwnd, Page::About);
        (*host).handle_hit(hwnd, Hit::AboutAutoUpdateToggle, RECT::default());
        let alay_idle = compute_layout(&(*host).state, client, host.dpi);
        assert_eq!(alay_idle.rows.len(), 4);
        assert!(alay_idle.rect_of(Hit::AboutCheckUpdate).is_some());
        assert!(alay_idle.rect_of(Hit::AboutAutoUpdateToggle).is_some());
        assert!(alay_idle.rect_of(Hit::AboutApplyUpdate).is_none());
        assert!(alay_idle.rect_of(Hit::AboutRetryUpdate).is_none());
        (*host).state.update = UpdateUi::UpToDate(env!("CARGO_PKG_VERSION").into());
        assert_eq!(
            compute_layout(&(*host).state, client, host.dpi).rows.len(),
            4
        );
        (*host).state.update = UpdateUi::Failed("timeout".into());
        let alay_fail = compute_layout(&(*host).state, client, host.dpi);
        assert_eq!(alay_fail.rows.len(), 5);
        assert!(alay_fail.rect_of(Hit::AboutRetryUpdate).is_some());
        (*host).state.update = UpdateUi::Available(ReleaseInfo {
            tag: "v0.4.0".into(),
            version: "0.4.0".into(),
            html_url: "https://github.com/aiaimimi0920/Otter/releases/tag/v0.4.0".into(),
            asset_name: Some("Otter-native-0.4.0-windows-x64.zip".into()),
            asset_url: Some(
                "https://github.com/aiaimimi0920/Otter/releases/download/v0.4.0/Otter-native-0.4.0-windows-x64.zip".into(),
            ),
            sha256_url: None,
            asset_size: 1024,
        });
        let alay_avail = compute_layout(&(*host).state, client, host.dpi);
        assert_eq!(alay_avail.rows.len(), 5);
        let chk_rc = alay_avail.rect_of(Hit::AboutCheckUpdate).unwrap();
        let upd_rc = alay_avail.rect_of(Hit::AboutApplyUpdate).unwrap();
        assert!(chk_rc.bottom <= upd_rc.top);
        let (_, about_pixels) = render_pixels(hwnd);
        assert_eq!(
            px_rgb(
                &about_pixels,
                alay_avail.rows[1].left + 6,
                alay_avail.rows[1].top + 6
            ),
            preferences_theme::PANEL_SUB
        );
        assert_eq!(
            px_rgb(&about_pixels, upd_rc.left + 4, upd_rc.top + 4),
            preferences_theme::SIGNAL
        );
        (*host).state.draft.runtime_prefs.log_level = LogLevel::Debug;
        (*host).state.draft.shortcuts.fullscreen.enabled = true;
        (*host).state.draft.shortcuts.fullscreen.scope = Scope::GamesOnly;

        let parsed = (*host).parse_draft().unwrap();
        assert!(!parsed.runtime_prefs.close_to_tray);
        assert!(parsed.runtime_prefs.auto_update);
        assert!(parsed
            .general
            .beautify_template
            .as_ref()
            .is_some_and(|t| !t.enabled));
        assert!(parsed.watermark.enabled);
        assert_eq!(parsed.watermark.pattern, "Internal {date}");
        assert_eq!(
            parsed.interactions.pin_interaction.double_click_action,
            PinDoubleClickAction::CopyAndClose
        );
        assert!(parsed.interactions.pin_interaction.force_redaction);
        assert_eq!(parsed.runtime_prefs.proxy.mode, ProxyMode::Custom);
        assert_eq!(parsed.runtime_prefs.proxy.protocol, ProxyProtocol::Socks5);
        assert_eq!(parsed.runtime_prefs.proxy.address, "127.0.0.1:7890");
        assert_eq!(parsed.runtime_prefs.log_level, LogLevel::Debug);
        assert!(parsed.storage_clears.recycle);
        assert!(!parsed.storage_clears.favorites);
        assert!(parsed.storage_clears.history);

        // An installer completion must never act as Apply on the pending clear requests.
        host.state.update = UpdateUi::Downloading("0.4.0".into());
        let (stage, path) = crate::app_updater::Staged::fixture();
        let (sender, receiver) = std::sync::mpsc::channel();
        host.updates = Some(receiver);
        assert!(sender
            .send(preferences_actions::UpdateEvent::InstallFinished(Ok(stage)))
            .is_ok());
        host.poll_update(hwnd);
        assert!(host.state.done && host.updates.is_none());
        let mut result = host.state.result.take().unwrap();
        assert!(path.exists());
        assert!(result.restart_for_update.take().is_some());
        assert!(result == host.state.initial);
        assert!(!path.exists());
    }
}
