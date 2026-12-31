//! A protected modal intent collector. Only the application can commit an edit:
//! it rechecks the owner and document after the nested message loop exits.
use super::{modal_message, modal_shell, pin_egress_dialog as controls};
use crate::ui_text::text;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_core::pixels::{self, Pixels};
use otter_runtime::pin_layers::{Edit, Layer, LayerStack};
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[path = "pin_layer_panel_commands.rs"]
mod commands;
#[path = "pin_layer_panel_gestures.rs"]
mod gestures;
#[path = "pin_layer_panel_guides.rs"]
mod guides;
#[path = "pin_layer_panel_layout.rs"]
mod layout;
#[path = "pin_layer_panel_mask.rs"]
mod mask;
#[path = "pin_layer_panel_paint.rs"]
mod paint;
#[path = "pin_layer_panel_preview.rs"]
mod preview;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_layer_panel_tests.rs"]
mod tests;
use layout::*;
use mask::Selection;

pub(super) enum Action {
    Edit(Edit),
    Undo,
    Redo,
    Drop {
        point: POINT,
        copy: bool,
        layer: u64,
    },
    Paste,
    Import,
    Ai(Option<Pixels>),
}

type Coord = (i32, i32);

/// Retain tools and draft geometry across the application's commit/reopen
/// boundary, but never retain a snapshot or read another pin here.
pub(super) struct Panel {
    origin: Option<POINT>,
    size: (u32, u32),
    tool: u16,
    radius: u32,
    rgb: u32,
    selection: Option<Selection>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            origin: None,
            size: (0, 0),
            tool: MOVE,
            radius: 8,
            rgb: 0xff5147,
            selection: None,
        }
    }
}

enum Drag {
    Row(u64),
    Canvas(Vec<Coord>),
}

struct Dialog<'a> {
    panel: &'a mut Panel,
    stack: &'a LayerStack,
    active: &'a Layer,
    preview: paint::Thumbnail,
    ink: RefCell<preview::Cache>,
    first: usize,
    drag: Option<Drag>,
    action: Option<Action>,
    can_undo: bool,
    can_redo: bool,
}

impl Panel {
    pub(super) fn show(
        &mut self,
        owner: HWND,
        stack: &LayerStack,
        preview: &Pixels,
        can_undo: bool,
        can_redo: bool,
    ) -> Option<Action> {
        let failed = || unsafe {
            modal_message::show(
                Some(owner),
                text("pin-layers-unavailable"),
                text("pin-layers-title"),
                MB_OK | MB_ICONERROR,
            );
            None
        };
        let Some(index) = stack.layers.iter().position(|l| l.id == stack.selected) else {
            return failed();
        };
        let Some(preview) = paint::Thumbnail::new(stack.size, preview) else {
            return failed();
        };
        if self.size != stack.size {
            self.size = stack.size;
            self.selection = None;
        }
        let dialog = RefCell::new(Dialog {
            panel: self,
            stack,
            active: &stack.layers[index],
            preview,
            ink: RefCell::default(),
            first: (stack.layers.len() - 1 - index) / ROWS * ROWS,
            drag: None,
            action: None,
            can_undo,
            can_redo,
        });
        let template = layout::template();
        let result = unsafe {
            DialogBoxIndirectParamW(
                None,
                template.as_ptr().cast(),
                Some(owner),
                Some(proc),
                LPARAM(&dialog as *const _ as isize),
            )
        };
        match result {
            1 => dialog.into_inner().action,
            0 => None,
            _ => failed(),
        }
    }
}

const USER: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX((2 * size_of::<isize>()) as i32);

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(result) = modal_shell::handle_chrome(h, msg, wp, lp, &CARDS, Some(FOOTER)) {
        return result;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, USER, 0);
        return 0;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
        let slot = &*(lp.0 as *const RefCell<Dialog>);
        if SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE).is_err()
            || layout::install(h).is_err()
        {
            let _ = EndDialog(h, -1);
            return 1;
        }
        slot.borrow().init(h);
        let _ = ShowWindow(h, SW_SHOW);
        return 1;
    }
    let Some(slot) = (GetWindowLongPtrW(h, USER) as *const RefCell<Dialog>).as_ref() else {
        return 0;
    };
    if msg == WM_DRAWITEM && lp.0 != 0 {
        if let Ok(dialog) = slot.try_borrow() {
            dialog.draw(&*(lp.0 as *const DRAWITEMSTRUCT));
        }
        return 1;
    }
    // Child notifications (capture loss, focus changes, EDIT updates) can arrive
    // synchronously. Do not start a second gesture or finish the same one twice.
    let Ok(mut d) = slot.try_borrow_mut() else {
        return 0;
    };
    if d.action.is_some() {
        return 0;
    }
    let action = match msg {
        WM_CLOSE => {
            let _ = EndDialog(h, 0);
            return 1;
        }
        WM_COMMAND if wp.0 as u16 == IDCANCEL.0 as u16 => {
            if d.drag.is_some() {
                d.cancel(h);
            } else {
                let _ = EndDialog(h, 0);
            }
            return 1;
        }
        WM_COMMAND if wp.0 >> 16 == BN_CLICKED as usize && d.drag.is_none() => {
            d.command(h, wp.0 as u16)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE => d.pointer(h, msg, wp, lp),
        WM_CANCELMODE | WM_CAPTURECHANGED | WM_RBUTTONDOWN if d.drag.is_some() => {
            d.cancel(h);
            return 1;
        }
        _ => return 0,
    };
    if let Some(action) = action {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() {
            d.panel.origin = Some(POINT {
                x: r.left,
                y: r.top,
            });
        }
        d.action = Some(action);
        drop(d);
        let _ = EndDialog(h, 1);
    }
    1
}
