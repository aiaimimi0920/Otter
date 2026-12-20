//! Prepare owned menu options before entering the nested message pump.
use super::preferences_layout::{format_bytes, Hit, PrefsState};
use crate::{
    app_settings_document::{LogLevel, ProxyMode, ProxyProtocol},
    display_language::DisplayLanguage,
    file_naming_settings,
    shortcut_policy::{Fullscreen, Policy, Scope, CANVAS, GLOBAL},
    shortcut_presets::Preset,
    ui_text::{format1, text},
};
use otter_core::{
    pin_interaction_policy::PinDoubleClickAction,
    pixel_rulers::{Kind, Visibility},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
};

const SHORTCUT_PRESET_KEYS: [&str; 4] = [
    "preferences-shortcut-preset-custom",
    "preferences-shortcut-preset-otter",
    "preferences-shortcut-preset-snipaste",
    "preferences-shortcut-preset-wechat",
];

fn matches_preset_policy(policy: &Policy, preset: Preset) -> bool {
    let expected = preset.policy(policy.fullscreen);
    GLOBAL
        .iter()
        .chain(CANVAS.iter())
        .all(|(id, _)| policy.chord(id) == expected.chord(id))
}

pub(super) fn detect_shortcut_preset(policy: &Policy) -> usize {
    for (i, preset) in Preset::ALL.iter().enumerate() {
        if matches_preset_policy(policy, *preset) {
            return i + 1;
        }
    }
    0
}

pub(super) fn shortcut_preset_label(idx: usize) -> &'static str {
    text(SHORTCUT_PRESET_KEYS[idx.min(SHORTCUT_PRESET_KEYS.len() - 1)])
}

const NAMING_PRESETS: [(&str, &str, &str, &str); 4] = [
    (
        "preferences-naming-preset-default",
        "Otter_{date}_{time}_{width}x{height}",
        "Otter_{date}_{time}_{width}x{height}",
        "Otter_{date}_{time}_{width}x{height}",
    ),
    (
        "preferences-naming-preset-compact",
        "Otter_{timestamp}",
        "Otter_{timestamp}",
        "Otter_{timestamp}",
    ),
    (
        "preferences-naming-preset-source",
        "{sourceApp}_{date}_{time}",
        "{sourceApp}_{date}_{time}",
        "{sourceApp}_{date}_{time}",
    ),
    (
        "preferences-naming-preset-window",
        "{sourceApp}_{windowTitle}_{time}",
        "{sourceApp}_{windowTitle}_{time}",
        "{sourceApp}_{windowTitle}_{time}",
    ),
];

pub(super) fn detect_naming_preset(naming: &file_naming_settings::Settings) -> usize {
    NAMING_PRESETS
        .iter()
        .position(|(_, s, d, c)| {
            naming.sticker_save_pattern == *s
                && naming.drag_export_pattern == *d
                && naming.clipboard_file_pattern == *c
        })
        .map_or(0, |i| i + 1)
}

pub(super) fn naming_preset_label(idx: usize) -> &'static str {
    if idx == 0 {
        text("preferences-naming-preset-custom")
    } else {
        text(NAMING_PRESETS[(idx - 1).min(NAMING_PRESETS.len() - 1)].0)
    }
}

pub(super) fn with_current<T: Copy + PartialEq>(presets: &[T], current: T) -> Vec<T> {
    let mut out = presets.to_vec();
    if !out.contains(&current) {
        out.push(current);
    }
    out
}

// Caller keeps the Box alive, including through synchronous WM_NCDESTROY.
pub(super) unsafe fn run(
    hwnd: HWND,
    host: *mut super::preferences_window::WindowHost,
    hit: Hit,
    rc: RECT,
) -> Option<windows::Win32::UI::WindowsAndMessaging::MSG> {
    use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
    let mut deferred = None;
    // The popup pumps messages for this HWND. Never lend its WindowHost to that loop.
    if let Some(menu) = prepare(&(*host).state, hit) {
        let active = std::rc::Rc::new(std::cell::Cell::new(true));
        (*host).menu = Some(active.clone());
        (*host).state.open_select = Some(hit);
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = UpdateWindow(hwnd);
        let anchor = anchor_screen(hwnd, rc);
        let selected = super::preferences_dropdown::choose(
            hwnd,
            anchor,
            &menu.items,
            menu.current,
            (*host).dpi,
            &active,
            &mut deferred,
        );
        (*host).state.open_select = None;
        (*host).menu = None;
        if !(*host).state.done {
            if let Some(idx) = selected.filter(|_| active.get()) {
                (menu.apply)(&mut (*host).state, idx);
                if hit == Hit::NamingPresetSelect {
                    (*host).sync_naming_edits();
                }
                (*host).sync_edits(hwnd);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
    deferred
}

unsafe fn anchor_screen(hwnd: HWND, rc: RECT) -> RECT {
    let mut tl = POINT {
        x: rc.left,
        y: rc.top,
    };
    let mut br = POINT {
        x: rc.right,
        y: rc.bottom,
    };
    let _ = ClientToScreen(hwnd, &mut tl);
    let _ = ClientToScreen(hwnd, &mut br);
    RECT {
        left: tl.x,
        top: tl.y,
        right: br.x,
        bottom: br.y,
    }
}

struct Selection {
    items: Vec<String>,
    current: usize,
    apply: Box<dyn FnOnce(&mut PrefsState, usize)>,
}

fn menu(
    items: Vec<String>,
    current: usize,
    apply: impl FnOnce(&mut PrefsState, usize) + 'static,
) -> Option<Selection> {
    Some(Selection {
        items,
        current,
        apply: Box::new(apply),
    })
}

fn prepare(state: &PrefsState, hit: Hit) -> Option<Selection> {
    match hit {
        Hit::LangSelect => {
            let items = vec!["简体中文".into(), "English".into()];
            let cur = usize::from(state.draft.general.language == DisplayLanguage::English);
            menu(items, cur, move |state, idx| {
                state.draft.general.language = if idx == 1 {
                    DisplayLanguage::English
                } else {
                    DisplayLanguage::SimplifiedChinese
                };
            })
        }
        Hit::FullscreenSelect => {
            let items = vec![
                text("preferences-fullscreen-off").into(),
                text("preferences-fullscreen-games").into(),
                text("preferences-fullscreen-all").into(),
            ];
            let fs = state.draft.shortcuts.fullscreen;
            let cur = match (fs.enabled, fs.scope) {
                (false, _) => 0,
                (true, Scope::GamesOnly) => 1,
                (true, Scope::AllFullscreen) => 2,
            };
            menu(items, cur, move |state, idx| {
                state.draft.shortcuts.fullscreen = match idx {
                    1 => Fullscreen {
                        enabled: true,
                        scope: Scope::GamesOnly,
                    },
                    2 => Fullscreen {
                        enabled: true,
                        scope: Scope::AllFullscreen,
                    },
                    _ => Fullscreen {
                        enabled: false,
                        scope: Scope::GamesOnly,
                    },
                };
            })
        }
        Hit::WmPosSelect => {
            let keys = [
                "watermark-tile",
                "watermark-tl",
                "watermark-tr",
                "watermark-bl",
                "watermark-br",
                "watermark-bc",
            ];
            let items: Vec<String> = keys.iter().map(|k| text(k).into()).collect();
            let cur = state.draft.watermark.position.min(5) as usize;
            menu(items, cur, move |state, idx| {
                state.draft.watermark.position = idx as u8;
            })
        }
        Hit::DblClickSelect => {
            let keys = [
                "preferences-dblclick-minify-opt",
                "preferences-dblclick-copy-close",
                "preferences-dblclick-close",
                "preferences-dblclick-actual-size",
                "preferences-dblclick-none",
            ];
            let items: Vec<String> = keys.iter().map(|k| text(k).into()).collect();
            let cur = PinDoubleClickAction::ALL
                .iter()
                .position(|&a| a == state.draft.interactions.pin_interaction.double_click_action)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.interactions.pin_interaction.double_click_action =
                    PinDoubleClickAction::ALL[idx];
            })
        }
        Hit::RulerKindSelect => {
            let items = vec![
                text("preferences-ruler-line").into(),
                text("preferences-ruler-angle").into(),
            ];
            let cur = usize::from(state.draft.interactions.rulers.kind == Kind::Angle);
            menu(items, cur, move |state, idx| {
                state.draft.interactions.rulers.kind =
                    if idx == 1 { Kind::Angle } else { Kind::Line };
            })
        }
        Hit::RulerVisSelect => {
            let vals = [
                Visibility::Measuring,
                Visibility::Always,
                Visibility::Export,
            ];
            let items = vec![
                text("preferences-ruler-vis-measuring").into(),
                text("preferences-ruler-vis-always").into(),
                text("preferences-ruler-vis-export").into(),
            ];
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.interactions.rulers.visibility)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.interactions.rulers.visibility = vals[idx];
            })
        }
        Hit::CacheLimitSelect => {
            const MIB: u64 = 1024 * 1024;
            let vals = with_current(
                &[256 * MIB, 512 * MIB, 1024 * MIB, 4096 * MIB, 0],
                state.draft.cache.temp_cache_max_bytes,
            );
            let items: Vec<String> = vals
                .iter()
                .map(|&b| {
                    if b == 0 {
                        text("preferences-cache-unlimited").into()
                    } else {
                        format_bytes(b)
                    }
                })
                .collect();
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.cache.temp_cache_max_bytes)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.cache.temp_cache_max_bytes = vals[idx];
            })
        }
        Hit::CacheDaysSelect => {
            let vals = with_current(&[7, 30, 90, 0], state.draft.cache.temp_cache_retention_days);
            let items: Vec<String> = vals
                .iter()
                .map(|&d| {
                    if d == 0 {
                        text("preferences-cache-never").into()
                    } else {
                        format1("preferences-cache-days", "days", &d.to_string())
                    }
                })
                .collect();
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.cache.temp_cache_retention_days)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.cache.temp_cache_retention_days = vals[idx];
            })
        }
        Hit::RecycleLimitSelect => {
            let vals = with_current(
                &[15, 50, 100, 0],
                state.draft.recycle.recycle_bin_max_entries,
            );
            let items: Vec<String> = vals
                .iter()
                .map(|&n| {
                    if n == 0 {
                        text("preferences-cache-unlimited").into()
                    } else {
                        format1("preferences-cache-entries", "count", &n.to_string())
                    }
                })
                .collect();
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.recycle.recycle_bin_max_entries)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.recycle.recycle_bin_max_entries = vals[idx];
            })
        }
        Hit::RecycleDaysSelect => {
            let vals = with_current(
                &[7, 30, 90, 0],
                state.draft.recycle.recycle_bin_retention_days,
            );
            let items: Vec<String> = vals
                .iter()
                .map(|&d| {
                    if d == 0 {
                        text("preferences-cache-never").into()
                    } else {
                        format1("preferences-cache-days", "days", &d.to_string())
                    }
                })
                .collect();
            let cur = vals
                .iter()
                .position(|&v| v == state.draft.recycle.recycle_bin_retention_days)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.recycle.recycle_bin_retention_days = vals[idx];
            })
        }
        Hit::NetModeSelect => {
            let vals = [ProxyMode::System, ProxyMode::Custom, ProxyMode::Disabled];
            let items = vec![
                text("preferences-net-system").into(),
                text("preferences-net-custom").into(),
                text("preferences-net-disabled").into(),
            ];
            let cur = vals
                .iter()
                .position(|&m| m == state.draft.runtime_prefs.proxy.mode)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.runtime_prefs.proxy.mode = vals[idx];
            })
        }
        Hit::NetProtoSelect => {
            let vals = [
                ProxyProtocol::Http,
                ProxyProtocol::Https,
                ProxyProtocol::Socks5,
            ];
            let items = vec!["http://".into(), "https://".into(), "socks5://".into()];
            let cur = vals
                .iter()
                .position(|&p| p == state.draft.runtime_prefs.proxy.protocol)
                .unwrap_or(0);
            menu(items, cur, move |state, idx| {
                state.draft.runtime_prefs.proxy.protocol = vals[idx];
            })
        }
        Hit::ShortcutPresetSelect => {
            let items: Vec<String> = SHORTCUT_PRESET_KEYS
                .iter()
                .map(|k| text(k).into())
                .collect();
            let cur = state.shortcut_preset_idx.min(items.len() - 1);
            menu(items, cur, move |state, idx| {
                super::preferences_actions::select_shortcut_preset(state, idx);
            })
        }
        Hit::NamingPresetSelect => {
            let mut items = Vec::with_capacity(NAMING_PRESETS.len() + 1);
            items.push(text("preferences-naming-preset-custom").into());
            items.extend(NAMING_PRESETS.iter().map(|(k, _, _, _)| text(k).into()));
            let cur = state.naming_preset_idx.min(items.len() - 1);
            menu(items, cur, move |state, idx| {
                state.naming_preset_idx = idx;
                if idx == 0 {
                    state.draft.naming = state.custom_naming.clone();
                } else {
                    let (_, s, d, c) = NAMING_PRESETS[idx - 1];
                    state.draft.naming.sticker_save_pattern = s.into();
                    state.draft.naming.drag_export_pattern = d.into();
                    state.draft.naming.clipboard_file_pattern = c.into();
                }
            })
        }
        Hit::AboutLogSelect => {
            let vals = [LogLevel::Info, LogLevel::Debug];
            let items = vec![
                text("preferences-about-log-info").into(),
                text("preferences-about-log-debug").into(),
            ];
            let cur = usize::from(state.draft.runtime_prefs.log_level == LogLevel::Debug);
            menu(items, cur, move |state, idx| {
                state.draft.runtime_prefs.log_level = vals[idx];
            })
        }
        _ => None,
    }
}
