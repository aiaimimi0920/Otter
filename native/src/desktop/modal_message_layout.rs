//! Dynamic DPI-aware layout and crisp right-angle dark surface rendering for `modal_message`.
use super::{State, BODY_EDIT_ID};
use crate::desktop::modal_shell::{self, aa, px};
use windows::{
    core::{w, Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{SetWindowTheme, EM_SETLIMITTEXT},
            WindowsAndMessaging::*,
        },
    },
};

pub(super) fn zero_child_template() -> [u32; 7] {
    [
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32,
        0,
        0,
        240 << 16,
        140,
        0,
        0,
    ]
}

unsafe fn create_ui_font(hwnd: HWND) -> HFONT {
    let font = CreateFontW(
        -px(hwnd, 13),
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
        w!("Segoe UI"),
    );
    if font.is_invalid() {
        HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
    } else {
        font
    }
}

unsafe fn work_area(owner: Option<HWND>) -> RECT {
    let monitor = if let Some(h) = owner {
        MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)
    } else {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        }
    }
}

unsafe fn center_bounds(owner: Option<HWND>, width: i32, height: i32) -> (i32, i32) {
    let work = work_area(owner);
    let anchor = owner.and_then(|h| {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r)
            .ok()
            .filter(|_| r.right > r.left && r.bottom > r.top)?;
        Some(r)
    });
    let base = anchor.unwrap_or(work);
    let x = (base.left + (base.right - base.left - width) / 2)
        .clamp(work.left + 8, (work.right - width - 8).max(work.left + 8));
    let y = (base.top + (base.bottom - base.top - height) / 2)
        .clamp(work.top + 8, (work.bottom - height - 8).max(work.top + 8));
    (x, y)
}

unsafe fn measure_body(hwnd: HWND, font: HFONT, body: &str, text_w: i32) -> i32 {
    let screen = GetDC(Some(hwnd));
    if screen.is_invalid() {
        return px(hwnd, 48);
    }
    let old = SelectObject(screen, HGDIOBJ(font.0));
    let mut units: Vec<u16> = body.encode_utf16().collect();
    if units.is_empty() {
        units.push(b' ' as u16);
    }
    let mut calc = RECT {
        left: 0,
        top: 0,
        right: text_w.max(64),
        bottom: 0,
    };
    DrawTextW(
        screen,
        &mut units,
        &mut calc,
        DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
    );
    let _ = SelectObject(screen, old);
    let _ = ReleaseDC(Some(hwnd), screen);
    (calc.bottom - calc.top).max(px(hwnd, 24))
}

#[allow(clippy::too_many_arguments)]
unsafe fn spawn(
    parent: HWND,
    font: HFONT,
    class: PCWSTR,
    label: &str,
    id: i32,
    style: u32,
    tabstop: bool,
    rc: RECT,
) -> Result<HWND> {
    let ws = WS_CHILD
        | WS_VISIBLE
        | if tabstop {
            WS_TABSTOP
        } else {
            WINDOW_STYLE::default()
        }
        | WINDOW_STYLE(style);
    let child = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        class,
        &HSTRING::from(label),
        ws,
        rc.left,
        rc.top,
        (rc.right - rc.left).max(1),
        (rc.bottom - rc.top).max(1),
        Some(parent),
        Some(HMENU(id as isize as *mut _)),
        None,
        None,
    )?;
    SendMessageW(
        child,
        WM_SETFONT,
        Some(WPARAM(font.0 as usize)),
        Some(LPARAM(1)),
    );
    Ok(child)
}

pub(super) unsafe fn populate(hwnd: HWND, state: &State) -> Result<()> {
    SetWindowTextW(hwnd, &HSTRING::from(state.spec.caption.as_str()))?;
    let font = create_ui_font(hwnd);
    state.font.set(font);

    let wide_needed = state.spec.vision.is_some()
        || state.spec.buttons.len() >= 3
        || state.spec.body.chars().count() > 140;
    let dlg_w = px(hwnd, if wide_needed { 456 } else { 392 });
    let header_h = px(hwnd, 38);
    let footer_h = px(hwnd, 46);
    let pad = px(hwnd, 12);
    let card_pad_x = px(hwnd, 16);
    let card_pad_y = px(hwnd, 12);
    let text_w = (dlg_w - pad * 2 - card_pad_x * 2 - px(hwnd, 4)).max(120);

    let raw_h = measure_body(hwnd, font, &state.spec.body, text_w);
    let max_static_h = px(hwnd, 210);
    let scrollable = raw_h > max_static_h || state.spec.body.encode_utf16().count() > 900;
    let body_h = if scrollable {
        raw_h.clamp(px(hwnd, 140), px(hwnd, 260))
    } else {
        raw_h.max(px(hwnd, 34))
    };

    let card_top = header_h + pad;
    let card_bottom = card_top + body_h + card_pad_y * 2;
    let footer_top = card_bottom
        + pad
        + if state.spec.vision.is_some() {
            px(hwnd, 40)
        } else {
            0
        };
    let dlg_h = footer_top + footer_h;

    let (x, y) = center_bounds(state.spec.owner, dlg_w, dlg_h);
    SetWindowPos(
        hwnd,
        None,
        x,
        y,
        dlg_w,
        dlg_h,
        SWP_NOZORDER | SWP_NOACTIVATE,
    )?;

    let card = RECT {
        left: pad,
        top: card_top,
        right: dlg_w - pad,
        bottom: card_bottom,
    };
    let text_rc = RECT {
        left: card.left + card_pad_x + px(hwnd, 4),
        top: card.top + card_pad_y,
        right: card.right - card_pad_x,
        bottom: card.bottom - card_pad_y,
    };
    state.card_rc.set(card);
    state.text_rc.set(text_rc);
    state.footer_top.set(footer_top);
    state.scrollable.set(scrollable);

    spawn(
        hwnd,
        font,
        w!("STATIC"),
        &state.spec.caption,
        modal_shell::TITLE_ID as i32,
        0x000D, // SS_OWNERDRAW
        false,
        RECT {
            left: 0,
            top: 0,
            right: dlg_w,
            bottom: header_h,
        },
    )?;
    spawn(
        hwnd,
        font,
        w!("BUTTON"),
        "",
        modal_shell::CLOSE_ID as i32,
        BS_OWNERDRAW as u32,
        false,
        RECT {
            left: dlg_w - px(hwnd, 32),
            top: px(hwnd, 7),
            right: dlg_w - px(hwnd, 8),
            bottom: px(hwnd, 31),
        },
    )?;

    let mut edits = Vec::new();
    if scrollable {
        let edit = spawn(
            hwnd,
            font,
            w!("EDIT"),
            "",
            BODY_EDIT_ID,
            WS_VSCROLL.0 | ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32,
            true,
            text_rc,
        )?;
        let limit = state
            .spec
            .body
            .encode_utf16()
            .count()
            .saturating_add(64)
            .max(32768);
        SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(limit)), None);
        SetWindowTextW(edit, &HSTRING::from(state.spec.body.as_str()))?;
        let _ = SetWindowTheme(edit, w!("DarkMode_Explorer"), None);
        edits.push(BODY_EDIT_ID);
    }

    let btn_h = px(hwnd, 28);
    let btn_w = px(hwnd, 88);
    let gap = px(hwnd, 8);
    let btn_top = footer_top + (footer_h - btn_h) / 2;
    let mut right = dlg_w - pad;
    let mut button_ids = Vec::with_capacity(state.spec.buttons.len());
    if state.spec.vision.is_some() {
        let mut left = pad;
        let top = card_bottom + pad;
        for (n, (key, width)) in [
            ("preferences-ai-edge-original", 68),
            ("preferences-ai-edge-1568", 106),
            ("preferences-ai-edge-1092", 106),
            ("preferences-ai-trim-label", 132),
        ]
        .into_iter()
        .enumerate()
        {
            let id = super::VISION_BASE + n as i32;
            let right = left + px(hwnd, width);
            spawn(
                hwnd,
                font,
                w!("BUTTON"),
                crate::ui_text::text(key),
                id,
                BS_OWNERDRAW as u32,
                true,
                RECT {
                    left,
                    top,
                    right,
                    bottom: top + btn_h,
                },
            )?;
            button_ids.push(id);
            left = right + px(hwnd, if n == 2 { 12 } else { 2 });
        }
    }
    // Place buttons right-aligned while preserving left-to-right Win32 command order.
    for spec in state.spec.buttons.iter().rev() {
        let left = (right - btn_w).max(pad);
        spawn(
            hwnd,
            font,
            w!("BUTTON"),
            spec.label,
            spec.id,
            BS_OWNERDRAW as u32,
            true,
            RECT {
                left,
                top: btn_top,
                right,
                bottom: btn_top + btn_h,
            },
        )?;
        button_ids.push(spec.id);
        right = left - gap;
    }

    modal_shell::install(hwnd, &edits, &[], &button_ids)?;
    Ok(())
}

pub(super) unsafe fn paint(hwnd: HWND, dc: HDC, state: &State) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        aa::fill(mem, rc, modal_shell::bg_modal());
        let header_h = px(hwnd, 38);
        aa::fill(
            mem,
            RECT {
                bottom: header_h,
                ..rc
            },
            modal_shell::BG_HEADER,
        );
        aa::fill(
            mem,
            RECT {
                top: header_h - 1,
                bottom: header_h,
                ..rc
            },
            modal_shell::BORDER_CARD,
        );

        let footer_top = state.footer_top.get();
        if footer_top > 0 {
            let footer = RECT {
                top: footer_top,
                ..rc
            };
            aa::fill(mem, footer, modal_shell::BG_FOOTER);
            aa::fill(
                mem,
                RECT {
                    bottom: footer_top + 1,
                    ..footer
                },
                modal_shell::BORDER_CARD,
            );
        }

        let card = state.card_rc.get();
        if card.right > card.left && card.bottom > card.top {
            // Crisp right-angle card (0px radius) with left severity signal bar.
            aa::rounded(mem, card, 0, modal_shell::BG_CARD, modal_shell::BORDER_CARD);
            let bar_w = px(hwnd, 3).max(2);
            aa::fill(
                mem,
                RECT {
                    left: card.left + 1,
                    top: card.top + 1,
                    right: (card.left + 1 + bar_w).min(card.right),
                    bottom: card.bottom - 1,
                },
                state.spec.tone.rgb(),
            );
        }

        if !state.scrollable.get() {
            let font = state.font.get();
            let old = if !font.is_invalid() {
                SelectObject(mem, HGDIOBJ(font.0))
            } else {
                SelectObject(mem, GetStockObject(DEFAULT_GUI_FONT))
            };
            let _ = SetBkMode(mem, TRANSPARENT);
            let _ = SetTextColor(mem, modal_shell::bgr(modal_shell::text_main()));
            let mut units: Vec<u16> = state.spec.body.encode_utf16().collect();
            let mut trc = state.text_rc.get();
            DrawTextW(
                mem,
                &mut units,
                &mut trc,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
            );
            let _ = SelectObject(mem, old);
        }

        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let old = SetDCBrushColor(mem, modal_shell::bgr(modal_shell::BORDER_OUTER));
        FrameRect(mem, &rc, brush);
        SetDCBrushColor(mem, old);
        Ok(())
    });
}
