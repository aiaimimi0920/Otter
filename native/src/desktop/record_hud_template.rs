//! The strip has exactly one set of child rectangles, shared by all four phases.
use super::*;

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
pub(in crate::desktop::record_entry::hud) const ID_AUTO_ZOOM: i32 = 40;

pub(in crate::desktop::record_entry::hud) const ID_MORE: i32 = 41;
pub(in crate::desktop::record_entry::hud) const ID_REGION: i32 = 42;
pub(in crate::desktop::record_entry) const STRIP_W_DIP: i32 = 588;
pub(super) const STRIP_H_DIP: i32 = 40;
pub(in crate::desktop::record_entry::hud) const STRIP_DIVIDERS: [i32; 2] = [218, 481];
pub(in crate::desktop::record_entry::hud) const STRIP_RECTS: [(i32, i32, i32, i32, i32); 13] = [
    (ID_DIM_READOUT, 6, 6, 104, 28),
    (ID_ACTIVE_READOUT, 114, 6, 98, 28),
    (ID_FOLLOW_CURSOR, 224, 6, 28, 28),
    (ID_AUDIO_SYS, 254, 6, 28, 28),
    (ID_AUDIO_MIC, 284, 6, 42, 28),
    (ID_WEBCAM_PIP, 328, 6, 28, 28),
    (ID_BURNIN_RIPPLE, 358, 6, 28, 28),
    (ID_BURNIN_KEYS, 388, 6, 28, 28),
    (ID_REC_BOARD, 418, 6, 28, 28),
    (ID_MORE, 448, 6, 28, 28),
    (12, 486, 6, 32, 28),
    (13, 522, 6, 28, 28),
    (2, 554, 6, 28, 28),
];

pub(super) fn control_tooltips(s: &Hud) -> [(i32, &'static str); 13] {
    let tr = ui_text::text;
    let phase = s.phase();
    let follow = if !phase.live() {
        "record-follow-cursor"
    } else if !s.flags.follow_enabled.load(Ordering::Acquire) {
        "record-hud-follow-off"
    } else if s.flags.follow_locked.load(Ordering::Acquire) {
        "record-hud-unlock"
    } else {
        "record-hud-lock"
    };
    let microphone = if !phase.live() {
        "record-audio-mic"
    } else if !s.flags.effective_audio_sources().microphone {
        "record-hud-mic-off"
    } else if s.flags.live_mix.is_mic_muted() {
        "record-hud-unmute"
    } else {
        "record-hud-mute"
    };
    [
        (ID_DIM_READOUT, tr("record-hud-size")),
        (ID_ACTIVE_READOUT, tr("record-hud-output")),
        (ID_FOLLOW_CURSOR, tr(follow)),
        (ID_AUDIO_SYS, tr("record-audio-short")),
        (ID_AUDIO_MIC, tr(microphone)),
        (ID_WEBCAM_PIP, tr("record-webcam-pip")),
        (ID_BURNIN_RIPPLE, tr("record-burnin-ripples")),
        (ID_BURNIN_KEYS, tr("record-burnin-keys")),
        (ID_MORE, tr("record-hud-more")),
        (ID_REC_BOARD, tr("record-board-btn")),
        (
            12,
            tr(match phase {
                Phase::Ready if s.ui.countdown_enabled.get() => "record-hud-delay-start",
                Phase::Ready => "record-start-cta",
                Phase::Countdown => "record-hud-cancel-delay",
                Phase::Recording => "record-hud-pause",
                Phase::Paused => "record-hud-resume",
            }),
        ),
        (13, tr("record-hud-finish")),
        (
            2,
            tr(if phase.live() {
                "record-hud-discard"
            } else {
                "record-hud-cancel"
            }),
        ),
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
        ID_DIM_READOUT => tr("record-hud-size"),
        ID_ACTIVE_READOUT => tr("record-hud-output"),
        ID_MORE => tr("record-hud-more"),
        ID_MODE_TRIM => tr("record-mode-trim-short"),
        ID_MODE_DIRECT => tr("record-mode-direct-short"),
        ID_AUTO_ZOOM => tr("record-auto-zoom"),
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
    let (chk, bvis, bhid) = (
        BS_CHECKBOX as u32,
        BS_OWNERDRAW as u32 | WS_VISIBLE.0 | WS_TABSTOP.0,
        BS_PUSHBUTTON as u32,
    );
    // Non-visual command handles preserve the owned-button provenance checks.
    let legacy = [
        (10, 0x82, 0),
        (11, 0x80, 0),
        (14, 0x80, 0),
        (15, 0x80, chk),
        (17, 0x82, 0),
        (16, 0x82, 0),
        (18, 0x80, chk),
        (19, 0x80, chk),
        (20, 0x80, chk),
        (ID_HINT_SUMMARY, 0x82, 0),
        (ID_AUDIO_MUTE, 0x80, bhid),
        (ID_FULLSCREEN, 0x80, bhid),
        (ID_MODE_TRIM, 0x80, bhid),
        (ID_MODE_DIRECT, 0x80, bhid),
        (ID_FPS_15, 0x80, bhid),
        (ID_FPS_30, 0x80, bhid),
        (ID_FPS_60, 0x80, bhid),
        (ID_DELAY_3S, 0x80, bhid),
        (ID_AUTO_ZOOM, 0x80, bhid),
    ];
    let total = (legacy.len() + STRIP_RECTS.len()) as u16;
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);
    v.extend([total, 0, 0, 320, STRIP_H_DIP as u16, 0, 0]);
    text(&mut v, ui_text::text("record-title"));
    v.push(9);
    text(&mut v, "Microsoft YaHei UI");
    for (id, class, extra) in legacy {
        push(&mut v, id as u16, class, -32, -32, 1, 1, extra);
    }
    for &(id, x, y, w, h) in &STRIP_RECTS {
        push(
            &mut v, id as u16, 0x80, x as i16, y as i16, w as u16, h as u16, bvis,
        );
    }
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|w| u32::from(w[0]) | (u32::from(w[1]) << 16))
        .collect()
}

pub(super) unsafe fn place_strip(h: HWND) {
    let px = |d| modal_shell::px(h, d);
    for &(id, x, y, w, hgt) in &STRIP_RECTS {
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
        }
    }
}
