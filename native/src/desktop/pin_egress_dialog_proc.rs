//! Window procedure and owner-draw routing for frozen-pixel egress modals.
use super::modal_shell::{self, controls::Style};
use super::pin_egress_dialog::{enable, Panel, ACCEPT, PREVIEW};
use super::pin_egress_dialog_state::{Header, Slot};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    EndDialog, GetDlgItem, GetWindowLongPtrW, KillTimer, SetTimer, SetWindowLongPtrW, ShowWindow,
    BN_CLICKED, IDCANCEL, IDOK, SW_SHOW, WINDOW_LONG_PTR_INDEX, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_INITDIALOG, WM_NCDESTROY, WM_TIMER,
};

pub(super) const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * size_of::<isize>()) as i32);
const FOOTER_Y: i32 = 206;
const CARD: [[i32; 4]; 2] = [[8, 28, 252, 164], [266, 28, 156, 164]];

pub(super) unsafe fn header_of<'a>(hwnd: HWND) -> Option<&'a Header> {
    (GetWindowLongPtrW(hwnd, USER) as *const Header).as_ref()
}

pub(super) unsafe extern "system" fn procedure<P: Panel>(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> isize {
    if let Some(ret) = modal_shell::handle_chrome(hwnd, msg, wp, lp, &CARD, Some(FOOTER_Y)) {
        if msg == WM_CTLCOLORSTATIC && header_of(hwnd).is_some_and(|h| h.status_error.get()) {
            modal_shell::controls::danger_label(
                hwnd,
                wp,
                lp,
                super::pin_egress_dialog::STATUS.into(),
            );
        }
        return ret;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
        enable(hwnd, ACCEPT, false);
        let slot = &*(lp.0 as *const Slot<P>);
        if slot.header.install(hwnd).is_err() || SetTimer(Some(hwnd), 1, 50, None) == 0 {
            let _ = EndDialog(hwnd, -1);
            return 1;
        }
        slot.panel.borrow_mut().init(hwnd);
        // Show only after installing the controls, without waiting for an idle
        // turn in USER32's nested loop while the owning pin is disabled.
        let _ = ShowWindow(hwnd, SW_SHOW);
        return 1;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, USER, 0);
        let _ = KillTimer(Some(hwnd), 1);
        modal_shell::segments::clear(hwnd);
        return 0;
    }
    let Some(slot) = (GetWindowLongPtrW(hwnd, USER) as *const Slot<P>).as_ref() else {
        return 0;
    };
    if msg == WM_CLOSE || (msg == WM_COMMAND && wp.0 as u16 == IDCANCEL.0 as u16) {
        // While a nested file dialog owns the message loop, only that dialog may
        // close so the outer window and borrowed preview stay alive.
        if !slot.header.nested_modal.get() && slot.panel.try_borrow_mut().is_ok() {
            let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
        }
        return 1;
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        draw_item(slot, &*(lp.0 as *const DRAWITEMSTRUCT));
        return 1;
    }
    if slot.header.nested_modal.get() {
        return 0;
    }
    if msg == WM_COMMAND {
        handle_command(hwnd, slot, wp.0 as u16, (wp.0 >> 16) as u16);
        return 1;
    }
    if msg == WM_TIMER && wp.0 == 1 {
        if let Ok(mut panel) = slot.panel.try_borrow_mut() {
            panel.tick(hwnd);
        }
        return 1;
    }
    0
}

unsafe fn draw_item<P: Panel>(slot: &Slot<P>, item: &DRAWITEMSTRUCT) {
    let id = item.CtlID as u16;
    if id == PREVIEW {
        if let Ok(p) = slot.panel.try_borrow() {
            p.draw(item);
        }
        return;
    }
    let (style, bg) = if let Some(on) = slot.header.check_state(id) {
        (Style::InlineSwitch { on }, modal_shell::BG_CARD)
    } else if let Some(active) = slot.header.segment_active(id) {
        (Style::Segment { active }, modal_shell::BG_CARD)
    } else if id == ACCEPT {
        (Style::Primary, modal_shell::BG_FOOTER)
    } else if id == IDCANCEL.0 as u16 {
        (Style::Ghost, modal_shell::BG_FOOTER)
    } else {
        (Style::Ghost, modal_shell::BG_CARD)
    };
    modal_shell::controls::draw(item, style, bg);
}

unsafe fn handle_command<P: Panel>(hwnd: HWND, slot: &Slot<P>, id: u16, code: u16) {
    if id == ACCEPT && code == 0 {
        let proceed = if let Ok(p) = slot.panel.try_borrow() {
            slot.header.nested_modal.set(true);
            let result = p.pre_accept(hwnd);
            slot.header.nested_modal.set(false);
            result
        } else {
            return;
        };
        match proceed {
            Ok(true) => {
                if let Ok(mut p) = slot.panel.try_borrow_mut() {
                    p.command(hwnd, id, code);
                }
            }
            Ok(false) => {}
            Err(_) => {
                if let Ok(mut p) = slot.panel.try_borrow_mut() {
                    p.accept_failed(hwnd);
                }
            }
        }
        return;
    }
    if let Ok(mut panel) = slot.panel.try_borrow_mut() {
        if id != IDOK.0 as u16 {
            if code == BN_CLICKED as u16 {
                if slot.header.toggle_check(id) {
                    if let Ok(ctl) = GetDlgItem(Some(hwnd), id.into()) {
                        let _ = InvalidateRect(Some(ctl), None, false);
                    }
                }
                for sid in slot.header.click_segment(id) {
                    if let Ok(ctl) = GetDlgItem(Some(hwnd), sid.into()) {
                        let _ = InvalidateRect(Some(ctl), None, false);
                    }
                }
            }
            panel.command(hwnd, id, code);
        }
    }
}
