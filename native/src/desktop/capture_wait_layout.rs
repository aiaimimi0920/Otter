//! Right-angle dark-glass layout & smart monitor/region placement for capture & video-processing wait dialogs.
use crate::desktop::modal_shell;
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        DrawTextW, GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, SelectObject, SetBkMode,
        SetTextColor, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HGDIOBJ,
        MONITORINFO, MONITOR_DEFAULTTONEAREST, TRANSPARENT,
    },
    UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
};

pub(super) const CARDS: [[i32; 4]; 1] = [[10, 28, 192, 36]];
const SS_OWNERDRAW_STYLE: u32 = 0x0000_000D;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scene {
    Capture,
    Video,
}

impl Scene {
    pub(super) fn keys(self) -> (&'static str, &'static str) {
        match self {
            Self::Capture => ("capture-wait-title", "capture-wait-progress"),
            Self::Video => ("record-wait-title", "record-wait-progress"),
        }
    }
}

pub(super) fn template() -> Vec<u32> {
    template_for(Scene::Capture)
}

pub(super) fn template_for(scene: Scene) -> Vec<u32> {
    fn text(data: &mut Vec<u16>, value: &str) {
        data.extend(value.encode_utf16());
        data.push(0);
    }
    fn word(data: &mut Vec<u16>, value: u32) {
        data.extend([value as u16, (value >> 16) as u16]);
    }
    let mut data = Vec::new();
    word(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32,
    );
    word(&mut data, (WS_EX_TOPMOST | WS_EX_TOOLWINDOW).0);
    let (title_key, progress_key) = scene.keys();
    let title = crate::ui_text::text(title_key);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let items: &[(u16, u16, u32, u16, u16, u16, u16, &str)] = &[
        (
            modal_shell::TITLE_ID,
            0x82,
            SS_OWNERDRAW_STYLE,
            0,
            0,
            184,
            24,
            title,
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 188, 4, 20, 16, ""),
        (
            103,
            0x82,
            SS_OWNERDRAW_STYLE,
            16,
            37,
            128,
            18,
            crate::ui_text::text(progress_key),
        ),
        (
            2,
            0x80,
            btn,
            148,
            37,
            48,
            18,
            crate::ui_text::text("common-cancel"),
        ),
    ];
    data.extend([items.len() as u16, 0, 0, 212, 74, 0, 0]);
    text(&mut data, title);
    data.push(9);
    text(&mut data, "Microsoft YaHei UI");
    for &(id, class, style, x, y, width, height, label) in items {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        word(&mut data, WS_CHILD.0 | WS_VISIBLE.0 | style);
        word(&mut data, 0);
        data.extend([x, y, width, height, id, 0xffff, class]);
        text(&mut data, label);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|p| u32::from(p[0]) | u32::from(p[1]) << 16)
        .collect()
}

pub(super) unsafe fn draw_status(modal: HWND, item: &DRAWITEMSTRUCT, cancelling: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        modal_shell::aa::fill(dc, item.rcItem, modal_shell::BG_CARD);
        let d = modal_shell::px(modal, 6).max(4);
        let cy = (item.rcItem.top + item.rcItem.bottom) / 2;
        let dot_rgb = if cancelling {
            0xF59E0B
        } else {
            modal_shell::accent()
        };
        modal_shell::aa::fill(
            dc,
            RECT {
                left: item.rcItem.left,
                top: cy - d / 2,
                right: item.rcItem.left + d,
                bottom: cy + (d + 1) / 2,
            },
            dot_rgb,
        );
        let font = SendMessageW(modal, WM_GETFONT, None, None);
        let old = if font.0 != 0 {
            Some(SelectObject(dc, HGDIOBJ(font.0 as _)))
        } else {
            None
        };
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(
            dc,
            modal_shell::bgr(if cancelling {
                modal_shell::text_muted()
            } else {
                modal_shell::text_main()
            }),
        );
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(item.hwndItem, &mut buf) as usize;
        let mut trc = RECT {
            left: item.rcItem.left + d + modal_shell::px(modal, 8),
            ..item.rcItem
        };
        DrawTextW(
            dc,
            &mut buf[..len],
            &mut trc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        if let Some(prev) = old {
            let _ = SelectObject(dc, prev);
        }
        Ok(())
    });
}

pub(super) unsafe fn place_dialog(hwnd: HWND, anchor: Option<RECT>) {
    let mut dlg = RECT::default();
    if GetWindowRect(hwnd, &mut dlg).is_err() {
        return;
    }
    let (w, h) = ((dlg.right - dlg.left).max(1), (dlg.bottom - dlg.top).max(1));
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (work, target) = if let Some(rc) = anchor {
        let ok = GetMonitorInfoW(MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool();
        (if ok { mi.rcWork } else { rc }, rc)
    } else {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        if GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            (mi.rcWork, mi.rcWork)
        } else {
            return;
        }
    };
    let pad = modal_shell::px(hwnd, 12);
    let x = ((target.left + target.right - w) / 2)
        .clamp(work.left + pad, (work.right - w - pad).max(work.left + pad));
    let y = ((target.top + target.bottom - h) / 2)
        .clamp(work.top + pad, (work.bottom - h - pad).max(work.top + pad));
    let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE,
    );
}
