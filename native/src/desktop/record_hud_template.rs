//! Stable HUD command IDs, Pin-Strip (`38 DIP` height, `28×28` icon slots) layout geometry,
//! tooltip mapping, and dialog template.
use super::*;

pub(in crate::desktop::record_entry::hud) const ID_GRIP: i32 = 21;
pub(in crate::desktop::record_entry::hud) const ID_DIM_READOUT: i32 = 22;
pub(in crate::desktop::record_entry::hud) const ID_FULLSCREEN: i32 = 23;
pub(in crate::desktop::record_entry::hud) const ID_FPS_15: i32 = 24;
pub(in crate::desktop::record_entry::hud) const ID_FPS_30: i32 = 25;
pub(in crate::desktop::record_entry::hud) const ID_FPS_60: i32 = 26;
pub(in crate::desktop::record_entry::hud) const ID_MODE_TRIM: i32 = 27;
pub(in crate::desktop::record_entry::hud) const ID_MODE_DIRECT: i32 = 28;
pub(in crate::desktop::record_entry::hud) const ID_DELAY_3S: i32 = 29;
pub(in crate::desktop::record_entry::hud) const ID_HINT_SUMMARY: i32 = 30;
pub(in crate::desktop::record_entry::hud) const ID_ACTIVE_READOUT: i32 = 31;
pub(in crate::desktop::record_entry::hud) const ID_REC_BOARD: i32 = 32;
pub(in crate::desktop::record_entry::hud) const ID_AUDIO_MUTE: i32 = 33;
pub(in crate::desktop::record_entry::hud) const ID_AUDIO_SYS: i32 = 34;
pub(in crate::desktop::record_entry::hud) const ID_AUDIO_MIC: i32 = 35;
pub(in crate::desktop::record_entry::hud) const ID_BURNIN_RIPPLE: i32 = 36;
pub(in crate::desktop::record_entry::hud) const ID_BURNIN_KEYS: i32 = 37;
pub(in crate::desktop::record_entry::hud) const ID_FOLLOW_CURSOR: i32 = 38;
pub(in crate::desktop::record_entry::hud) const ID_WEBCAM_PIP: i32 = 39;

pub(in crate::desktop::record_entry::hud) const PREPARE_W_DIP: i32 = 568;
pub(in crate::desktop::record_entry::hud) const PREPARE_H_DIP: i32 = 38;
pub(in crate::desktop::record_entry) const ACTIVE_W_DIP: i32 = 508;
pub(in crate::desktop::record_entry::hud) const ACTIVE_H_DIP: i32 = 38;
const SS_OWNERDRAW_STYLE: u32 = 0x0000_000D;

pub(in crate::desktop::record_entry::hud) const PREPARE_DIVIDERS: [i32; 4] = [84, 252, 366, 466];
pub(in crate::desktop::record_entry::hud) const ACTIVE_DIVIDERS: [i32; 2] = [144, 378];

pub(super) const PREPARE_RECTS: [(i32, i32, i32, i32, i32); 16] = [
    (ID_GRIP, 6, 5, 12, 28),
    (ID_MODE_TRIM, 20, 5, 28, 28),
    (ID_MODE_DIRECT, 50, 5, 28, 28),
    (ID_FPS_15, 92, 5, 30, 28),
    (ID_FPS_30, 124, 5, 30, 28),
    (ID_FPS_60, 156, 5, 30, 28),
    (ID_FULLSCREEN, 188, 5, 28, 28),
    (ID_FOLLOW_CURSOR, 218, 5, 28, 28),
    (ID_AUDIO_SYS, 260, 5, 28, 28),
    (ID_AUDIO_MIC, 290, 5, 40, 28),
    (ID_WEBCAM_PIP, 332, 5, 28, 28),
    (ID_BURNIN_RIPPLE, 374, 5, 28, 28),
    (ID_BURNIN_KEYS, 404, 5, 28, 28),
    (ID_DELAY_3S, 434, 5, 28, 28),
    (12, 472, 5, 60, 28),
    (2, 534, 5, 28, 28),
];

pub(in crate::desktop::record_entry::hud) const ACTIVE_RECTS: [(i32, i32, i32, i32, i32); 12] = [
    (ID_GRIP, 6, 5, 10, 28),
    (ID_ACTIVE_READOUT, 18, 5, 120, 28),
    (ID_FOLLOW_CURSOR, 150, 5, 28, 28),
    (ID_AUDIO_SYS, 180, 5, 28, 28),
    (ID_AUDIO_MIC, 210, 5, 42, 28),
    (ID_WEBCAM_PIP, 254, 5, 28, 28),
    (ID_BURNIN_RIPPLE, 284, 5, 28, 28),
    (ID_BURNIN_KEYS, 314, 5, 28, 28),
    (ID_REC_BOARD, 344, 5, 28, 28),
    (12, 384, 5, 28, 28),
    (13, 414, 5, 58, 28),
    (2, 474, 5, 28, 28),
];

pub(super) fn control_tooltips(active_rec: bool) -> [(i32, &'static str); 16] {
    let tr = ui_text::text;
    [
        (ID_MODE_TRIM, tr("record-mode-trim")),
        (ID_MODE_DIRECT, tr("record-direct-mp4")),
        (ID_FPS_15, "15 fps"),
        (ID_FPS_30, "30 fps"),
        (ID_FPS_60, "60 fps"),
        (ID_FULLSCREEN, tr("record-fullscreen")),
        (ID_FOLLOW_CURSOR, tr("record-follow-cursor")),
        (ID_AUDIO_SYS, tr("record-audio-short")),
        (ID_AUDIO_MIC, tr("record-audio-mic")),
        (ID_WEBCAM_PIP, tr("record-webcam-pip")),
        (ID_BURNIN_RIPPLE, tr("record-burnin-ripples")),
        (ID_BURNIN_KEYS, tr("record-burnin-keys")),
        (ID_DELAY_3S, tr("record-countdown-3s")),
        (ID_REC_BOARD, tr("record-board-btn")),
        (
            12,
            if active_rec {
                tr("record-pause")
            } else {
                tr("record-start-cta")
            },
        ),
        (13, tr("record-stop-hotkey")),
    ]
}

fn item_label(id: i32) -> &'static str {
    let tr = ui_text::text;
    match id {
        11 => "30 fps",
        14 => tr("record-audio-off"),
        15 => tr("record-hints"),
        18 => tr("record-hint-consent"),
        19 => tr("record-direct-mp4"),
        20 => tr("record-audio-mic"),
        ID_AUDIO_MUTE => tr("record-audio-mute-short"),
        ID_MODE_TRIM => tr("record-mode-trim-short"),
        ID_MODE_DIRECT => tr("record-mode-direct-short"),
        ID_FPS_15 => "15",
        ID_FPS_30 => "30",
        ID_FPS_60 => "60",
        ID_FULLSCREEN => tr("record-fullscreen"),
        ID_FOLLOW_CURSOR => tr("record-follow-cursor"),
        ID_AUDIO_SYS => tr("record-audio-sys-pill"),
        ID_AUDIO_MIC => tr("record-audio-mic-pill"),
        ID_WEBCAM_PIP => tr("record-webcam-pip"),
        ID_BURNIN_RIPPLE => tr("record-burnin-ripples"),
        ID_BURNIN_KEYS => tr("record-burnin-keys"),
        ID_DELAY_3S => tr("record-countdown-pill"),
        12 => tr("record-start"),
        2 => tr("common-cancel"),
        ID_REC_BOARD => tr("record-board-btn"),
        13 => tr("record-finish-cta"),
        _ => "",
    }
}

pub(in crate::desktop::record_entry) fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let text = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    let push =
        |v: &mut Vec<u16>, id: u16, class: u16, x: i16, y: i16, w: u16, h: u16, extra: u32| {
            if v.len() % 2 != 0 {
                v.push(0);
            }
            dw(v, WS_CHILD.0 | extra);
            dw(v, 0);
            v.extend([x as u16, y as u16, w, h, id, 0xffff, class]);
            text(v, item_label(i32::from(id)));
            v.push(0);
        };
    let (chk, bvis, bhid, svis) = (
        BS_CHECKBOX as u32,
        BS_OWNERDRAW as u32 | WS_VISIBLE.0 | WS_TABSTOP.0,
        BS_OWNERDRAW as u32 | WS_TABSTOP.0,
        SS_OWNERDRAW_STYLE | WS_VISIBLE.0,
    );
    let legacy: [(i32, u16, u32); 12] = [
        (10, 0x82, 0),
        (11, 0x80, 0),
        (14, 0x80, 0),
        (15, 0x80, chk),
        (17, 0x82, 0),
        (16, 0x82, 0),
        (18, 0x80, chk),
        (19, 0x80, chk),
        (20, 0x80, chk),
        (ID_DIM_READOUT, 0x82, SS_OWNERDRAW_STYLE),
        (ID_HINT_SUMMARY, 0x82, SS_OWNERDRAW_STYLE),
        (ID_AUDIO_MUTE, 0x80, bhid),
    ];
    let total = (legacy.len() + PREPARE_RECTS.len() + 3) as u16;
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);
    v.extend([total, 0, 0, 320, 38, 0, 0]);
    text(&mut v, ui_text::text("record-title"));
    v.push(9);
    text(&mut v, "Microsoft YaHei UI");
    for (id, class, extra) in legacy {
        push(&mut v, id as u16, class, -32, -32, 1, 1, extra);
    }
    for &(id, x, y, w, h) in &PREPARE_RECTS {
        push(
            &mut v,
            id as u16,
            if id == ID_GRIP { 0x82 } else { 0x80 },
            x as i16,
            y as i16,
            w as u16,
            h as u16,
            if id == ID_GRIP { svis } else { bvis },
        );
    }
    push(
        &mut v,
        ID_ACTIVE_READOUT as u16,
        0x82,
        18,
        5,
        120,
        28,
        SS_OWNERDRAW_STYLE,
    );
    push(&mut v, ID_REC_BOARD as u16, 0x80, 284, 5, 28, 28, bhid);
    push(&mut v, 13, 0x80, 354, 5, 58, 28, bhid);
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|w| u32::from(w[0]) | (u32::from(w[1]) << 16))
        .collect()
}

pub(in crate::desktop::record_entry::hud) fn outside(
    r: RECT,
    b: RECT,
    w: i32,
    h: i32,
) -> Option<(i32, i32)> {
    let [x, y, right, bottom] = [r.left, r.top, r.right, r.bottom].map(i64::from);
    let [l, t, rr, bb] = [b.left, b.top, b.right, b.bottom].map(i64::from);
    let (w, h) = (i64::from(w), i64::from(h));
    if w <= 0 || h <= 0 || w > rr - l || h > bb - t || x >= right || y >= bottom {
        return None;
    }
    let (ax, ay) = (x.clamp(l, rr - w), y.clamp(t, bb - h));
    [(ax, y - h), (ax, bottom), (x - w, ay), (right, ay)]
        .into_iter()
        .find(|&(x, y)| x >= l && y >= t && x + w <= rr && y + h <= bb)
        .map(|(x, y)| (x as i32, y as i32))
}

pub(super) unsafe fn place_group(h: HWND, rects: &[(i32, i32, i32, i32, i32)], hide: &[i32]) {
    let px = |d| modal_shell::px(h, d);
    for &(id, x, y, w, hgt) in rects {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            let _ = SetWindowPos(
                ctl,
                None,
                px(x),
                px(y),
                px(w).max(1),
                px(hgt).max(1),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
            );
            modal_shell::set_child_visible_quiet(ctl, true);
        }
    }
    for &id in hide {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            modal_shell::set_child_visible_quiet(ctl, false);
        }
    }
}
