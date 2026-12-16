//! Win32 window procedure and multiline edit subclass for the solid `#181e29` AI dialog composer capsule.
#[path = "pin_ai_composer_paint.rs"]
mod paint;

use super::{
    layout::{compute_composer_layout, hit_test_composer, ComposerHit, ComposerLayout},
    ComposerRoute, ACT_LAYER_MINUS, ACT_LAYER_PLUS, ACT_PICK_FILE, ACT_PICK_LAYER, ACT_PICK_PIN,
    ACT_PRESET_EXTRACT, ACT_PRESET_FILL, ACT_PRESET_MASK, ACT_PRESET_NONE, ACT_PRESET_SPLIT,
    ACT_REMOVE_REF_BASE, BG_SOLID, TEXT_FG,
};
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        pin_ai_spatial::{
            target::dip_px, WM_AI_COMPOSER_ACTION, WM_AI_COMPOSER_SUBMIT, WM_AI_REF_HOVER,
        },
        pin_layer_tree_paint::gdi_rgb,
    },
    ui_text::text as tr,
};
use paint::{draw_menu_item, paint_composer, show_dark_menu, MenuItemSpec};
use std::rc::Rc;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, WM_MOUSELEAVE},
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
            VK_RETURN, VK_SHIFT,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    ref_data: usize,
) -> LRESULT {
    let parent = HWND(ref_data as *mut core::ffi::c_void);
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(edit_subclass_proc), 1);
        }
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
        WM_MEASUREITEM => {
            let mis = &mut *(lp.0 as *mut MEASUREITEMSTRUCT);
            let dpi = GetDpiForWindow(hwnd).max(96);
            mis.itemWidth = dip_px(108, dpi) as u32;
            mis.itemHeight = dip_px(24, dpi) as u32;
            LRESULT(1)
        }
        WM_DRAWITEM => {
            draw_menu_item(hwnd, route, &*(lp.0 as *const DRAWITEMSTRUCT));
            LRESULT(1)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            SetTextColor(hdc, gdi_rgb(TEXT_FG));
            SetBkColor(hdc, gdi_rgb(BG_SOLID));
            LRESULT(route.bg_brush.0 as isize)
        }
        WM_COMMAND => {
            if ((wp.0 >> 16) & 0xffff) as u32 == EN_CHANGE {
                let non_empty = GetWindowTextLengthW(route.edit.get()) > 0;
                if route.has_text.replace(non_empty) != non_empty {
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
            if changed_hit || changed_chip {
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
        WM_LBUTTONDOWN => {
            handle_composer_click(hwnd, route, lp);
            LRESULT(0)
        }
        WM_AI_COMPOSER_SUBMIT => {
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

unsafe fn handle_composer_click(hwnd: HWND, route: &ComposerRoute, lp: LPARAM) {
    let pt = POINT {
        x: lp.0 as i16 as i32,
        y: ((lp.0 >> 16) as i16) as i32,
    };
    let lay = current_layout(hwnd, route);
    let owner = route.owner.get();
    match hit_test_composer(&lay, pt) {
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
            if let Some(act) = show_dark_menu(hwnd, route, lay.plus_btn, items) {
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
            if let Some(act) = show_dark_menu(hwnd, route, lay.flow_btn, items) {
                let _ = PostMessageW(Some(owner), WM_AI_COMPOSER_ACTION, WPARAM(act), LPARAM(0));
            }
        }
        _ => {}
    }
}
