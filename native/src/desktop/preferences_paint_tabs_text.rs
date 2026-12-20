//! ClearType GDI text painter for Preferences tabs (`General`, `Interactions`, `Naming`) and
//! shared `TabTextCtx` typography helpers reused by `preferences_paint_tabs_extra`.
use super::{
    preferences_layout::{EditSlot, Hit, Layout, Page, PrefsState, NAMING_CHIPS},
    preferences_paint_tabs_extra,
    preferences_selects::naming_preset_label,
    preferences_theme::*,
};
use crate::{display_language::DisplayLanguage, shortcut_policy::Scope, ui_text::text};
use otter_core::{
    pin_interaction_policy::PinDoubleClickAction,
    pixel_rulers::{Kind, Visibility},
};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::*};

pub(super) const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) struct TabTextCtx<'a> {
    pub(super) dc: HDC,
    pub(super) fonts: &'a Fonts,
    pub(super) lay: &'a Layout,
    pub(super) dpi: u32,
    pub(super) in_l: i32,
    pub(super) in_r: i32,
}

impl<'a> TabTextCtx<'a> {
    pub(super) unsafe fn title(&self, row: RECT, label: &str, max_r: i32) {
        let rc = rect(self.in_l, row.top, max_r, row.bottom);
        draw_text(self.dc, self.fonts.body, rc, label, TEXT, DT_LEFT);
    }

    pub(super) unsafe fn sel(&self, hit: Hit, val: &str) {
        if let Some(rc) = self.lay.rect_of(hit) {
            let trc = rect(
                rc.left + px(self.dpi, 10),
                rc.top,
                rc.right - px(self.dpi, 24),
                rc.bottom,
            );
            draw_text(self.dc, self.fonts.body, trc, val, TEXT, DT_LEFT);
        }
    }

    pub(super) unsafe fn btn(&self, hit: Hit, lbl: &str, col: u32) {
        if let Some(rc) = self.lay.rect_of(hit) {
            draw_text(self.dc, self.fonts.body, rc, lbl, col, DT_CENTER);
        }
    }

    pub(super) unsafe fn field_lbl(&self, anchor: RECT, w_dip: i32, key: &str) {
        let rc = rect(
            anchor.left - px(self.dpi, w_dip),
            anchor.top,
            anchor.left - px(self.dpi, 6),
            anchor.bottom,
        );
        draw_text(self.dc, self.fonts.small, rc, text(key), MUTED, DT_RIGHT);
    }
}

pub(super) unsafe fn paint_text(dc: HDC, fonts: &Fonts, state: &PrefsState, lay: &Layout) {
    let sb_pad = if lay.scroll_thumb.is_some() {
        px(lay.dpi, 10)
    } else {
        0
    };
    let ctx = TabTextCtx {
        dc,
        fonts,
        lay,
        dpi: lay.dpi,
        in_l: lay.sheet.left + px(lay.dpi, 18),
        in_r: lay.sheet.right - px(lay.dpi, 18) - sb_pad,
    };
    let rgn = CreateRectRgn(
        lay.sheet.left + 1,
        lay.sheet.top + 1,
        lay.sheet.right - 1,
        lay.sheet.bottom - 1,
    );
    SelectClipRgn(dc, Some(rgn));
    match state.page {
        Page::General => paint_general(&ctx, state),
        Page::Interactions => paint_interactions(&ctx, state),
        Page::Naming => paint_naming(&ctx, state),
        Page::Cache | Page::Recycle => preferences_paint_tabs_extra::paint_cache(&ctx, state),
        Page::Network => preferences_paint_tabs_extra::paint_network(&ctx, state),
        Page::About => preferences_paint_tabs_extra::paint_about(&ctx, state),
        Page::Shortcuts => {}
    }
    SelectClipRgn(dc, None);
    let _ = DeleteObject(HGDIOBJ(rgn.0));
}

unsafe fn paint_general(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() >= 9 {
        c.title(rows[0], text("preferences-lang-short"), in_r - px(dpi, 224));
        let lang = match state.draft.general.language {
            DisplayLanguage::SimplifiedChinese => "简体中文",
            DisplayLanguage::English => "English",
        };
        c.sel(Hit::LangSelect, lang);
        c.title(rows[1], text("preferences-autostart"), in_r - px(dpi, 56));
        c.title(
            rows[2],
            text("preferences-close-to-tray"),
            in_r - px(dpi, 56),
        );
        c.title(
            rows[3],
            text("preferences-fullscreen-dnd"),
            in_r - px(dpi, 224),
        );
        let fs = state.draft.shortcuts.fullscreen;
        let fs_key = match (fs.enabled, fs.scope) {
            (false, _) => "preferences-fullscreen-off",
            (true, Scope::GamesOnly) => "preferences-fullscreen-games",
            (true, Scope::AllFullscreen) => "preferences-fullscreen-all",
        };
        c.sel(Hit::FullscreenSelect, text(fs_key));
        c.title(
            rows[4],
            text("preferences-force-redaction"),
            in_r - px(dpi, 56),
        );
        c.title(
            rows[5],
            text("preferences-opacity-floor"),
            in_r - px(dpi, 56),
        );
        c.title(
            rows[6],
            text("preferences-ruler-defaults"),
            in_r - px(dpi, 350),
        );
        let kind_k = match state.draft.interactions.rulers.kind {
            Kind::Line => "preferences-ruler-line",
            Kind::Angle => "preferences-ruler-angle",
        };
        let vis_k = match state.draft.interactions.rulers.visibility {
            Visibility::Measuring => "preferences-ruler-vis-measuring",
            Visibility::Always => "preferences-ruler-vis-always",
            Visibility::Export => "preferences-ruler-vis-export",
        };
        c.sel(Hit::RulerKindSelect, text(kind_k));
        c.sel(Hit::RulerVisSelect, text(vis_k));
        if let Some(sw) = c.lay.rect_of(Hit::RulerSingleToggle) {
            let rc = rect(
                sw.left - px(dpi, 92),
                rows[6].top,
                sw.left - px(dpi, 8),
                rows[6].bottom,
            );
            draw_text(
                c.dc,
                c.fonts.small,
                rc,
                text("preferences-ruler-single"),
                MUTED,
                DT_RIGHT,
            );
        }

        c.title(
            rows[7],
            text("preferences-beautify-default"),
            in_r - px(dpi, 152),
        );
        c.btn(Hit::BeautifyConfig, text("preferences-config-detail"), TEXT);

        let wm_title = text("preferences-wm-row-title");
        c.title(rows[8], wm_title, in_r - px(dpi, 152));
        if state.draft.watermark.invisible.enabled {
            let wtw = measure_text(c.dc, c.fonts.body, wm_title);
            let irc = rect(
                c.in_l + wtw + px(dpi, 10),
                rows[8].top,
                in_r - px(dpi, 152),
                rows[8].bottom,
            );
            draw_text(
                c.dc,
                c.fonts.mono_sm,
                irc,
                text("preferences-wm-invisible-on"),
                SIGNAL,
                DT_LEFT,
            );
        }
        c.btn(Hit::WmConfig, text("preferences-config-detail"), TEXT);
    }
    if state.draft.watermark.enabled && rows.len() >= 11 {
        c.title(
            rows[9],
            text("preferences-wm-content-pos"),
            in_r - px(dpi, 350),
        );
        let pos = [
            "watermark-tile",
            "watermark-tl",
            "watermark-tr",
            "watermark-bl",
            "watermark-br",
            "watermark-bc",
        ];
        c.sel(
            Hit::WmPosSelect,
            text(pos[state.draft.watermark.position.min(5) as usize]),
        );
        c.title(
            rows[10],
            text("preferences-wm-text-style"),
            in_r - px(dpi, 360),
        );
        if let Some(rc) = c.lay.edit_of(EditSlot::WmSize) {
            c.field_lbl(rc, 44, "preferences-wm-size");
        }
        if let Some(rc) = c.lay.edit_of(EditSlot::WmOpacity) {
            c.field_lbl(rc, 62, "preferences-wm-opacity-pct");
        }
        if let Some(rc) = c.lay.rect_of(Hit::WmColorPick) {
            c.field_lbl(rc, 44, "preferences-wm-color");
        }
    }
    if state.draft.watermark.enabled && state.draft.watermark.position == 0 && rows.len() >= 12 {
        c.title(
            rows[11],
            text("preferences-wm-tile-spacing"),
            in_r - px(dpi, 360),
        );
        for (slot, key) in [
            (EditSlot::WmAngle, "preferences-wm-angle-short"),
            (EditSlot::WmStepX, "preferences-wm-step-x"),
            (EditSlot::WmStepY, "preferences-wm-step-y"),
        ] {
            if let Some(rc) = c.lay.edit_of(slot) {
                c.field_lbl(rc, 44, key);
            }
        }
    }
}

unsafe fn paint_interactions(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.is_empty() {
        return;
    }
    let dbl_k = match state.draft.interactions.pin_interaction.double_click_action {
        PinDoubleClickAction::Minify => "preferences-dblclick-minify-opt",
        PinDoubleClickAction::CopyAndClose => "preferences-dblclick-copy-close",
        PinDoubleClickAction::Close => "preferences-dblclick-close",
        PinDoubleClickAction::ToggleActualSize => "preferences-dblclick-actual-size",
        PinDoubleClickAction::None => "preferences-dblclick-none",
    };
    c.title(
        rows[0],
        text("preferences-dblclick-title"),
        in_r - px(dpi, 224),
    );
    c.sel(Hit::DblClickSelect, text(dbl_k));
}

unsafe fn paint_naming(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() < 7 {
        return;
    }
    c.title(
        rows[0],
        text("preferences-naming-preset"),
        in_r - px(dpi, 250),
    );
    c.sel(
        Hit::NamingPresetSelect,
        naming_preset_label(state.naming_preset_idx),
    );
    c.btn(
        Hit::NamingReset,
        text("preferences-shortcut-reset-short"),
        TEXT,
    );

    let titles = [
        "naming-save-template",
        "naming-drag-template",
        "naming-clipboard-template",
        "naming-title-length",
        "preferences-naming-vars",
        "preferences-preview",
    ];
    for (i, key) in titles.iter().enumerate() {
        c.title(rows[1 + i], text(key), in_r - px(dpi, 424));
    }
    for (i, chip) in NAMING_CHIPS.iter().enumerate() {
        if let Some(rc) = c.lay.rect_of(Hit::NamingChip(i)) {
            draw_text(c.dc, c.fonts.mono_sm, rc, chip, TEXT, DT_CENTER);
        }
    }
    let prc = rect(c.in_l + px(dpi, 120), rows[6].top, in_r, rows[6].bottom);
    draw_text(
        c.dc,
        c.fonts.mono,
        prc,
        &state.naming_preview,
        SIGNAL,
        DT_RIGHT,
    );
}
