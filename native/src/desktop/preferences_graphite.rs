//! One form per preferences window. Preview is private to the draft until Apply succeeds.
use super::{
    preferences_layout::{Layout, Page},
    preferences_theme::{install_theme_segment, px},
    preferences_window::WindowHost,
};
use neuro_mini_ui::{
    form::Button,
    theme::{Graphite, Preference},
};
use windows::core::{w, Result};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, RedrawWindow, SetWindowRgn, RDW_ALLCHILDREN, RDW_INVALIDATE,
};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageW, SetWindowPos, ShowWindow, BM_SETCHECK, SWP_NOACTIVATE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE,
};

const FIRST: u16 = 580;
const MODES: [(Preference, &str); 3] = [
    (Preference::System, "preferences-theme-system"),
    (Preference::Light, "preferences-theme-light"),
    (Preference::Dark, "preferences-theme-dark"),
];

pub(in crate::desktop) fn resolve(mode: Preference) -> Graphite {
    if mode != Preference::System {
        return mode.resolve(Graphite::Dark);
    }
    let mut light = 0u32;
    let mut size = 4;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if result == ERROR_SUCCESS && size == 4 && light == 1 {
        Graphite::Light
    } else {
        Graphite::Dark
    }
}

impl WindowHost {
    pub(super) unsafe fn create_picker(&mut self, hwnd: HWND) -> Result<()> {
        for (i, (mode, key)) in MODES.into_iter().enumerate() {
            let control = self.form.button(
                hwnd,
                FIRST + i as u16,
                crate::ui_text::text(key),
                Button::Segment {
                    first: i == 0,
                    last: i == 2,
                },
            )?;
            install_theme_segment(control, &self.form, i)?;
            self.picker[i] = control;
            SendMessageW(
                control,
                BM_SETCHECK,
                Some(WPARAM((self.state.draft.general.theme == mode) as usize)),
                None,
            );
        }
        Ok(())
    }

    pub(super) unsafe fn place_picker(&self, hwnd: HWND, lay: &Layout) {
        let row = lay
            .rows
            .first()
            .filter(|_| self.state.page == Page::General);
        let h = px(self.dpi, 30);
        let top = row.map_or(0, |r| (r.top + r.bottom - h) / 2);
        let bottom = top + h;
        let show = row.is_some() && bottom > lay.sheet.top && top < lay.sheet.bottom;
        if !show && self.picker.contains(&GetFocus()) {
            let _ = SetFocus(Some(hwnd));
        }
        let right = row.map_or(0, |r| r.right - px(self.dpi, 18));
        let edges = [
            right - px(self.dpi, 252),
            right - px(self.dpi, 144),
            right - px(self.dpi, 72),
            right,
        ];
        for (i, child) in self.picker.iter().copied().enumerate() {
            if !show {
                let _ = ShowWindow(child, SW_HIDE);
                continue;
            }
            let width = edges[i + 1] - edges[i];
            // Clip the child, not the glyphs' layout, as a row scrolls under the header.
            let clip = CreateRectRgn(
                0,
                (lay.sheet.top - top).max(0),
                width,
                (lay.sheet.bottom - top).min(h),
            );
            if clip.is_invalid() || SetWindowRgn(child, Some(clip), false) == 0 {
                if !clip.is_invalid() {
                    let _ = DeleteObject(clip.into());
                }
                let _ = ShowWindow(child, SW_HIDE);
                continue;
            }
            let _ = SetWindowPos(
                child,
                None,
                edges[i],
                top,
                width,
                h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }

    pub(super) unsafe fn pick(&mut self, hwnd: HWND, id: i32, source: LPARAM) -> bool {
        let index = (id - i32::from(FIRST)) as usize;
        let Some(&(mode, _)) = MODES.get(index) else {
            return false;
        };
        if self.state.page != Page::General
            || self.picker[index].0 as isize != source.0
            || self.state.done
        {
            return false;
        }
        self.state.draft.general.theme = mode;
        self.refresh_theme(hwnd, resolve(mode));
        true
    }

    pub(super) unsafe fn refresh_theme(&self, hwnd: HWND, theme: Graphite) {
        if theme == self.form.theme() {
            return;
        }
        self.form.set_theme(theme);
        self.update_frame(hwnd);
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }

    pub(super) unsafe fn update_frame(&self, hwnd: HWND) {
        apply_frame(hwnd, self.form.theme());
    }
}

// Owned sheets receive system broadcasts independently of their disabled owner.
// Use its draft preference, never the last applied application theme.
pub(super) struct SheetTheme {
    mode: Preference,
    pub(super) form: neuro_mini_ui::form::Form,
}
impl SheetTheme {
    pub(super) fn new(mode: Preference, dpi: u32) -> Result<Self> {
        let form = neuro_mini_ui::form::Form::new(
            resolve(mode),
            neuro_mini_ui::theme::Density::Normal,
            dpi,
        )?;
        Ok(Self { mode, form })
    }

    pub(super) unsafe fn install(&self, hwnd: HWND) {
        apply_frame(hwnd, self.form.theme());
        let corner = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            4,
        );
    }

    pub(super) unsafe fn refresh(&self, hwnd: HWND) {
        let theme = resolve(self.mode);
        if self.form.theme() != theme {
            self.form.set_theme(theme);
            self.install(hwnd);
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
    }
}

unsafe fn apply_frame(hwnd: HWND, theme: Graphite) {
    let dark = i32::from(theme == Graphite::Dark);
    let border = super::pin_layer_tree_paint::gdi_rgb(theme.colors().line).0;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        std::ptr::from_ref(&dark).cast(),
        4,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        std::ptr::from_ref(&border).cast(),
        4,
    );
}
