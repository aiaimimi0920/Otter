//! Keep the native menu loop (including F10, arrows, Esc and command IDs).
//! Only visual rows belong to Tile; item data is an index, never a Rust pointer.
use super::*;
use crate::desktop::{
    chrome_skin,
    modal_shell::{aa, bgr, px},
    strip_theme,
    tool_panel::font,
};
use windows::core::HSTRING;
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawTextW, GetTextExtentPoint32W, RestoreDC, SaveDC,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HBRUSH, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_GRAYED, ODS_HOTLIGHT,
    ODS_SELECTED, ODT_MENU,
};

const OUTPUTS: usize = 4;
struct Row {
    label: String,
    resolution: Option<String>,
}
pub(super) struct Bar {
    rows: Vec<Row>,
    brush: Cell<HBRUSH>,
}

// The HMENU borrows its background brush until the window destroys the menu.
impl Drop for Bar {
    fn drop(&mut self) {
        if !self.brush.get().is_invalid() {
            unsafe {
                let _ = DeleteObject(self.brush.get().into());
            }
        }
    }
}
struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

impl Bar {
    pub(super) fn new(outputs: &[crate::tile_outputs::TileOutput]) -> Self {
        let mut rows: Vec<_> = [
            "integration-request-pairing",
            "integration-wait-approval",
            "integration-renew-authorization",
            "integration-start-output",
        ]
        .into_iter()
        .map(|key| Row {
            label: crate::ui_text::text(key).into(),
            resolution: None,
        })
        .collect();
        rows.extend(outputs.iter().map(|output| Row {
            label: output.name.replace(['\r', '\n', '\t', '\0'], " "),
            resolution: Some(format!("{}×{}", output.width, output.height)),
        }));
        Self {
            rows,
            brush: Cell::default(),
        }
    }

    pub(super) unsafe fn install(&self, hwnd: HWND) -> Result<()> {
        let menu = Menu(CreateMenu()?);
        let popup = Menu(CreatePopupMenu()?);
        for (i, row) in self.rows[..OUTPUTS - 1].iter().enumerate() {
            AppendMenuW(menu.0, MF_STRING, i + 1, &HSTRING::from(row.label.as_str()))?;
        }
        for (i, row) in self.rows[OUTPUTS..].iter().enumerate() {
            let title = format!(
                "{} · {}",
                row.label.replace('&', "&&"),
                row.resolution.as_deref().unwrap_or_default()
            );
            AppendMenuW(popup.0, MF_STRING, 100 + i, &HSTRING::from(title))?;
        }
        AppendMenuW(
            menu.0,
            MF_POPUP,
            popup.0 .0 as usize,
            &HSTRING::from(self.rows[OUTPUTS - 1].label.as_str()),
        )?;
        let submenu = popup.0;
        std::mem::forget(popup); // The parent menu now owns its submenu, including on failure.
        if crate::desktop::surface_control_colors::enabled() {
            for i in 0..self.rows.len() {
                let (target, pos) = if i < OUTPUTS {
                    (menu.0, i)
                } else {
                    (submenu, i - OUTPUTS)
                };
                SetMenuItemInfoW(
                    target,
                    pos as u32,
                    true,
                    &MENUITEMINFOW {
                        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_DATA | MIIM_FTYPE,
                        fType: MFT_OWNERDRAW,
                        dwItemData: i + 1,
                        ..Default::default()
                    },
                )?;
            }
            self.background(menu.0)?;
        }
        SetMenu(hwnd, Some(menu.0))?;
        std::mem::forget(menu); // DestroyWindow owns the attached bar.
        Ok(())
    }

    unsafe fn background(&self, menu: HMENU) -> Result<()> {
        let brush = CreateSolidBrush(bgr(strip_theme::current().colors().panel));
        if brush.is_invalid() {
            return Err(fail("Tile menu brush unavailable"));
        }
        let result = SetMenuInfo(
            menu,
            &MENUINFO {
                cbSize: std::mem::size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
                hbrBack: brush,
                ..Default::default()
            },
        );
        let old = if result.is_ok() {
            self.brush.replace(brush)
        } else {
            brush
        };
        if !old.is_invalid() {
            let _ = DeleteObject(old.into());
        }
        result
    }

    pub(super) unsafe fn message(
        &self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> Option<LRESULT> {
        match msg {
            WM_MEASUREITEM if wp.0 == 0 => {
                let item = &mut *(lp.0 as *mut MEASUREITEMSTRUCT);
                if item.CtlType != ODT_MENU {
                    return None;
                }
                self.rows.get(item.itemData.checked_sub(1)?)?;
                let (width, height) = match item.itemData {
                    1 => (168, 46),
                    2 => (138, 46),
                    3 => (164, 46),
                    OUTPUTS => (134, 46),
                    _ => (288, 36),
                };
                item.itemWidth = px(hwnd, width) as u32;
                item.itemHeight = px(hwnd, height) as u32;
            }
            WM_DRAWITEM if wp.0 == 0 => {
                let item = &*(lp.0 as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_MENU {
                    return None;
                }
                let row = self.rows.get(item.itemData.checked_sub(1)?)?;
                draw(hwnd, item, row);
            }
            WM_MENUCHAR if !self.brush.get().is_invalid() => {
                let menu = HMENU(lp.0 as _);
                let root = GetMenu(hwnd);
                let rows = if menu == root {
                    &self.rows[..OUTPUTS]
                } else if menu == GetSubMenu(root, OUTPUTS as i32 - 1) {
                    &self.rows[OUTPUTS..]
                } else {
                    return None;
                };
                // A repeated initial cycles the highlight; it must not silently authorize.
                let key = char::from_u32((wp.0 & 0xffff) as u32)?;
                let mut matches = rows.iter().enumerate().filter(|(_, row)| {
                    row.label
                        .chars()
                        .next()
                        .is_some_and(|c| c.eq_ignore_ascii_case(&key))
                });
                let (first, _) = matches.next()?;
                let mut selected = first;
                let mut action = MNC_EXECUTE;
                let mut previous = first;
                for (next, _) in matches {
                    action = MNC_SELECT;
                    if GetMenuState(menu, previous as u32, MF_BYPOSITION) & MF_HILITE.0 != 0 {
                        selected = next;
                        break;
                    }
                    previous = next;
                }
                return Some(LRESULT(((action << 16) | selected as u32) as isize));
            }
            _ => return None,
        }
        Some(LRESULT(1))
    }
}

pub(super) unsafe fn refresh(hwnd: HWND) {
    let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() else {
        return;
    };
    if !state.closed.get() && !state.bar.brush.get().is_invalid() {
        if let Err(error) = state
            .bar
            .background(GetMenu(hwnd))
            .and_then(|()| DrawMenuBar(hwnd))
        {
            eprintln!("tile-menu-theme: {error}");
        }
    }
}

unsafe fn draw(hwnd: HWND, item: &DRAWITEMSTRUCT, row: &Row) {
    let c = strip_theme::current().colors();
    let dc = item.hDC;
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    let p = |dip| px(hwnd, dip);
    let rect = item.rcItem;
    let hot = item.itemState.0 & (ODS_HOTLIGHT.0 | ODS_SELECTED.0 | ODS_FOCUS.0) != 0;
    let enabled = item.itemState.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) == 0;
    let primary = item.itemData == OUTPUTS;
    let role = if primary {
        chrome_skin::Command::Primary
    } else {
        chrome_skin::Command::Standard
    };
    let style = chrome_skin::command(role, chrome_skin::interaction(enabled, hot, false), hot);
    aa::fill(dc, rect, c.panel);
    if primary || hot {
        let bounds = aa::inset(rect, p(3));
        aa::rounded(
            dc,
            bounds,
            p(5),
            style.fill,
            style.focus.map_or(style.edge, |focus| focus.0),
        );
    }
    SelectObject(dc, font::object(hwnd));
    SetBkMode(dc, TRANSPARENT);
    let base = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
    let mut text = RECT {
        left: rect.left + p(9),
        right: rect.right - p(9),
        ..rect
    };
    let mut label = row.label.encode_utf16().collect::<Vec<_>>();
    let align = if let Some(size) = &row.resolution {
        chrome::glyph(hwnd, dc, &mut text, chrome::Glyph::Display, style.ink);
        let mut column = RECT {
            left: text.right - p(96),
            ..text
        };
        SetTextColor(dc, bgr(c.muted));
        DrawTextW(
            dc,
            &mut size.encode_utf16().collect::<Vec<_>>(),
            &mut column,
            base | DT_RIGHT,
        );
        text.right = column.left - p(8);
        DT_LEFT
    } else if primary {
        let arrow = RECT {
            left: text.right - p(18),
            ..text
        };
        aa::combo_chevron(dc, arrow, p(10), style.ink);
        text.right = arrow.left;
        DT_CENTER
    } else {
        let mut extent = SIZE::default();
        let room = text.right - text.left - p(20);
        // Long translations take precedence over optional icon decoration.
        if GetTextExtentPoint32W(dc, &label, &mut extent).as_bool() && extent.cx <= room {
            text.left += (room - extent.cx) / 2;
            let glyph = match item.itemData {
                1 => chrome::Glyph::Pair,
                2 => chrome::Glyph::Waiting,
                _ => chrome::Glyph::Renew,
            };
            chrome::glyph(hwnd, dc, &mut text, glyph, c.muted);
            DT_LEFT
        } else {
            DT_CENTER
        }
    };
    SetTextColor(dc, bgr(style.ink));
    DrawTextW(dc, &mut label, &mut text, base | align);
    let _ = RestoreDC(dc, saved);
}
