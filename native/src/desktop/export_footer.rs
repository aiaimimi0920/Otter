//! Only the footer's pixels belong here. The modal keeps its existing controls and commands.
use super::layout;
use crate::desktop::{modal_shell::bgr, preferences_dialog::graphite};
use neuro_mini_ui::{
    form::{Button, ButtonState, Form},
    theme::{Density, Face, Interaction, Metrics, Preference, Surface},
};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DrawTextW, GetStockObject, InflateRect, RedrawWindow, RestoreDC, SaveDC, SelectObject,
    SetBkColor, SetBkMode, SetDCBrushColor, SetTextColor, DC_BRUSH, DT_CENTER, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
    TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgCtrlID, GetPropW, GetWindowTextW, IDCANCEL, IDOK, WM_CTLCOLORSTATIC, WM_DPICHANGED,
    WM_SETTINGCHANGE, WM_THEMECHANGED,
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
                .paint(item.hDC, item.rcItem, state, &mut text[..len])
                .is_ok()
    }

    unsafe fn paint(
        &self,
        dc: HDC,
        bounds: RECT,
        state: ButtonState,
        text: &mut [u16],
    ) -> Result<()> {
        if state.kind != Button::Primary || state.interaction == Interaction::Disabled {
            return self.form.paint_button(dc, bounds, state, text);
        }
        // The form owns the DPI font, primary face and focus ring. Its default
        // label ink is not Otter's on-lime color, so composite our label once.
        let density = self.form.density();
        let gap = Metrics::new(self.form.dpi(), density).focus_margin;
        let mut area = bounds;
        let _ = InflateRect(&mut area, -gap, -gap);
        let button = Surface {
            bounds: area,
            density,
            face: Face::Primary,
            interaction: state.interaction,
            keyboard_focus: state.focus,
        };
        neuro_mini_ui::paint_batch::control(dc, bounds, |out| {
            self.form.panel(out, bounds, &[button])?;
            let font = self.form.body_font();
            let saved = SaveDC(out);
            if saved == 0 {
                return Err(windows::core::Error::from_win32());
            }
            let old = SelectObject(out, font.handle().into());
            let _ = SetBkMode(out, TRANSPARENT);
            let _ = SetTextColor(out, bgr(crate::desktop::modal_shell::controls::EXPORT_INK));
            let height = DrawTextW(
                out,
                text,
                &mut area,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            RestoreDC(out, saved).ok()?;
            if old.is_invalid() || height == 0 {
                return Err(windows::core::Error::from_win32());
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[test]
fn export_footer_renders_lime_and_caption_ink_in_both_themes() {
    use crate::software_dib::Bitmap;
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    for mode in [Preference::Light, Preference::Dark] {
        for dpi in [96, 144] {
            let form = Form::new(graphite::resolve(mode), Density::Normal, dpi).unwrap();
            let footer = Footer { form, mode };
            let (width, height) = (dpi, dpi * 40 / 96);
            let bounds = RECT {
                right: width as i32,
                bottom: height as i32,
                ..Default::default()
            };
            let state = ButtonState {
                kind: Button::Primary,
                checked: false,
                interaction: Interaction::Idle,
                focus: true,
            };
            let mut bytes = vec![0; (width * height * 4) as usize];
            unsafe {
                let bitmap = Bitmap::new(D2D_SIZE_U { width, height }).unwrap();
                // A wide stem gives fully covered pixels even with ClearType.
                footer
                    .paint(bitmap.dc(), bounds, state, &mut [0x2588])
                    .unwrap();
                bitmap.copy_rect(0, 0, width, &mut bytes).unwrap();
            }
            let pixel = |x, y| {
                let i = ((y * width + x) * 4u32) as usize;
                u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) & 0xffffff
            };
            assert_eq!(pixel(width / 4, height / 2), 0xd9ff38, "{mode:?} @ {dpi}");
            assert!(
                (width / 3..width * 2 / 3).any(|x| pixel(x, height / 2) == 0x10150e),
                "{mode:?} @ {dpi}"
            );
        }
    }
}
