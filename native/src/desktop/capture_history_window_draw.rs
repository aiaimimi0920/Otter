//! Right-angle dark (`#12161D` + `#D9FF38`) history-panel rendering; thumbnails reuse the original 64 display primitive without degrading reused 240 images.
use super::*;
use crate::desktop::modal_shell;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

unsafe fn fill_rgb(dc: HDC, rect: RECT, rgb: u32) {
    SetDCBrushColor(dc, modal_shell::bgr(rgb));
    FillRect(dc, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
}

unsafe fn frame_rgb(dc: HDC, rect: RECT, rgb: u32) {
    SetDCBrushColor(dc, modal_shell::bgr(rgb));
    FrameRect(dc, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
}

unsafe fn text_rgb(dc: HDC, mut rect: RECT, text: &str, rgb: u32, align: DRAW_TEXT_FORMAT) {
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, modal_shell::bgr(rgb));
    SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
    let mut units: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut units,
        &mut rect,
        align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

pub(super) unsafe fn item(state: &State, item: &DRAWITEMSTRUCT) {
    let dc = item.hDC;
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    let rect = item.rcItem;
    let id = item.CtlID as usize;
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let selected = !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = !disabled && item.itemState.0 & ODS_FOCUS.0 != 0;
    let hot = !disabled && !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid();
    let is_delete = id >= 300;
    let card_rgb = if is_delete {
        if selected {
            0x381D22
        } else if hot {
            0x43242A
        } else {
            0x2D1A1E
        }
    } else if selected {
        0x1A2029
    } else if hot {
        0x232A36
    } else {
        modal_shell::BG_CARD
    };
    fill_rgb(dc, rect, card_rgb);
    let (label, thumbnail, swatch_bgr) = {
        let data = state.data.borrow();
        match id {
            100..=123 => data.colors.get(id - 100).map(|entry| {
                (
                    entry.hex.clone(),
                    None,
                    Some(
                        u32::from(entry.rgb.r)
                            | u32::from(entry.rgb.g) << 8
                            | u32::from(entry.rgb.b) << 16,
                    ),
                )
            }),
            200..=223 => data.screenshots.get(id - 200).map(|entry| {
                (
                    format!("{}×{}", entry.width, entry.height),
                    state
                        .view
                        .borrow()
                        .previews
                        .get(entry)
                        .map(|p| p.small.clone()),
                    None,
                )
            }),
            300..=323 => Some((
                crate::ui_text::text_for(state.language.get(), "common-delete").into(),
                None,
                None,
            )),
            _ => None,
        }
        .unwrap_or_default()
    };
    if let Some(bgr) = swatch_bgr {
        let swatch = RECT {
            left: rect.left + 5,
            top: rect.top + 5,
            right: rect.left + 17,
            bottom: rect.bottom - 5,
        };
        SetDCBrushColor(dc, COLORREF(bgr));
        FillRect(dc, &swatch, HBRUSH(GetStockObject(DC_BRUSH).0));
        frame_rgb(dc, swatch, modal_shell::BORDER_FIELD);
    }
    if let Some(thumbnail) = thumbnail {
        let image_rect = RECT {
            left: rect.left + 2,
            top: rect.top + 2,
            right: rect.right - 2,
            bottom: rect.bottom - 20,
        };
        let _ = crate::image_thumbnail::draw::draw(
            dc,
            image_rect,
            &thumbnail,
            modal_shell::bgr(card_rgb).0,
        );
        text_rgb(
            dc,
            RECT {
                top: image_rect.bottom,
                ..rect
            },
            &label,
            if disabled {
                modal_shell::text_muted()
            } else {
                modal_shell::text_main()
            },
            DT_CENTER,
        );
    } else {
        text_rgb(
            dc,
            RECT {
                left: rect.left + if swatch_bgr.is_some() { 18 } else { 0 },
                ..rect
            },
            &label,
            if is_delete {
                0xF87171
            } else if disabled {
                modal_shell::text_muted()
            } else {
                modal_shell::text_main()
            },
            DT_CENTER,
        );
    }
    let border_rgb = if focused {
        modal_shell::accent()
    } else if is_delete {
        0x5C2B33
    } else if hot {
        0x455064
    } else {
        modal_shell::BORDER_CARD
    };
    frame_rgb(dc, rect, border_rgb);
    let _ = RestoreDC(dc, saved);
}

pub(super) unsafe fn paint(hwnd: HWND, state: &State) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let saved = SaveDC(dc);
    if saved != 0 {
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        fill_rgb(dc, rect, modal_shell::bg_modal());
        let scale = |v: i32| (i64::from(v) * GetDpiForWindow(hwnd).max(96) as i64 / 96) as i32;
        let scroll = state.scroll.get();
        let (empty_colors, empty_shots) = {
            let data = state.data.borrow();
            (data.colors.is_empty(), data.screenshots.is_empty())
        };
        let pad = scale(8);
        text_rgb(
            dc,
            RECT {
                left: rect.left + pad,
                right: rect.right - pad,
                top: scale(36) - scroll,
                bottom: scale(64) - scroll,
            },
            if empty_colors {
                crate::ui_text::text_for(state.language.get(), "capture-history-colors-empty")
            } else {
                crate::ui_text::text_for(state.language.get(), "capture-history-colors")
            },
            if empty_colors {
                modal_shell::text_muted()
            } else {
                modal_shell::text_main()
            },
            DT_LEFT,
        );
        text_rgb(
            dc,
            RECT {
                left: rect.left + pad,
                right: rect.right - pad,
                top: scale(212) - scroll,
                bottom: scale(244) - scroll,
            },
            if empty_shots {
                crate::ui_text::text_for(state.language.get(), "capture-history-images-empty")
            } else {
                crate::ui_text::text_for(state.language.get(), "capture-history-images")
            },
            if empty_shots {
                modal_shell::text_muted()
            } else {
                modal_shell::text_main()
            },
            DT_LEFT,
        );
        let status = state.status.borrow().clone();
        if !status.is_empty() {
            text_rgb(
                dc,
                RECT {
                    left: rect.left + pad,
                    right: rect.right - pad,
                    top: rect.bottom - scale(28),
                    ..rect
                },
                &status,
                0xF87171,
                DT_CENTER,
            );
        }
        let _ = RestoreDC(dc, saved);
    }
    let _ = EndPaint(hwnd, &ps);
}
