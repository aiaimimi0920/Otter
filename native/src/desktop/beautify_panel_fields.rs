//! Native keyboard-accessible choices and numeric fields mutate only the current export draft.
use super::*;
use windows::{
    core::{Error, HSTRING},
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

const PRESETS: [&str; 10] = [
    "export-original-preset",
    "beautify-sunset",
    "beautify-ocean",
    "beautify-violet",
    "beautify-mint",
    "beautify-slate",
    "beautify-white",
    "beautify-graphite",
    "beautify-transparent",
    "beautify-custom",
];
const HEADERS: [&str; 3] = [
    "beautify-header-none",
    "beautify-header-mac",
    "beautify-header-windows",
];

pub(super) unsafe fn select(h: HWND, id: i32, index: usize) {
    SendDlgItemMessageW(h, id, CB_SETCURSEL, WPARAM(index), LPARAM(0));
}
impl Controls {
    pub(in super::super) unsafe fn valid_numbers(&self, h: HWND) -> bool {
        Self::parse_ratio(&super::super::read_field(h, ASPECT)).is_some()
            && [(PADDING, 256), (RADIUS, 48)].into_iter().all(|(id, max)| {
                super::super::read_field(h, id)
                    .parse::<u32>()
                    .is_ok_and(|n| n <= max)
            })
    }
    pub(in super::super) unsafe fn initialize(&self, h: HWND) -> Result<()> {
        for (_, ratio) in RATIOS {
            let value = HSTRING::from(ratio);
            if SendDlgItemMessageW(
                h,
                ASPECT,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(value.as_ptr() as isize),
            )
            .0 < 0
            {
                return Err(Error::from(E_OUTOFMEMORY));
            }
        }
        SendDlgItemMessageW(h, ASPECT, CB_LIMITTEXT, WPARAM(9), LPARAM(0));
        select(h, ASPECT, 0);
        for (id, keys) in [
            (BACKGROUND, PRESETS.as_slice()),
            (HEADER, HEADERS.as_slice()),
        ] {
            for key in keys {
                let string = HSTRING::from(text(key));
                if SendDlgItemMessageW(
                    h,
                    id,
                    CB_ADDSTRING,
                    WPARAM(0),
                    LPARAM(string.as_ptr() as isize),
                )
                .0 < 0
                {
                    return Err(Error::from(E_OUTOFMEMORY));
                }
            }
        }
        for (id, n) in [(PADDING, self.padding), (RADIUS, self.radius)] {
            crate::desktop::dialog_controls::edit(GetDlgItem(Some(h), id)?)?;
            SendDlgItemMessageW(h, id, 0xc5, WPARAM(3), LPARAM(0));
            label(h, id, &n.to_string())?;
        }
        Ok(())
    }

    pub(in super::super) unsafe fn event(
        &mut self,
        h: HWND,
        id: i32,
        notify: u16,
        shadow: Option<u8>,
    ) -> bool {
        let selected = || SendDlgItemMessageW(h, id, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 as usize;
        match id {
            BACKGROUND if notify == CBN_SELCHANGE as u16 => {
                let n = selected();
                if n >= PRESETS.len() {
                    return false;
                }
                self.enabled = n != 0;
                self.background = n.saturating_sub(1);
            }
            HEADER if notify == CBN_SELCHANGE as u16 => {
                self.header = match selected() {
                    0 => Header::None,
                    1 => Header::Mac,
                    2 => Header::Windows,
                    _ => return false,
                };
                self.enabled = true;
            }
            PADDING | RADIUS if notify == EN_CHANGE as u16 => {
                let max = if id == PADDING { 256 } else { 48 };
                let Some(n) = super::super::read_field(h, id)
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n <= max)
                else {
                    return false;
                };
                let field = if id == PADDING {
                    &mut self.padding
                } else {
                    &mut self.radius
                };
                if *field == n {
                    return false;
                }
                *field = n;
                self.enabled = true;
            }
            313 if notify == super::super::layout::QUALITY_CHANGED => {
                let Some(n) = shadow else {
                    return false;
                };
                self.strength = n;
                self.enabled = true;
            }
            ASPECT if notify == CBN_SELCHANGE as u16 => {
                let Some((_, name)) = RATIOS.get(selected()) else {
                    return false;
                };
                return self.set_ratio(name);
            }
            ASPECT if notify == CBN_EDITCHANGE as u16 => {
                return self.set_ratio(&super::super::read_field(h, id))
            }
            FIRST_COLOR | LAST_COLOR if notify == BN_CLICKED as u16 => {
                return self.choose_color(h, id)
            }
            _ => return false,
        }
        true
    }
}
