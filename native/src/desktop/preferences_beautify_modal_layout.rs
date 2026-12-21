//! Unified single-sheet Loom-obsidian layout geometry, hit targets, and localized labels for
//! `Otter.PrefsBeautifyModal` (`580 × 504` DIP, matching `Otter.PreferencesWindow` chrome 1:1).
use super::{
    pin_layer_tree_paint::gdi_rgb,
    preferences_theme::{px, LINE},
};
use crate::{
    app_settings_document::{
        BeautifyPresets, BeautifySavedTemplate, SavedHeader, SavedRatio, BACKGROUNDS,
        MAX_BEAUTIFY_PRESETS,
    },
    ui_text::text,
};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        },
    },
};

pub(super) const MOD_W: i32 = 580;
pub(super) const MOD_H: i32 = 546;
pub(super) const RATIOS: [SavedRatio; 5] = [
    SavedRatio::Auto,
    SavedRatio::Landscape,
    SavedRatio::Classic,
    SavedRatio::Square,
    SavedRatio::Portrait,
];
pub(super) const HEADERS: [SavedHeader; 3] =
    [SavedHeader::None, SavedHeader::Mac, SavedHeader::Windows];

pub(super) unsafe fn apply_dwm(hwnd: HWND) {
    let dark: BOOL = true.into();
    let corner = DWMWCP_ROUND.0 as u32;
    let border = gdi_rgb(LINE).0;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&dark as *const BOOL).cast(),
        size_of::<BOOL>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        (&border as *const u32).cast(),
        size_of::<u32>() as u32,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MHit {
    Close,
    Cancel,
    Confirm,
    Preset(usize),
    PresetAdd,
    PresetDel,
    Enable,
    AutoBalance,
    BgSwatch(usize),
    ColorA,
    ColorB,
    Ratio(usize),
    Header(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MSlot {
    Padding = 0,
    Radius = 1,
    Strength = 2,
}

impl MSlot {
    pub(super) const ALL: [Self; 3] = [Self::Padding, Self::Radius, Self::Strength];
    pub(super) fn id(self) -> i32 {
        620 + self as i32
    }
    pub(super) fn from_id(id: i32) -> Option<Self> {
        Self::ALL.get((id - 620) as usize).copied()
    }
}

pub(in crate::desktop::preferences_dialog) fn default_template() -> BeautifySavedTemplate {
    BeautifySavedTemplate {
        enabled: true,
        background: "sunset".into(),
        ratio: SavedRatio::Auto,
        padding: 48,
        radius: 16,
        strength: 35,
        header: SavedHeader::None,
        colors: [[255, 126, 95], [254, 180, 123]],
    }
}

pub(in crate::desktop::preferences_dialog) fn ratio_label(ratio: SavedRatio) -> &'static str {
    match ratio {
        SavedRatio::Auto => text("preferences-beautify-ratio-auto"),
        SavedRatio::Landscape => "16:9",
        SavedRatio::Classic => "4:3",
        SavedRatio::Square => "1:1",
        SavedRatio::Portrait => "9:16",
    }
}

pub(super) fn header_short_label(header: SavedHeader) -> &'static str {
    match header {
        SavedHeader::None => text("preferences-beautify-header-none-short"),
        SavedHeader::Mac => "macOS",
        SavedHeader::Windows => "Windows",
    }
}

pub(super) struct MLayout {
    pub(super) header: RECT,
    pub(super) title_pill: RECT,
    pub(super) preset_bar: RECT,
    pub(super) preview: RECT,
    pub(super) sheet: RECT,
    pub(super) footer: RECT,
    pub(super) rows: [RECT; 5],
    pub(super) custom_sep_x: Option<i32>,
    hits: Vec<(MHit, RECT)>,
    pub(super) edit_boxes: [(MSlot, RECT, RECT); 3],
}

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

impl MLayout {
    pub(super) fn compute(
        tpl: &BeautifySavedTemplate,
        presets: &BeautifyPresets,
        client: RECT,
        dpi: u32,
    ) -> Self {
        let w = (client.right - client.left).max(1);
        let h = (client.bottom - client.top).max(1);
        let pad_x = px(dpi, 20);
        let pad_y = px(dpi, 14);
        let hdr_h = px(dpi, 48);
        let ftr_h = px(dpi, 52);
        let header = r(0, 0, w, hdr_h);
        let footer = r(0, h - ftr_h, w, h);

        let pill_h = px(dpi, 28);
        let pill_y = (hdr_h - pill_h) / 2;
        let title_pill = r(pad_x, pill_y, pad_x + px(dpi, 118), pill_y + pill_h);

        let sh_t = hdr_h + pad_y;
        let bar_h = px(dpi, 42);
        let preset_bar = r(pad_x, sh_t, w - pad_x, sh_t + bar_h);
        let prev_h = px(dpi, 136);
        let preview = r(
            pad_x,
            preset_bar.bottom,
            w - pad_x,
            preset_bar.bottom + prev_h,
        );
        let rh = px(dpi, 46);
        let bg_h = px(dpi, 50);
        let r0_t = preview.bottom;
        let r1_t = r0_t + rh;
        let r2_t = r1_t + bg_h;
        let r3_t = r2_t + rh;
        let r4_t = r3_t + rh;
        let rows = [
            r(pad_x, r0_t, w - pad_x, r1_t),
            r(pad_x, r1_t, w - pad_x, r2_t),
            r(pad_x, r2_t, w - pad_x, r3_t),
            r(pad_x, r3_t, w - pad_x, r4_t),
            r(pad_x, r4_t, w - pad_x, r4_t + rh),
        ];
        let sheet = r(pad_x, sh_t, w - pad_x, rows[4].bottom);
        let in_l = sheet.left + px(dpi, 14);
        let in_r = sheet.right - px(dpi, 18);
        let ctl_h = px(dpi, 30);
        let sw_w = px(dpi, 38);
        let sw_h = px(dpi, 22);
        let cy = |row: RECT, ch: i32| row.top + ((row.bottom - row.top) - ch) / 2;

        let mut hits = Vec::with_capacity(38);
        let cs = px(dpi, 28);
        hits.push((
            MHit::Close,
            r(w - pad_x - cs, pill_y, w - pad_x, pill_y + cs),
        ));
        let by = footer.top + (ftr_h - ctl_h) / 2;
        let ok_w = px(dpi, 96);
        let ca_w = px(dpi, 72);
        let ok_rc = r(w - pad_x - ok_w, by, w - pad_x, by + ctl_h);
        let ca_r = ok_rc.left - px(dpi, 8);
        hits.push((MHit::Cancel, r(ca_r - ca_w, by, ca_r, by + ctl_h)));
        hits.push((MHit::Confirm, ok_rc));

        // Preset slot strip above preview
        let p_h = px(dpi, 26);
        let p_y = cy(preset_bar, p_h);
        let gap_p = px(dpi, 5);
        let add_w = px(dpi, 26);
        let del_w = px(dpi, 26);
        let show_del = !presets.active_slot().is_builtin() && presets.slots.len() > 1;
        let show_add = presets.slots.len() < MAX_BEAUTIFY_PRESETS;
        let mut right_bound = sheet.right - px(dpi, 14);
        if show_del {
            hits.push((
                MHit::PresetDel,
                r(right_bound - del_w, p_y, right_bound, p_y + p_h),
            ));
            right_bound -= del_w + gap_p;
        }
        if show_add {
            hits.push((
                MHit::PresetAdd,
                r(right_bound - add_w, p_y, right_bound, p_y + p_h),
            ));
            right_bound -= add_w + gap_p;
        }
        let n = presets.slots.len().max(1);
        let avail = (right_bound - in_l - gap_p * (n as i32 - 1)).max(n as i32 * px(dpi, 48));
        let chip_w = (avail / n as i32).min(px(dpi, 108));
        let mut px_cur = in_l;
        for i in 0..presets.slots.len() {
            hits.push((MHit::Preset(i), r(px_cur, p_y, px_cur + chip_w, p_y + p_h)));
            px_cur += chip_w + gap_p;
        }

        // Row 0: Enable switch + Auto-Balance pill
        let y0 = cy(rows[0], sw_h);
        hits.push((MHit::Enable, r(in_r - sw_w, y0, in_r, y0 + sw_h)));
        let bal_h = px(dpi, 26);
        let bal_y = cy(rows[0], bal_h);
        let bal_w = px(dpi, 114);
        let bal_r = in_r - sw_w - px(dpi, 12);
        hits.push((
            MHit::AutoBalance,
            r(bal_r - bal_w, bal_y, bal_r, bal_y + bal_h),
        ));

        // Row 1: 10 background gradient swatches (+ inline custom start/end color swatches)
        let dot = px(dpi, 24);
        let gap = px(dpi, 6);
        let y1 = cy(rows[1], dot);
        let mut right_cursor = in_r;
        let mut custom_sep_x = None;
        if tpl.background == "custom" {
            let cb = r(right_cursor - dot, y1, right_cursor, y1 + dot);
            let ca_r = cb.left - gap;
            let ca = r(ca_r - dot, y1, ca_r, y1 + dot);
            hits.push((MHit::ColorA, ca));
            hits.push((MHit::ColorB, cb));
            custom_sep_x = Some(ca.left - px(dpi, 7));
            right_cursor = ca.left - px(dpi, 14);
        }
        for i in (0..BACKGROUNDS.len()).rev() {
            let rc = r(right_cursor - dot, y1, right_cursor, y1 + dot);
            hits.push((MHit::BgSwatch(i), rc));
            right_cursor -= dot + gap;
        }

        // Row 2: 5 Loom aspect-ratio segmented pills
        let seg_h = px(dpi, 28);
        let y2 = cy(rows[2], seg_h);
        let rat_w = [56, 48, 44, 44, 48];
        let mut rx = in_r;
        for i in (0..RATIOS.len()).rev() {
            let rw = px(dpi, rat_w[i]);
            hits.push((MHit::Ratio(i), r(rx - rw, y2, rx, y2 + seg_h)));
            rx -= rw + px(dpi, 6);
        }

        // Row 3: 3 Loom window-header segmented pills
        let y3 = cy(rows[3], seg_h);
        let hdr_w = [52, 68, 76];
        let mut hx = in_r;
        for i in (0..HEADERS.len()).rev() {
            let hw = px(dpi, hdr_w[i]);
            hits.push((MHit::Header(i), r(hx - hw, y3, hx, y3 + seg_h)));
            hx -= hw + px(dpi, 6);
        }

        // Row 4: Padding / Radius / Shadow numeric fields
        let y4 = cy(rows[4], ctl_h);
        let nw = px(dpi, 60);
        let inset = |b: RECT| {
            let th = px(dpi, 17);
            let top = (b.top + b.bottom - th) / 2;
            r(b.left + px(dpi, 6), top, b.right - px(dpi, 6), top + th)
        };
        let b_str = r(in_r - nw, y4, in_r, y4 + ctl_h);
        let rad_r = b_str.left - px(dpi, 54);
        let b_rad = r(rad_r - nw, y4, rad_r, y4 + ctl_h);
        let pad_r = b_rad.left - px(dpi, 54);
        let b_pad = r(pad_r - nw, y4, pad_r, y4 + ctl_h);
        let edit_boxes = [
            (MSlot::Padding, b_pad, inset(b_pad)),
            (MSlot::Radius, b_rad, inset(b_rad)),
            (MSlot::Strength, b_str, inset(b_str)),
        ];

        Self {
            header,
            title_pill,
            preset_bar,
            preview,
            sheet,
            footer,
            rows,
            custom_sep_x,
            hits,
            edit_boxes,
        }
    }

    pub(super) fn rect_of(&self, target: MHit) -> Option<RECT> {
        self.hits
            .iter()
            .find(|(h, _)| *h == target)
            .map(|(_, rc)| *rc)
    }

    pub(super) fn hit_test(&self, x: i32, y: i32) -> Option<MHit> {
        self.hits
            .iter()
            .rev()
            .find(|(_, rc)| x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom)
            .map(|(h, _)| *h)
    }
}
