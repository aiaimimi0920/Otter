//! DPI-cached GDI fonts, capture-protected tooltip and live microphone meter.
use super::*;
use crate::desktop::modal_shell::{self, aa};
use std::cell::{Cell, RefCell};
use windows::Win32::UI::{
    Controls::{
        InitCommonControlsEx, SetWindowTheme, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX,
        TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_NEWTOOLRECTW,
        TTM_SETMAXTIPWIDTH, TTM_SETTIPBKCOLOR, TTM_SETTIPTEXTCOLOR, TTM_UPDATETIPTEXTW,
        TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
    },
    HiDpi::GetDpiForWindow,
};

use neuro_mini_ui::theme::{Feedback, Graphite};

#[derive(Default)]
pub(super) struct FontPool {
    dpi: Cell<u32>,
    regular: Cell<HFONT>,
    bold: Cell<HFONT>,
    mono: Cell<HFONT>,
    compact: Cell<HFONT>,
    badge: Cell<HFONT>,
    tooltip: Cell<HWND>,
    tooltip_theme: Cell<Option<Graphite>>,
    tips: RefCell<Vec<(HWND, HSTRING)>>,
}

pub(super) unsafe fn exclude_from_capture(hwnd: HWND) -> Result<()> {
    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(hwnd, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    Ok(())
}

unsafe fn make_font(dpi: u32, dip_h: i32, weight: i32, face: &str) -> HFONT {
    let mut lf = LOGFONTW::default();
    let _ = GetObjectW(
        GetStockObject(DEFAULT_GUI_FONT),
        std::mem::size_of::<LOGFONTW>() as i32,
        Some((&mut lf as *mut LOGFONTW).cast()),
    );
    lf.lfHeight = -((dip_h * dpi as i32 + 48) / 96).max(1);
    lf.lfWidth = 0;
    lf.lfWeight = weight;
    lf.lfFaceName = [0; 32];
    for (dst, src) in lf.lfFaceName.iter_mut().zip(face.encode_utf16()) {
        *dst = src;
    }
    CreateFontIndirectW(&lf)
}

unsafe fn tool_info(owner: HWND, child: HWND, text: &HSTRING) -> TTTOOLINFOW {
    TTTOOLINFOW {
        cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd: owner,
        uId: child.0 as usize,
        lpszText: windows::core::PWSTR(text.as_ptr() as *mut _),
        ..Default::default()
    }
}

impl FontPool {
    pub(super) fn tooltip(&self) -> HWND {
        self.tooltip.get()
    }

    pub(super) unsafe fn sync_tooltip(&self) {
        let tip = self.tooltip.get();
        let t = appearance::current();
        if tip.is_invalid() || self.tooltip_theme.replace(Some(t)) == Some(t) {
            return;
        }
        let c = t.colors();
        for (msg, rgb) in [(TTM_SETTIPBKCOLOR, c.panel), (TTM_SETTIPTEXTCOLOR, c.text)] {
            SendMessageW(
                tip,
                msg,
                Some(WPARAM(modal_shell::bgr(rgb).0 as usize)),
                None,
            );
        }
    }

    pub(super) unsafe fn sync_dpi(&self, hwnd: HWND) {
        let dpi = GetDpiForWindow(hwnd).max(96);
        if self.dpi.get() == dpi && !self.regular.get().is_invalid() {
            return;
        }
        self.clear_fonts();
        self.dpi.set(dpi);
        self.regular
            .set(make_font(dpi, 12, 400, "Microsoft YaHei UI"));
        self.bold.set(make_font(dpi, 12, 600, "Microsoft YaHei UI"));
        self.mono.set(make_font(dpi, 11, 600, "Consolas"));
        self.compact
            .set(make_font(dpi, 10, 500, "Microsoft YaHei UI"));
        self.badge.set(make_font(dpi, 9, 700, "Segoe UI"));
        let tip = self.tooltip.get();
        if !tip.is_invalid() {
            SendMessageW(
                tip,
                TTM_SETMAXTIPWIDTH,
                None,
                Some(LPARAM(modal_shell::px(hwnd, 360) as isize)),
            );
        }
    }

    pub(super) unsafe fn bind_tooltips(&self, owner: HWND, pairs: &[(i32, &str)]) {
        self.bind_tooltips_with(owner, pairs, |tip| exclude_from_capture(tip));
    }

    unsafe fn bind_tooltips_with(
        &self,
        owner: HWND,
        pairs: &[(i32, &str)],
        protect: impl FnOnce(HWND) -> Result<()>,
    ) {
        if self.tooltip.get().is_invalid() {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_WIN95_CLASSES,
            });
            if let Ok(tip) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            ) {
                // This is a separate top-level HWND: the HUD's affinity does not
                // protect it. Never register or show an unprotected tooltip.
                if protect(tip).is_err() {
                    let _ = DestroyWindow(tip);
                    return;
                }
                // ComCtl32 v6 otherwise ignores TTM_SETTIP(BK|TEXT)COLOR.
                let _ = SetWindowTheme(tip, w!(""), w!(""));
                SendMessageW(
                    tip,
                    TTM_SETMAXTIPWIDTH,
                    None,
                    Some(LPARAM(modal_shell::px(owner, 360) as isize)),
                );
                self.tooltip.set(tip);
                self.sync_tooltip();
            }
        }
        let tip = self.tooltip.get();
        if tip.is_invalid() {
            return;
        }
        let mut store = self.tips.borrow_mut();
        for &(id, label) in pairs {
            let Ok(child) = GetDlgItem(Some(owner), id) else {
                continue;
            };
            let hs = HSTRING::from(label);
            let update = store.iter().any(|(h, _)| *h == child);
            if let Some(slot) = store.iter_mut().find(|(h, _)| *h == child) {
                slot.1 = hs;
                let info = tool_info(owner, child, &slot.1);
                SendMessageW(
                    tip,
                    TTM_UPDATETIPTEXTW,
                    None,
                    Some(LPARAM((&info as *const TTTOOLINFOW) as isize)),
                );
            } else {
                store.push((child, hs));
                let held = &store.last().expect("pushed").1;
                let info = tool_info(owner, child, held);
                SendMessageW(
                    tip,
                    TTM_ADDTOOLW,
                    None,
                    Some(LPARAM((&info as *const TTTOOLINFOW) as isize)),
                );
            }
            // Disabled buttons do not receive mouse messages. Register the same
            // rectangle on their parent for those slots, including after DPI changes.
            if let Some((_, held)) = store.iter().find(|(h, _)| *h == child) {
                let mut info = tool_info(owner, child, held);
                info.uFlags = TTF_SUBCLASS;
                info.uId = id as usize;
                if GetWindowRect(child, &mut info.rect).is_ok() {
                    let mut corners = [
                        POINT {
                            x: info.rect.left,
                            y: info.rect.top,
                        },
                        POINT {
                            x: info.rect.right,
                            y: info.rect.bottom,
                        },
                    ];
                    MapWindowPoints(None, Some(owner), &mut corners);
                    info.rect = RECT {
                        left: corners[0].x,
                        top: corners[0].y,
                        right: corners[1].x,
                        bottom: corners[1].y,
                    };
                    let data = Some(LPARAM((&info as *const TTTOOLINFOW) as isize));
                    if update {
                        SendMessageW(tip, TTM_NEWTOOLRECTW, None, data);
                        SendMessageW(tip, TTM_UPDATETIPTEXTW, None, data);
                    } else {
                        SendMessageW(tip, TTM_ADDTOOLW, None, data);
                    }
                }
            }
        }
    }

    unsafe fn select(&self, dc: HDC, hwnd: HWND, cell: &Cell<HFONT>) -> HGDIOBJ {
        self.sync_dpi(hwnd);
        let hf = cell.get();
        let obj = if !hf.is_invalid() {
            HGDIOBJ(hf.0)
        } else {
            GetStockObject(DEFAULT_GUI_FONT)
        };
        SelectObject(dc, obj)
    }

    pub(super) unsafe fn select_regular(&self, dc: HDC, hwnd: HWND) -> HGDIOBJ {
        self.select(dc, hwnd, &self.regular)
    }

    pub(super) unsafe fn select_bold(&self, dc: HDC, hwnd: HWND) -> HGDIOBJ {
        self.select(dc, hwnd, &self.bold)
    }

    pub(super) unsafe fn select_mono(&self, dc: HDC, hwnd: HWND) -> HGDIOBJ {
        self.select(dc, hwnd, &self.mono)
    }

    pub(super) unsafe fn select_compact(&self, dc: HDC, hwnd: HWND) -> HGDIOBJ {
        self.select(dc, hwnd, &self.compact)
    }

    pub(super) unsafe fn select_badge(&self, dc: HDC, hwnd: HWND) -> HGDIOBJ {
        self.select(dc, hwnd, &self.badge)
    }

    unsafe fn clear_fonts(&self) {
        self.dpi.set(0);
        for cell in [
            &self.regular,
            &self.bold,
            &self.mono,
            &self.compact,
            &self.badge,
        ] {
            let hf = cell.replace(HFONT::default());
            if !hf.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hf.0));
            }
        }
    }

    pub(super) unsafe fn clear(&self) {
        self.clear_fonts();
        let tip = self.tooltip.replace(HWND::default());
        self.tooltip_theme.set(None);
        if !tip.is_invalid() && IsWindow(Some(tip)).as_bool() {
            let _ = DestroyWindow(tip);
        }
        self.tips.borrow_mut().clear();
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;

    #[test]
    fn tooltip_protection_failure_destroys_only_the_tip_and_success_is_verified() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let owner = crate::desktop::Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    10,
                    10,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let theme = FontPool::default();
            let failed = Cell::new(HWND::default());
            theme.bind_tooltips_with(owner.0, &[], |tip| {
                failed.set(tip);
                Err(Error::from(E_ACCESSDENIED))
            });
            assert!(!failed.get().is_invalid());
            assert!(!IsWindow(Some(failed.get())).as_bool());
            assert!(theme.tooltip.get().is_invalid());
            assert!(theme.tips.borrow().is_empty());
            assert!(IsWindow(Some(owner.0)).as_bool());
            theme.bind_tooltips(owner.0, &[]);
            let tip = theme.tooltip.get();
            assert!(!tip.is_invalid());
            let mut affinity = 0;
            GetWindowDisplayAffinity(tip, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            drop(theme);
            assert!(!IsWindow(Some(tip)).as_bool());
        });
    }
}

impl Drop for FontPool {
    fn drop(&mut self) {
        unsafe {
            self.clear();
        }
    }
}

pub(super) unsafe fn draw_vu_bars(
    h: HWND,
    dc: HDC,
    right_edge: i32,
    cy: i32,
    vu: u16,
    active: bool,
    muted: bool,
) {
    let bw = modal_shell::px(h, 2).max(2);
    let gap = modal_shell::px(h, 2).max(1);
    let max_h = modal_shell::px(h, 12).max(6);
    let thresholds = [40u16, 260, 620];
    let total_w = bw * 3 + gap * 2;
    let x0 = right_edge - total_w;
    let t = appearance::current();
    for (i, thresh) in thresholds.into_iter().enumerate() {
        let full_h = max_h * (i as i32 + 2) / 4;
        let lit = active && !muted && vu >= thresh;
        let h_px = if lit { full_h } else { (full_h / 3).max(2) };
        let color = if !active || muted {
            t.colors().dim
        } else if lit {
            Feedback::Success.ink(t)
        } else {
            t.colors().scroll
        };
        let bx = x0 + i as i32 * (bw + gap);
        let top = cy + max_h / 2 - h_px;
        aa::fill(
            dc,
            RECT {
                left: bx,
                top,
                right: bx + bw,
                bottom: cy + max_h / 2,
            },
            color,
        );
    }
}
