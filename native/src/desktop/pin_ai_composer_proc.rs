//! Window procedure and multiline edit subclass for the AI composer.
use crate::desktop::chrome_skin as skin;
#[path = "pin_ai_composer_paint.rs"]
mod paint;

use super::{
    layout::{compute_composer_layout, hit_test_composer, ComposerHit, ComposerLayout},
    ComposerRoute, ACT_LAYER_MINUS, ACT_LAYER_PLUS, ACT_PICK_FILE, ACT_PICK_LAYER, ACT_PICK_PIN,
    ACT_PRESET_EXTRACT, ACT_PRESET_FILL, ACT_PRESET_MASK, ACT_PRESET_NONE, ACT_PRESET_SPLIT,
    ACT_REMOVE_REF_BASE,
};
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        pin_ai_spatial::{WM_AI_COMPOSER_ACTION, WM_AI_COMPOSER_SUBMIT, WM_AI_REF_HOVER},
        pin_layer_tree_paint::gdi_rgb,
    },
    ui_text::text as tr,
};
use paint::{paint_composer, show_menu, MenuItemSpec};
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DrawTextW, GetDC, GetStockObject, InvalidateRect, ReleaseDC, RestoreDC, SaveDC, SelectObject,
    SetBkColor, SetBkMode, SetDCBrushColor, SetTextColor, DC_BRUSH, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_TOP, HDC, HGDIOBJ, TRANSPARENT,
};
use windows::Win32::UI::Controls::{EM_GETRECT, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};

// ES_MULTILINE ignores EM_SETCUEBANNER. Let the native edit paint first;
// never insert the placeholder in the IME buffer, clipboard or undo history.
unsafe fn paint_empty_edit(hwnd: HWND, dc: HDC) {
    if dc.is_invalid() || GetWindowTextLengthW(hwnd) != 0 {
        return;
    }
    let mut r = RECT::default();
    SendMessageW(
        hwnd,
        EM_GETRECT,
        None,
        Some(LPARAM(&mut r as *mut _ as isize)),
    );
    r.left += 1;
    let font = SendMessageW(hwnd, WM_GETFONT, None, None);
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    if font.0 != 0 {
        SelectObject(dc, HGDIOBJ(font.0 as _));
    }
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, gdi_rgb(skin::muted()));
    let mut text: Vec<_> = tr("pin-ai-composer-placeholder").encode_utf16().collect();
    DrawTextW(
        dc,
        &mut text,
        &mut r,
        DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    let _ = RestoreDC(dc, saved);
}

pub(super) unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    ref_data: usize,
) -> LRESULT {
    let parent = HWND(ref_data as *mut core::ffi::c_void);
    let route = (GetWindowLongPtrW(parent, GWLP_USERDATA) as *const ComposerRoute).as_ref();
    let composing = route.is_some_and(|r| r.composing.get());
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(edit_subclass_proc), 1);
        }
        WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION => {
            if let Some(route) = route {
                route.composing.set(msg == WM_IME_STARTCOMPOSITION);
            }
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
        WM_PAINT | WM_PRINTCLIENT if !composing => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            if wp.0 != 0 {
                paint_empty_edit(hwnd, HDC(wp.0 as _));
            } else if msg == WM_PAINT && GetWindowTextLengthW(hwnd) == 0 {
                let dc = GetDC(Some(hwnd));
                paint_empty_edit(hwnd, dc);
                let _ = ReleaseDC(Some(hwnd), dc);
            }
            return result;
        }
        WM_KEYDOWN | WM_CHAR if composing => {}
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            let _ = PostMessageW(Some(parent), WM_CLOSE, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize && GetKeyState(VK_SHIFT.0 as i32) >= 0 => {
            let _ = PostMessageW(Some(parent), WM_AI_COMPOSER_SUBMIT, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        WM_CHAR
            if (wp.0 == '\r' as usize && GetKeyState(VK_SHIFT.0 as i32) >= 0) || wp.0 == 0x1b =>
        {
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn current_layout(hwnd: HWND, route: &ComposerRoute) -> ComposerLayout {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let refs = route.ref_labels.borrow();
    compute_composer_layout(&refs, route.preset.get(), dpi)
}

unsafe fn batch_mode(route: &ComposerRoute) -> bool {
    let owner = route.owner.get();
    if owner.is_invalid() || !crate::desktop::host_lifetime::owns(owner) {
        return false;
    }
    let ptr = GetWindowLongPtrW(owner, GWLP_USERDATA) as *const crate::desktop::State;
    ptr.as_ref()
        .and_then(|st| st.pin_ai_spatial.try_borrow().ok())
        .is_some_and(|s| s.batch_mode)
}

pub(super) unsafe extern "system" fn composer_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ComposerRoute;
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !ptr.is_null() {
            (*ptr).hwnd.set(HWND::default());
            drop(Rc::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Some(route) = ptr.as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_composer(hwnd, route);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let bg = gdi_rgb(skin::panel());
            SetTextColor(hdc, gdi_rgb(skin::text()));
            SetBkColor(hdc, bg);
            SetDCBrushColor(hdc, bg);
            LRESULT(GetStockObject(DC_BRUSH).0 as isize)
        }
        WM_COMMAND => {
            if ((wp.0 >> 16) & 0xffff) as u32 == EN_CHANGE {
                let non_empty = GetWindowTextLengthW(route.edit.get()) > 0;
                if route.has_text.replace(non_empty) != non_empty {
                    let _ = InvalidateRect(Some(route.edit.get()), None, true);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let pt = POINT {
                x: lp.0 as i16 as i32,
                y: ((lp.0 >> 16) as i16) as i32,
            };
            let lay = current_layout(hwnd, route);
            let hit = hit_test_composer(&lay, pt);
            let chip_idx = match hit {
                Some(ComposerHit::ChipInsert(i) | ComposerHit::ChipRemove(i)) => Some(i),
                _ => None,
            };
            let changed_hit = route.hover.replace(hit) != hit;
            let changed_chip = route.hover_chip.replace(chip_idx) != chip_idx;
            if route.pressed.get().is_some() && route.pressed.get() != hit {
                route.pressed.set(None);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            if changed_hit || changed_chip {
                route
                    .tooltip
                    .show(hit.map(|p| p.tooltip(route.preset.get(), batch_mode(route))));
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                let _ = InvalidateRect(Some(hwnd), None, false);
                if changed_chip {
                    let owner = route.owner.get();
                    if !owner.is_invalid() {
                        let code = chip_idx.map_or(0, |i| i + 1);
                        let _ = PostMessageW(Some(owner), WM_AI_REF_HOVER, WPARAM(code), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            route.tooltip.show(None);
            route.pressed.set(None);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let had_hit = route.hover.replace(None).is_some();
            let had_chip = route.hover_chip.replace(None).is_some();
            if had_hit || had_chip {
                let _ = InvalidateRect(Some(hwnd), None, false);
                if had_chip {
                    let owner = route.owner.get();
                    if !owner.is_invalid() {
                        let _ = PostMessageW(Some(owner), WM_AI_REF_HOVER, WPARAM(0), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_SHOWWINDOW if wp.0 == 0 => {
            route.tooltip.show(None);
            route.hover.set(None);
            route.hover_chip.set(None);
            route.pressed.set(None);
            route.composing.set(false);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONDOWN => {
            let point = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let hit = hit_test_composer(&current_layout(hwnd, route), point)
                .filter(|hit| hit.enabled(route.preset.get(), route.has_text.get()));
            route.pressed.set(hit);
            route.tooltip.show(None);
            if hit.is_some() {
                let _ = SetCapture(hwnd);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pressed = route.pressed.take();
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
                let _ = InvalidateRect(Some(hwnd), None, false);
                if let Some(part) = pressed {
                    // The preset popup runs a nested pump which may retire this composer.
                    Rc::increment_strong_count(ptr);
                    let keep = Rc::from_raw(ptr);
                    handle_composer_click(hwnd, &keep, lp, part);
                }
            }
            LRESULT(0)
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            route.pressed.set(None);
            if msg == WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_AI_COMPOSER_SUBMIT => {
            if route.composing.get()
                || !ComposerHit::Submit.enabled(route.preset.get(), route.has_text.get())
            {
                return LRESULT(0);
            }
            let owner = route.owner.get();
            if !owner.is_invalid() {
                let _ = PostMessageW(Some(owner), WM_AI_COMPOSER_SUBMIT, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xffff) == WA_INACTIVE as usize && !route.in_menu.get() => {
            let owner = route.owner.get();
            if !owner.is_invalid() {
                let _ = PostMessageW(Some(owner), WM_AI_REF_HOVER, WPARAM(0), LPARAM(0));
            }
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_CLOSE => {
            let owner = route.owner.get();
            if !owner.is_invalid() {
                let _ = PostMessageW(Some(owner), WM_AI_REF_HOVER, WPARAM(0), LPARAM(0));
            }
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn handle_composer_click(
    hwnd: HWND,
    route: &ComposerRoute,
    lp: LPARAM,
    pressed: ComposerHit,
) {
    let pt = POINT {
        x: lp.0 as i16 as i32,
        y: ((lp.0 >> 16) as i16) as i32,
    };
    let lay = current_layout(hwnd, route);
    let owner = route.owner.get();
    match hit_test_composer(&lay, pt)
        .filter(|p| *p == pressed && p.enabled(route.preset.get(), route.has_text.get()))
    {
        Some(ComposerHit::Submit) => {
            let _ = PostMessageW(Some(hwnd), WM_AI_COMPOSER_SUBMIT, WPARAM(0), LPARAM(0));
        }
        Some(ComposerHit::ChipInsert(i)) => {
            let uid = route.ref_labels.borrow().get(i).map(|(u, _)| u.clone());
            if let Some(uid) = uid {
                let edit = route.edit.get();
                let len = GetWindowTextLengthW(edit);
                let pad = if len <= 0 {
                    format!("{uid} ")
                } else {
                    format!(" {uid} ")
                };
                let wide = windows::core::HSTRING::from(pad);
                let _ = SendMessageW(
                    edit,
                    0x00c2,
                    Some(WPARAM(1)),
                    Some(LPARAM(wide.as_ptr() as isize)),
                );
                route.has_text.set(true);
                let _ = InvalidateRect(Some(hwnd), None, false);
                let _ = SetFocus(Some(edit));
            }
        }
        Some(ComposerHit::ChipRemove(i)) if !owner.is_invalid() => {
            let _ = PostMessageW(
                Some(owner),
                WM_AI_COMPOSER_ACTION,
                WPARAM(ACT_REMOVE_REF_BASE + i),
                LPARAM(0),
            );
        }
        Some(ComposerHit::LayerMinus) if !owner.is_invalid() => {
            let _ = PostMessageW(
                Some(owner),
                WM_AI_COMPOSER_ACTION,
                WPARAM(ACT_LAYER_MINUS),
                LPARAM(0),
            );
        }
        Some(ComposerHit::LayerPlus) if !owner.is_invalid() => {
            let _ = PostMessageW(
                Some(owner),
                WM_AI_COMPOSER_ACTION,
                WPARAM(ACT_LAYER_PLUS),
                LPARAM(0),
            );
        }
        Some(ComposerHit::PlusMenu) if !owner.is_invalid() => {
            let items = vec![
                MenuItemSpec {
                    id: ACT_PICK_PIN,
                    label: tr("pin-ai-add-pin").to_owned(),
                    checked: false,
                },
                MenuItemSpec {
                    id: ACT_PICK_LAYER,
                    label: tr("pin-ai-add-layer").to_owned(),
                    checked: false,
                },
                MenuItemSpec {
                    id: ACT_PICK_FILE,
                    label: tr("pin-ai-add-image").to_owned(),
                    checked: false,
                },
            ];
            if let Some(act) = show_menu(hwnd, route, lay.plus_btn, items) {
                let _ = PostMessageW(Some(owner), WM_AI_COMPOSER_ACTION, WPARAM(act), LPARAM(0));
            }
        }
        Some(ComposerHit::FlowMenu) if !owner.is_invalid() => {
            let cur = route.preset.get();
            let items = vec![
                MenuItemSpec {
                    id: ACT_PRESET_NONE,
                    label: tr("pin-ai-flow-none").to_owned(),
                    checked: cur == PresetFlow::None,
                },
                MenuItemSpec {
                    id: ACT_PRESET_SPLIT,
                    label: tr("pin-ai-flow-split").to_owned(),
                    checked: matches!(cur, PresetFlow::SplitLayers { .. }),
                },
                MenuItemSpec {
                    id: ACT_PRESET_FILL,
                    label: tr("pin-ai-flow-fill").to_owned(),
                    checked: cur == PresetFlow::ExtractAndFill,
                },
                MenuItemSpec {
                    id: ACT_PRESET_EXTRACT,
                    label: tr("pin-ai-flow-extract").to_owned(),
                    checked: cur == PresetFlow::ExtractSubject,
                },
                MenuItemSpec {
                    id: ACT_PRESET_MASK,
                    label: tr("pin-ai-flow-mask").to_owned(),
                    checked: cur == PresetFlow::MaskRedraw,
                },
            ];
            if let Some(act) = show_menu(hwnd, route, lay.flow_btn, items) {
                let _ = PostMessageW(Some(owner), WM_AI_COMPOSER_ACTION, WPARAM(act), LPARAM(0));
            }
        }
        _ => {}
    }
}
