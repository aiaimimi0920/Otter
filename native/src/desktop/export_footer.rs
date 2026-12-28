//! Only the footer's pixels belong here. The modal keeps its existing controls and commands.
use super::layout;
use crate::desktop::{modal_shell::bgr, preferences_dialog::graphite};
use neuro_mini_ui::{
    form::{Button, ButtonState, Form},
    theme::{Density, Interaction, Preference},
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::*, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

pub(super) struct Footer {
    form: Form,
    mode: Preference,
}
impl Footer {
    pub(super) unsafe fn new(owner: HWND, mode: Preference) -> Result<Self> {
        let form = Form::new(
            graphite::resolve(mode),
            Density::Normal,
            GetDpiForWindow(owner).max(96),
        )?;
        Ok(Self { form, mode })
    }
    pub(super) unsafe fn bind(&self, hwnd: HWND) -> Result<()> {
        crate::desktop::modal_shell::bind_profile(hwnd, self.mode)
    }
    pub(super) fn colors(&self) -> (u32, u32) {
        let c = self.form.theme().colors();
        (c.panel, c.line)
    }
    pub(super) unsafe fn message(
        &self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        error: bool,
    ) -> Option<isize> {
        match msg {
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DPICHANGED => {
                let theme = graphite::resolve(self.mode);
                if theme != self.form.theme() || msg == WM_DPICHANGED {
                    self.form.set_theme(theme);
                    let _ = RedrawWindow(
                        Some(hwnd),
                        None,
                        None,
                        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
                    );
                }
            }
            WM_CTLCOLORSTATIC
                if lp.0 != 0 && GetDlgCtrlID(HWND(lp.0 as *mut _)) == layout::STATUS_LABEL_ID =>
            {
                let dc = HDC(wp.0 as *mut _);
                let c = self.form.theme().colors();
                let ink = if error {
                    neuro_mini_ui::theme::Feedback::Danger.ink(self.form.theme())
                } else {
                    c.muted
                };
                let _ = SetTextColor(dc, bgr(ink));
                let _ = SetBkColor(dc, bgr(c.panel));
                let _ = SetDCBrushColor(dc, bgr(c.panel));
                return Some(GetStockObject(DC_BRUSH).0 as isize);
            }
            _ => {}
        }
        None
    }
    pub(super) unsafe fn draw(&self, item: &DRAWITEMSTRUCT) -> bool {
        let kind = match item.CtlID as i32 {
            id if id == IDOK.0 => Button::Primary,
            id if id == IDCANCEL.0 => Button::Secondary,
            _ => return false,
        };
        // On resource failure let the original owner-draw renderer take over.
        let dpi = GetDpiForWindow(item.hwndItem);
        if dpi != self.form.dpi() && self.form.set_dpi(dpi).is_err() {
            return false;
        }
        let interaction = if item.itemState.0 & ODS_DISABLED.0 != 0 {
            Interaction::Disabled
        } else if item.itemState.0 & ODS_SELECTED.0 != 0 {
            Interaction::Pressed
        } else if item.itemState.0 & ODS_HOTLIGHT.0 != 0
            || !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid()
        {
            Interaction::Hover
        } else {
            Interaction::Idle
        };
        let mut text = [0u16; 128];
        let len = GetWindowTextW(item.hwndItem, &mut text) as usize;
        let state = ButtonState {
            kind,
            checked: false,
            interaction,
            focus: item.itemState.0 & ODS_FOCUS.0 != 0,
        };
        len > 0
            && self
                .form
                .paint_button(item.hDC, item.rcItem, state, &mut text[..len])
                .is_ok()
    }
}
