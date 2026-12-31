//! Two compact pure-local Vault Markdown direct export rows at the bottom of `Preferences -> Naming`.
//! Zero declarative prose: directory + browse button, preset pills + template field + `PNG | WebP`.
use super::{
    preferences_layout::{EditPlacement, EditSlot, Hit, Layout, PrefsState},
    preferences_paint_tabs_text::{rect, TabTextCtx},
    preferences_theme::*,
};
use crate::ui_text::text;
use otter_core::wave3_prefs::{VaultImageFormat, VAULT_PRESET_MARKDOWN, VAULT_PRESET_OBSIDIAN};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::Gdi::DT_CENTER;

fn edit_inset(box_rc: RECT, dpi: u32) -> RECT {
    let pad = px(dpi, 8);
    let text_h = px(dpi, 17);
    let top = (box_rc.top + box_rc.bottom - text_h) / 2;
    rect(box_rc.left + pad, top, box_rc.right - pad, top + text_h)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_rows(
    dpi: u32,
    sheet_l: i32,
    y: &mut i32,
    sheet_r: i32,
    in_r: i32,
    rh: i32,
    rows: &mut Vec<RECT>,
    hits: &mut Vec<(Hit, RECT)>,
    edits: &mut Vec<EditPlacement>,
) {
    let ctl_h = px(dpi, 30);
    let gap = px(dpi, 6);
    let cy = |row: RECT, ch: i32| row.top + ((row.bottom - row.top) - ch) / 2;
    let mut push_row = || {
        let rc = rect(sheet_l, *y, sheet_r, *y + rh);
        rows.push(rc);
        *y += rh;
        rc
    };

    // Row 7: [Vault Directory EDIT] [Browse]
    let r_dir = push_row();
    let browse_w = px(dpi, 66);
    let browse_rc = rect(
        in_r - browse_w,
        cy(r_dir, ctl_h),
        in_r,
        cy(r_dir, ctl_h) + ctl_h,
    );
    hits.push((Hit::VaultBrowse, browse_rc));
    let dir_r = browse_rc.left - gap;
    let dir_w = px(dpi, 338);
    let dir_box = rect(
        dir_r - dir_w,
        cy(r_dir, ctl_h),
        dir_r,
        cy(r_dir, ctl_h) + ctl_h,
    );
    edits.push(EditPlacement {
        slot: EditSlot::VaultDir,
        box_rc: dir_box,
        edit_rc: edit_inset(dir_box, dpi),
        visible: true,
    });

    // Row 8: [Obsidian pill] [MD pill] [Template EDIT] [PNG] [WebP]
    let r_tpl = push_row();
    let fmt_w = px(dpi, 46);
    let webp_rc = rect(
        in_r - fmt_w,
        cy(r_tpl, ctl_h),
        in_r,
        cy(r_tpl, ctl_h) + ctl_h,
    );
    let png_r = webp_rc.left;
    let png_rc = rect(
        png_r - fmt_w,
        cy(r_tpl, ctl_h),
        png_r,
        cy(r_tpl, ctl_h) + ctl_h,
    );
    hits.push((Hit::VaultFmtWebp, webp_rc));
    hits.push((Hit::VaultFmtPng, png_rc));

    let tpl_r = png_rc.left - gap;
    let tpl_w = px(dpi, 224);
    let tpl_box = rect(
        tpl_r - tpl_w,
        cy(r_tpl, ctl_h),
        tpl_r,
        cy(r_tpl, ctl_h) + ctl_h,
    );
    edits.push(EditPlacement {
        slot: EditSlot::VaultTemplate,
        box_rc: tpl_box,
        edit_rc: edit_inset(tpl_box, dpi),
        visible: true,
    });

    let pill_h = px(dpi, 24);
    let pill_y = cy(r_tpl, pill_h);
    let md_r = tpl_box.left - gap;
    let md_w = px(dpi, 54);
    let md_rc = rect(md_r - md_w, pill_y, md_r, pill_y + pill_h);
    let obs_r = md_rc.left - px(dpi, 4);
    let obs_w = px(dpi, 68);
    let obs_rc = rect(obs_r - obs_w, pill_y, obs_r, pill_y + pill_h);
    hits.push((Hit::VaultPresetMarkdown, md_rc));
    hits.push((Hit::VaultPresetObsidian, obs_rc));
}

pub(super) unsafe fn paint_d2d(
    rt: &ID2D1DCRenderTarget,
    state: &PrefsState,
    lay: &Layout,
    is_hot: &dyn Fn(Hit) -> bool,
) {
    let dpi = lay.dpi;
    let vault = &state.draft.runtime_prefs.vault_export;
    if let Some(rc) = lay.rect_of(Hit::VaultBrowse) {
        draw_button_chrome(
            rt,
            rc,
            BtnKind::Secondary,
            is_hot(Hit::VaultBrowse),
            false,
            dpi,
        );
    }
    for (hit, preset) in [
        (Hit::VaultPresetObsidian, VAULT_PRESET_OBSIDIAN),
        (Hit::VaultPresetMarkdown, VAULT_PRESET_MARKDOWN),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = if vault.template == preset {
                BtnKind::TabActive
            } else {
                BtnKind::Chip
            };
            draw_button_chrome(rt, rc, kind, is_hot(hit), false, dpi);
        }
    }
    if let (Some(first), Some(last)) = (
        lay.rect_of(Hit::VaultFmtPng),
        lay.rect_of(Hit::VaultFmtWebp),
    ) {
        draw_segment_track(
            rt,
            RECT {
                right: last.right,
                ..first
            },
            dpi,
        );
    }
    for (hit, fmt) in [
        (Hit::VaultFmtPng, VaultImageFormat::Png),
        (Hit::VaultFmtWebp, VaultImageFormat::Webp),
    ] {
        if let Some(rc) = lay.rect_of(hit) {
            let kind = BtnKind::Segment(vault.format == fmt);
            draw_button_chrome(rt, rc, kind, is_hot(hit), false, dpi);
        }
    }
}

pub(super) unsafe fn paint_text(c: &TabTextCtx<'_>, state: &PrefsState) {
    let (dpi, rows, in_r) = (c.dpi, &c.lay.rows, c.in_r);
    if rows.len() < 9 {
        return;
    }
    let vault = &state.draft.runtime_prefs.vault_export;
    c.title(rows[7], text("preferences-vault-dir"), in_r - px(dpi, 424));
    c.btn(Hit::VaultBrowse, text("preferences-vault-browse"), TEXT);

    c.title(
        rows[8],
        text("preferences-vault-template"),
        in_r - px(dpi, 470),
    );
    for (hit, key, active) in [
        (
            Hit::VaultPresetObsidian,
            "preferences-vault-preset-obsidian",
            vault.template == VAULT_PRESET_OBSIDIAN,
        ),
        (
            Hit::VaultPresetMarkdown,
            "preferences-vault-preset-markdown",
            vault.template == VAULT_PRESET_MARKDOWN,
        ),
    ] {
        if let Some(rc) = c.lay.rect_of(hit) {
            draw_text(
                c.dc,
                c.fonts.small,
                rc,
                text(key),
                if active { SIGNAL } else { MUTED },
                DT_CENTER,
            );
        }
    }
    c.btn(
        Hit::VaultFmtPng,
        text("preferences-vault-fmt-png"),
        segment_ink(vault.format == VaultImageFormat::Png),
    );
    c.btn(
        Hit::VaultFmtWebp,
        text("preferences-vault-fmt-webp"),
        segment_ink(vault.format == VaultImageFormat::Webp),
    );
}

pub(super) fn handle_hit(state: &mut PrefsState, hit: Hit) -> Option<EditSlot> {
    let vault = &mut state.draft.runtime_prefs.vault_export;
    match hit {
        Hit::VaultPresetObsidian => {
            vault.template = VAULT_PRESET_OBSIDIAN.to_owned();
            Some(EditSlot::VaultTemplate)
        }
        Hit::VaultPresetMarkdown => {
            vault.template = VAULT_PRESET_MARKDOWN.to_owned();
            Some(EditSlot::VaultTemplate)
        }
        Hit::VaultFmtPng => {
            vault.format = VaultImageFormat::Png;
            None
        }
        Hit::VaultFmtWebp => {
            vault.format = VaultImageFormat::Webp;
            None
        }
        _ => None,
    }
}

pub(super) unsafe fn browse_folder(hwnd: HWND) -> windows::core::Result<Option<String>> {
    super::super::session_asset_dialog::choose_path(hwnd, text("preferences-vault-browse-title"))?
        .map(|p| {
            p.into_os_string()
                .into_string()
                .map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))
        })
        .transpose()
}
