//! Shared Graphite watermark sheet. Only a real export has a diagnostic lens
//! and an explicit action to change the default outside the Preferences draft.
use super::preferences_theme::px;
use crate::desktop::export::watermark::Settings as Mark;
use windows::Win32::Foundation::RECT;

pub(super) const WM_W: i32 = 620;
pub(super) const WM_H: i32 = 524;
pub(super) const VIS_CHIPS: [&str; 4] = ["{date}", "{time}", "{sourceApp}", "{width}x{height}"];
pub(super) const INV_CHIPS: [&str; 2] = ["{date}", "{time}"];
pub(super) const COLOR_PRESETS: [u32; 4] = [0xFFFFFF, 0xD9FF38, 0x38BDF8, 0xFB7185];
pub(super) const POS_KEYS: [&str; 6] = [
    "preferences-wm-pos-tile",
    "preferences-wm-pos-tl",
    "preferences-wm-pos-tr",
    "preferences-wm-pos-bl",
    "preferences-wm-pos-br",
    "preferences-wm-pos-bc",
];
pub(super) const ALG_KEYS: [&str; 3] = [
    "preferences-wm-alg-dct",
    "preferences-wm-alg-dwt",
    "preferences-wm-alg-lsb",
];
pub(super) const STR_KEYS: [&str; 3] = [
    "watermark-str-gentle",
    "watermark-str-standard",
    "watermark-str-robust",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WHit {
    Tab(usize),
    Close,
    Cancel,
    Confirm,
    SaveDefault,
    LensEye,
    LensXray,
    VisToggle,
    VisChip(usize),
    VisPos(usize),
    VisColorPreset(usize),
    VisColorCustom,
    InvToggle,
    InvAlg(usize),
    InvStr(usize),
    InvChip(usize),
    DetFile,
    DetClip,
    DetCopy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WSlot {
    VisPattern = 0,
    VisSize = 1,
    VisOpacity = 2,
    VisAngle = 3,
    VisStepX = 4,
    VisStepY = 5,
    InvPayload = 6,
    InvKey = 7,
    DetKey = 8,
    DetOut = 9,
}

impl WSlot {
    pub(super) const COUNT: usize = 10;
    pub(super) const ALL: [Self; Self::COUNT] = [
        Self::VisPattern,
        Self::VisSize,
        Self::VisOpacity,
        Self::VisAngle,
        Self::VisStepX,
        Self::VisStepY,
        Self::InvPayload,
        Self::InvKey,
        Self::DetKey,
        Self::DetOut,
    ];
    pub(super) fn id(self) -> i32 {
        640 + self as i32
    }
    pub(super) fn from_id(id: i32) -> Option<Self> {
        Self::ALL.get((id - 640) as usize).copied()
    }
    pub(super) fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::VisSize | Self::VisOpacity | Self::VisAngle | Self::VisStepX | Self::VisStepY
        )
    }
    pub(super) fn max_chars(self) -> usize {
        match self {
            Self::VisPattern | Self::InvPayload => 256,
            Self::InvKey | Self::DetKey => 128,
            Self::DetOut => otter_core::invisible_watermark::MAX_PAYLOAD_BYTES,
            Self::VisSize | Self::VisOpacity => 3,
            Self::VisAngle => 4,
            Self::VisStepX | Self::VisStepY => 7,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct WEditBox {
    pub(super) slot: WSlot,
    pub(super) box_rc: RECT,
    pub(super) edit_rc: RECT,
}

pub(super) struct WLayout {
    pub(super) header: RECT,
    pub(super) footer: RECT,
    pub(super) error: RECT,
    pub(super) sheet: RECT,
    pub(super) preview: Option<RECT>,
    pub(super) detect_card: Option<RECT>,
    pub(super) rows: Vec<RECT>,
    pub(super) hits: Vec<(WHit, RECT)>,
    pub(super) edits: Vec<WEditBox>,
}

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn add_edit(edits: &mut Vec<WEditBox>, slot: WSlot, box_rc: RECT, dpi: u32) {
    let pad = px(dpi, 8);
    let th = px(dpi, 17);
    let top = (box_rc.top + box_rc.bottom - th) / 2;
    edits.push(WEditBox {
        slot,
        box_rc,
        edit_rc: r(box_rc.left + pad, top, box_rc.right - pad, top + th),
    });
}

impl WLayout {
    pub(super) fn compute(tab: u8, mark: &Mark, client: RECT, dpi: u32) -> Self {
        Self::for_context(tab, mark, client, dpi, false)
    }

    pub(super) fn for_context(tab: u8, mark: &Mark, client: RECT, dpi: u32, export: bool) -> Self {
        let w = (client.right - client.left).max(1);
        let h = (client.bottom - client.top).max(1);
        let pad_x = px(dpi, 20);
        let pad_y = px(dpi, 14);
        let hdr_h = px(dpi, 48);
        let ftr_h = px(dpi, 52);
        let header = r(0, 0, w, hdr_h);
        let footer = r(0, h - ftr_h, w, h);

        let mut hits = Vec::with_capacity(32);
        let mut edits = Vec::with_capacity(6);
        let mut rows = Vec::with_capacity(6);

        let tab_h = px(dpi, 28);
        let tab_y = (hdr_h - tab_h) / 2;
        let mut tx = pad_x;
        for (i, tw_dip) in [68, 68, 82].iter().enumerate() {
            let tw = px(dpi, *tw_dip);
            hits.push((WHit::Tab(i), r(tx, tab_y, tx + tw, tab_y + tab_h)));
            tx += tw + px(dpi, 6);
        }
        let cs = px(dpi, 28);
        hits.push((WHit::Close, r(w - pad_x - cs, tab_y, w - pad_x, tab_y + cs)));

        let ctl_h = px(dpi, 30);
        let by = footer.top + (ftr_h - ctl_h) / 2;
        let mut right = w - pad_x;
        let mut button = |hit, width| {
            let left = right - px(dpi, width);
            hits.push((hit, r(left, by, right, by + ctl_h)));
            right = left - px(dpi, 8);
        };
        button(WHit::Confirm, if export { 126 } else { 96 });
        if export {
            button(WHit::SaveDefault, 116);
        }
        button(WHit::Cancel, 72);
        let error = r(pad_x, footer.top, right, footer.bottom);

        let sh_l = pad_x;
        let sh_r = w - pad_x;
        let sh_t = hdr_h + pad_y;
        let in_r = sh_r - px(dpi, 18);
        let sw_w = px(dpi, 38);
        let sw_h = px(dpi, 22);
        let seg_h = px(dpi, 28);
        let rh = px(dpi, 46);
        let cy = |row: RECT, ch: i32| row.top + ((row.bottom - row.top) - ch) / 2;
        let mut push_row = |y: &mut i32, h_px: i32| {
            let rc = r(sh_l, *y, sh_r, *y + h_px);
            rows.push(rc);
            *y += h_px;
            rc
        };

        let mut preview = None;
        let mut detect_card = None;
        let mut y = sh_t;

        match tab {
            0 => {
                let prev_h = px(dpi, 134);
                preview = Some(r(sh_l, y, sh_r, y + prev_h));
                y += prev_h;

                let r0 = push_row(&mut y, rh);
                hits.push((
                    WHit::VisToggle,
                    r(in_r - sw_w, cy(r0, sw_h), in_r, cy(r0, sw_h) + sw_h),
                ));

                let r1 = push_row(&mut y, rh);
                let chip_w = [48, 48, 80, 116];
                let chip_h = px(dpi, 24);
                let mut cx = in_r;
                for i in (0..VIS_CHIPS.len()).rev() {
                    let cw = px(dpi, chip_w[i]);
                    let ct = cy(r1, chip_h);
                    hits.push((WHit::VisChip(i), r(cx - cw, ct, cx, ct + chip_h)));
                    cx -= cw + px(dpi, 5);
                }
                let pat_r = cx - px(dpi, 4);
                let pat_w = px(dpi, 136);
                let pt = cy(r1, ctl_h);
                add_edit(
                    &mut edits,
                    WSlot::VisPattern,
                    r(pat_r - pat_w, pt, pat_r, pt + ctl_h),
                    dpi,
                );

                let r2 = push_row(&mut y, rh);
                let pt2 = cy(r2, seg_h);
                let mut px_r = in_r;
                for i in (0..6).rev() {
                    let pw = px(dpi, 50);
                    hits.push((WHit::VisPos(i), r(px_r - pw, pt2, px_r, pt2 + seg_h)));
                    px_r -= pw + px(dpi, 6);
                }

                let r3 = push_row(&mut y, rh);
                let dot = px(dpi, 24);
                let dt = cy(r3, dot);
                let mut col_r = in_r;
                let cust_rc = r(col_r - dot, dt, col_r, dt + dot);
                hits.push((WHit::VisColorCustom, cust_rc));
                col_r = cust_rc.left - px(dpi, 8);
                for i in (0..COLOR_PRESETS.len()).rev() {
                    hits.push((WHit::VisColorPreset(i), r(col_r - dot, dt, col_r, dt + dot)));
                    col_r -= dot + px(dpi, 6);
                }
                let nw = px(dpi, 54);
                let op_r = col_r - px(dpi, 10);
                let t3 = cy(r3, ctl_h);
                let op_rc = r(op_r - nw, t3, op_r, t3 + ctl_h);
                add_edit(&mut edits, WSlot::VisOpacity, op_rc, dpi);
                let sz_r = op_rc.left - px(dpi, 62);
                add_edit(
                    &mut edits,
                    WSlot::VisSize,
                    r(sz_r - nw, t3, sz_r, t3 + ctl_h),
                    dpi,
                );

                if mark.position == 0 {
                    let r4 = push_row(&mut y, rh);
                    let t4 = cy(r4, ctl_h);
                    let sy = r(in_r - nw, t4, in_r, t4 + ctl_h);
                    add_edit(&mut edits, WSlot::VisStepY, sy, dpi);
                    let sx_r = sy.left - px(dpi, 48);
                    let sx = r(sx_r - nw, t4, sx_r, t4 + ctl_h);
                    add_edit(&mut edits, WSlot::VisStepX, sx, dpi);
                    let ang_r = sx.left - px(dpi, 48);
                    add_edit(
                        &mut edits,
                        WSlot::VisAngle,
                        r(ang_r - nw, t4, ang_r, t4 + ctl_h),
                        dpi,
                    );
                }
            }
            1 => {
                if export {
                    let bottom = y + px(dpi, 158);
                    preview = Some(r(sh_l, y, sh_r, bottom));
                    let left = sh_l + px(dpi, 276);
                    let top = y + px(dpi, 25);
                    let mid = (left + in_r) / 2;
                    hits.push((WHit::LensEye, r(left, top, mid - px(dpi, 3), top + seg_h)));
                    hits.push((WHit::LensXray, r(mid + px(dpi, 3), top, in_r, top + seg_h)));
                    y = bottom;
                }
                let r0 = push_row(&mut y, rh);
                hits.push((
                    WHit::InvToggle,
                    r(in_r - sw_w, cy(r0, sw_h), in_r, cy(r0, sw_h) + sw_h),
                ));

                let r1 = push_row(&mut y, rh);
                let t1 = cy(r1, seg_h);
                let mut ax = in_r;
                for i in (0..3).rev() {
                    let aw = px(dpi, 96);
                    hits.push((WHit::InvAlg(i), r(ax - aw, t1, ax, t1 + seg_h)));
                    ax -= aw + px(dpi, 6);
                }

                let r2 = push_row(&mut y, rh);
                let t2 = cy(r2, seg_h);
                let mut sx = in_r;
                for i in (0..3).rev() {
                    let sw = px(dpi, 76);
                    hits.push((WHit::InvStr(i), r(sx - sw, t2, sx, t2 + seg_h)));
                    sx -= sw + px(dpi, 6);
                }

                let r3 = push_row(&mut y, rh);
                let ch_h = px(dpi, 24);
                let mut cx = in_r;
                for i in (0..INV_CHIPS.len()).rev() {
                    let cw = px(dpi, 50);
                    let ct = cy(r3, ch_h);
                    hits.push((WHit::InvChip(i), r(cx - cw, ct, cx, ct + ch_h)));
                    cx -= cw + px(dpi, 6);
                }
                let p_r = cx - px(dpi, 4);
                let t3 = cy(r3, ctl_h);
                add_edit(
                    &mut edits,
                    WSlot::InvPayload,
                    r(p_r - px(dpi, 260), t3, p_r, t3 + ctl_h),
                    dpi,
                );

                let r4 = push_row(&mut y, rh);
                let t4 = cy(r4, ctl_h);
                add_edit(
                    &mut edits,
                    WSlot::InvKey,
                    r(in_r - px(dpi, 372), t4, in_r, t4 + ctl_h),
                    dpi,
                );
            }
            _ => {
                let r0 = push_row(&mut y, rh);
                let t0 = cy(r0, ctl_h);
                add_edit(
                    &mut edits,
                    WSlot::DetKey,
                    r(in_r - px(dpi, 372), t0, in_r, t0 + ctl_h),
                    dpi,
                );

                let r1 = push_row(&mut y, rh);
                let t1 = cy(r1, ctl_h);
                let copy_rc = r(in_r - px(dpi, 88), t1, in_r, t1 + ctl_h);
                let clip_r = copy_rc.left - px(dpi, 8);
                let clip_rc = r(clip_r - px(dpi, 96), t1, clip_r, t1 + ctl_h);
                let file_r = clip_rc.left - px(dpi, 8);
                let file_rc = r(file_r - px(dpi, 108), t1, file_r, t1 + ctl_h);
                hits.push((WHit::DetFile, file_rc));
                hits.push((WHit::DetClip, clip_rc));
                hits.push((WHit::DetCopy, copy_rc));

                let card_h = px(dpi, 196);
                let rc = r(sh_l, y, sh_r, y + card_h);
                rows.push(rc);
                detect_card = Some(rc);
                let box_rc = r(
                    sh_l + px(dpi, 18),
                    rc.top + px(dpi, 42),
                    in_r,
                    rc.bottom - px(dpi, 16),
                );
                let p = px(dpi, 8);
                edits.push(WEditBox {
                    slot: WSlot::DetOut,
                    box_rc,
                    edit_rc: r(
                        box_rc.left + p,
                        box_rc.top + p,
                        box_rc.right - p,
                        box_rc.bottom - p,
                    ),
                });
                y += card_h;
            }
        }

        Self {
            header,
            footer,
            error,
            sheet: r(sh_l, sh_t, sh_r, y),
            preview,
            detect_card,
            rows,
            hits,
            edits,
        }
    }

    pub(super) fn rect_of(&self, target: WHit) -> Option<RECT> {
        self.hits
            .iter()
            .find(|(h, _)| *h == target)
            .map(|(_, rc)| *rc)
    }

    pub(super) fn edit_of(&self, slot: WSlot) -> Option<RECT> {
        self.edits.iter().find(|e| e.slot == slot).map(|e| e.box_rc)
    }

    pub(super) fn hit_test(&self, x: i32, y: i32) -> Option<WHit> {
        self.hits
            .iter()
            .rev()
            .find(|(_, rc)| x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom)
            .map(|(h, _)| *h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_sheet_reserves_error_footer_and_lens_without_covering_fields() {
        let mark = Mark {
            position: 0,
            ..Mark::default()
        };
        for dpi in [48, 96, 120, 144, 192] {
            let client = r(0, 0, px(dpi, WM_W), px(dpi, WM_H));
            for tab in 0..3 {
                let prefs = WLayout::compute(tab, &mark, client, dpi);
                assert!(prefs.rect_of(WHit::SaveDefault).is_none());
                assert!(prefs.rect_of(WHit::LensXray).is_none());
                let lay = WLayout::for_context(tab, &mark, client, dpi, true);
                let cancel = lay.rect_of(WHit::Cancel).unwrap();
                let save = lay.rect_of(WHit::SaveDefault).unwrap();
                let confirm = lay.rect_of(WHit::Confirm).unwrap();
                assert!(lay.sheet.bottom <= lay.footer.top, "tab {tab} @ {dpi}");
                assert!(lay.error.left < lay.error.right && lay.error.right < cancel.left);
                assert!(cancel.right < save.left && save.right < confirm.left);
                assert_eq!(lay.rect_of(WHit::LensEye).is_some(), tab == 1);
                assert_eq!(lay.rect_of(WHit::LensXray).is_some(), tab == 1);
                if tab == 1 {
                    let eye = lay.rect_of(WHit::LensEye).unwrap();
                    let xray = lay.rect_of(WHit::LensXray).unwrap();
                    let preview = lay.preview.unwrap();
                    assert!(eye.right < xray.left && eye.top >= preview.top);
                    assert!(xray.bottom <= preview.bottom && preview.bottom <= lay.rows[0].top);
                } else if tab == 2 {
                    let card = lay.detect_card.unwrap();
                    let output = lay.edit_of(WSlot::DetOut).unwrap();
                    assert!(card.top < output.top && output.bottom < card.bottom);
                }
            }
        }
    }

    #[test]
    fn preferences_watermark_modal_layout_fits_all_three_tabs_without_overlap() {
        assert_eq!(WSlot::VisStepX.max_chars(), "1000000".len());
        for dpi in [96, 120, 144, 192] {
            let client = r(0, 0, px(dpi, WM_W), px(dpi, WM_H));
            let mut mark = Mark::default();
            // Tab 0 (Tile mode): preview + 5 rows + 6 edits (pattern, size, opacity, angle, stepX, stepY).
            mark.position = 0;
            let t0_tile = WLayout::compute(0, &mark, client, dpi);
            assert!(t0_tile.preview.is_some());
            assert_eq!(t0_tile.rows.len(), 5);
            assert_eq!(t0_tile.edits.len(), 6);
            assert!(t0_tile.sheet.bottom <= t0_tile.footer.top);
            assert!(t0_tile.rect_of(WHit::VisToggle).is_some());
            assert!(t0_tile.rect_of(WHit::VisColorCustom).is_some());

            // Tab 0 (Corner badge mode): preview + 4 rows + 3 edits (hides tile geometry row).
            mark.position = 4;
            let t0_badge = WLayout::compute(0, &mark, client, dpi);
            assert_eq!(t0_badge.rows.len(), 4);
            assert_eq!(t0_badge.edits.len(), 3);
            assert!(t0_badge.sheet.bottom <= t0_badge.footer.top);

            // Tab 1 (Invisible): 5 rows + 2 edits (payload + passkey) + algorithm & strength pills.
            let t1 = WLayout::compute(1, &mark, client, dpi);
            assert!(t1.preview.is_none());
            assert_eq!(t1.rows.len(), 5);
            assert_eq!(t1.edits.len(), 2);
            assert!(t1.sheet.bottom <= t1.footer.top);
            assert!(t1.rect_of(WHit::InvToggle).is_some());
            assert!(t1.rect_of(WHit::InvAlg(2)).is_some());
            assert!(t1.rect_of(WHit::InvStr(2)).is_some());

            // Tab 2 (Detect): key row + source buttons row + result card.
            let t2 = WLayout::compute(2, &mark, client, dpi);
            assert!(t2.detect_card.is_some());
            assert_eq!(t2.edits.len(), 2);
            assert!(t2.edit_of(WSlot::DetOut).is_some());
            assert!(t2.sheet.bottom <= t2.footer.top);
            assert!(t2.rect_of(WHit::DetFile).is_some());
            assert!(t2.rect_of(WHit::DetClip).is_some());
            assert!(t2.rect_of(WHit::DetCopy).is_some());
        }
    }
}
