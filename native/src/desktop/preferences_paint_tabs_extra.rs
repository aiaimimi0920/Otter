//! ClearType GDI text painters for the `Cache`, `Network`, and `About` Preferences tabs.
use super::{
    preferences_layout::{format_bytes, Hit, PrefsState, UpdateUi},
    preferences_paint_tabs::{about_has_band, about_version_xs},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_theme::*,
};
use crate::{
    app_settings_document::{LogLevel, ProxyMode, ProxyProtocol},
    display_language::DisplayLanguage,
    ui_text::{format1, text},
};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::*};

pub(super) unsafe fn paint_cache(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() < 5 {
        return;
    }
    super::preferences_quick_access::paint_cache(c, state, rows[4]);
    let stats = &state.draft.storage_stats;
    let clears = state.draft.storage_clears;
    let draw_stat = |row: RECT, title: &str, stat: &str| {
        c.title(row, title, in_r - px(dpi, 330));
        let tw = measure_text(c.dc, c.fonts.body, title);
        let src = rect(
            c.in_l + tw + px(dpi, 10),
            row.top,
            in_r - px(dpi, 324),
            row.bottom,
        );
        draw_text(c.dc, c.fonts.mono, src, stat, MUTED, DT_LEFT);
    };
    let count_txt = |n: usize| format1("preferences-cache-entries", "count", &n.to_string());
    draw_stat(
        rows[0],
        text("preferences-cache-temp-title"),
        &format_bytes(stats.temp_bytes),
    );
    draw_stat(
        rows[1],
        text("preferences-cache-recycle-title"),
        &count_txt(stats.recycle_count),
    );
    draw_stat(
        rows[2],
        text("preferences-cache-favorites-title"),
        &count_txt(stats.favorite_count),
    );
    draw_stat(
        rows[3],
        text("preferences-cache-history-title"),
        &count_txt(stats.history_count),
    );
    let fmt_days = |d: u32| -> String {
        if d == 0 {
            text("preferences-cache-never").into()
        } else {
            format1("preferences-cache-days", "days", &d.to_string())
        }
    };
    let cache_lim = if state.draft.cache.temp_cache_max_bytes == 0 {
        text("preferences-cache-unlimited").into()
    } else {
        format_bytes(state.draft.cache.temp_cache_max_bytes)
    };
    let rec_lim = if state.draft.recycle.recycle_bin_max_entries == 0 {
        text("preferences-cache-unlimited").into()
    } else {
        count_txt(state.draft.recycle.recycle_bin_max_entries)
    };
    c.sel(Hit::CacheLimitSelect, &cache_lim);
    c.sel(
        Hit::CacheDaysSelect,
        &fmt_days(state.draft.cache.temp_cache_retention_days),
    );
    c.sel(Hit::RecycleLimitSelect, &rec_lim);
    c.sel(
        Hit::RecycleDaysSelect,
        &fmt_days(state.draft.recycle.recycle_bin_retention_days),
    );
    let clr = text("preferences-cache-clear-short");
    let will = text("preferences-storage-will-clear");
    let col = |empty: bool, on: bool| {
        if empty {
            DISABLED
        } else if on {
            DANGER
        } else {
            TEXT
        }
    };
    c.btn(
        Hit::CacheClear,
        clr,
        col(stats.profile_dir.is_none() || stats.temp_files == 0, false),
    );
    c.btn(
        Hit::RecycleClear,
        if clears.recycle { will } else { clr },
        col(stats.recycle_count == 0, clears.recycle),
    );
    c.btn(
        Hit::FavClear,
        if clears.favorites { will } else { clr },
        col(stats.favorite_count == 0, clears.favorites),
    );
    c.btn(
        Hit::HistoryClear,
        if clears.history { will } else { clr },
        col(stats.history_count == 0, clears.history),
    );
}

pub(super) unsafe fn paint_network(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if !rows.is_empty() {
        c.title(rows[0], text("preferences-net-mode"), in_r - px(dpi, 224));
        let mode_k = match state.draft.runtime_prefs.proxy.mode {
            ProxyMode::System => "preferences-net-system",
            ProxyMode::Custom => "preferences-net-custom",
            ProxyMode::Disabled => "preferences-net-disabled",
        };
        c.sel(Hit::NetModeSelect, text(mode_k));
    }
    if state.draft.runtime_prefs.proxy.mode == ProxyMode::Custom && rows.len() >= 2 {
        c.title(
            rows[1],
            text("preferences-net-address"),
            in_r - px(dpi, 340),
        );
        let proto = match state.draft.runtime_prefs.proxy.protocol {
            ProxyProtocol::Http => "http://",
            ProxyProtocol::Https => "https://",
            ProxyProtocol::Socks5 => "socks5://",
        };
        c.sel(Hit::NetProtoSelect, proto);
    }
}

pub(super) unsafe fn paint_about(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    let expanded = about_has_band(&state.update);
    let tail = if expanded { 2 } else { 1 };
    if rows.len() < tail + 3 {
        return;
    }

    let row0 = rows[0];
    let en = state.draft.general.language == DisplayLanguage::English;
    let xs = about_version_xs(row0, c.in_l, en, dpi);
    c.title(row0, text("preferences-about-version"), xs.ver_x);
    let cur_ver = format!("v{}", env!("CARGO_PKG_VERSION"));
    draw_text(
        c.dc,
        c.fonts.mono,
        rect(xs.ver_x, row0.top, xs.sep_x - px(dpi, 4), row0.bottom),
        &cur_ver,
        TEXT,
        DT_LEFT,
    );
    let latest_inline = match &state.update {
        UpdateUi::Checking => Some(("…".to_owned(), MUTED)),
        UpdateUi::UpToDate(v) => Some((format!("v{v}"), TEXT)),
        UpdateUi::Available(info) => Some((format!("v{}", info.version), SIGNAL)),
        UpdateUi::Downloading(v) | UpdateUi::ReadyToRestart(v) => Some((
            if v.is_empty() {
                "…".into()
            } else {
                format!("v{v}")
            },
            SIGNAL,
        )),
        UpdateUi::Idle | UpdateUi::Failed(_) => None,
    };
    if let Some((lat_txt, lat_col)) = latest_inline {
        draw_text(
            c.dc,
            c.fonts.small,
            rect(
                xs.lat_lbl_x,
                row0.top,
                xs.lat_val_x - px(dpi, 2),
                row0.bottom,
            ),
            text("preferences-about-latest-short"),
            MUTED,
            DT_LEFT,
        );
        draw_text(
            c.dc,
            c.fonts.mono,
            rect(
                xs.lat_val_x,
                row0.top,
                xs.pill.left - px(dpi, 4),
                row0.bottom,
            ),
            &lat_txt,
            lat_col,
            DT_LEFT,
        );
    }
    if matches!(state.update, UpdateUi::UpToDate(_)) {
        draw_text(
            c.dc,
            c.fonts.small,
            rect(
                xs.pill.left + px(dpi, 20),
                xs.pill.top,
                xs.pill.right - px(dpi, 6),
                xs.pill.bottom,
            ),
            text("preferences-about-up-to-date-short"),
            SIGNAL,
            DT_LEFT,
        );
    }
    let (chk_key, chk_col) = match &state.update {
        UpdateUi::Checking => ("preferences-about-checking", DISABLED),
        UpdateUi::Downloading(_) | UpdateUi::ReadyToRestart(_) => {
            ("preferences-about-check-update", DISABLED)
        }
        UpdateUi::Idle | UpdateUi::UpToDate(_) | UpdateUi::Available(_) | UpdateUi::Failed(_) => {
            ("preferences-about-check-update", TEXT)
        }
    };
    c.btn(Hit::AboutCheckUpdate, text(chk_key), chk_col);

    if expanded {
        let band = rows[1];
        match &state.update {
            UpdateUi::Available(info) => {
                draw_text(
                    c.dc,
                    c.fonts.mono,
                    rect(
                        c.in_l + px(dpi, 16),
                        band.top,
                        c.in_l + px(dpi, 74),
                        band.bottom,
                    ),
                    &cur_ver,
                    MUTED,
                    DT_LEFT,
                );
                let next_ver = format!("v{}", info.version);
                draw_text(
                    c.dc,
                    c.fonts.mono,
                    rect(
                        c.in_l + px(dpi, 98),
                        band.top,
                        in_r - px(dpi, 110),
                        band.bottom,
                    ),
                    &next_ver,
                    SIGNAL,
                    DT_LEFT,
                );
                if let Some(rc) = c.lay.rect_of(Hit::AboutApplyUpdate) {
                    draw_text(
                        c.dc,
                        c.fonts.bold,
                        rc,
                        text("preferences-about-update-now"),
                        ON_PRIMARY,
                        DT_CENTER,
                    );
                }
            }
            UpdateUi::Downloading(v) | UpdateUi::ReadyToRestart(v) => {
                let is_ready = matches!(state.update, UpdateUi::ReadyToRestart(_));
                let left_txt = if is_ready {
                    text("preferences-about-restarting-short").to_owned()
                } else {
                    format1("preferences-about-downloading-ver", "version", v)
                };
                draw_text(
                    c.dc,
                    c.fonts.mono_sm,
                    rect(c.in_l, band.top, c.in_l + px(dpi, 116), band.bottom),
                    &left_txt,
                    SIGNAL,
                    DT_LEFT,
                );
                let bh = px(dpi, 30);
                let bt = band.top + ((band.bottom - band.top) - bh) / 2;
                let st_rc = rect(in_r - px(dpi, 88), bt, in_r, bt + bh);
                let st_key = if is_ready {
                    "preferences-about-restarting-short"
                } else {
                    "preferences-about-downloading-short"
                };
                draw_text(c.dc, c.fonts.body, st_rc, text(st_key), DISABLED, DT_CENTER);
            }
            UpdateUi::Failed(err) => {
                let msg = format1("preferences-about-update-failed", "error", err);
                draw_text(
                    c.dc,
                    c.fonts.small,
                    rect(
                        c.in_l + px(dpi, 16),
                        band.top,
                        in_r - px(dpi, 84),
                        band.bottom,
                    ),
                    &msg,
                    DANGER,
                    DT_LEFT,
                );
                c.btn(Hit::AboutRetryUpdate, text("preferences-about-retry"), TEXT);
            }
            _ => {}
        }
    }

    c.title(
        rows[tail],
        text("preferences-about-auto-update"),
        in_r - px(dpi, 56),
    );
    c.title(
        rows[tail + 1],
        text("preferences-about-log"),
        in_r - px(dpi, 210),
    );
    let log_k = match state.draft.runtime_prefs.log_level {
        LogLevel::Info => "preferences-about-log-info",
        LogLevel::Debug => "preferences-about-log-debug",
    };
    c.sel(Hit::AboutLogSelect, text(log_k));
    c.btn(
        Hit::AboutOpenDir,
        text("preferences-about-open-dir"),
        if state.draft.storage_stats.profile_dir.is_none() {
            DISABLED
        } else {
            TEXT
        },
    );
    c.title(
        rows[tail + 2],
        text("preferences-about-repo"),
        in_r - px(dpi, 110),
    );
    c.btn(Hit::AboutGithub, text("preferences-about-github"), TEXT);
}
