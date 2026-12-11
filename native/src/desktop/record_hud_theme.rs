//! DPI-cached GDI `HFONT` pool, dark excluded Win32 tooltip controller,
//! Pin-Strip-aligned (`neuro_mini_ui` `#090C11` + `#D9FF38`) palette, and 3-bar VU meter.
use super::*;
use crate::desktop::modal_shell::{self, aa};
use std::cell::{Cell, RefCell};
use windows::Win32::UI::{
    Controls::{
        InitCommonControlsEx, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, TOOLTIPS_CLASSW,
        TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTM_SETTIPBKCOLOR,
        TTM_SETTIPTEXTCOLOR, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
    },
    HiDpi::GetDpiForWindow,
};

pub(super) const BG_DOCK: u32 = 0x090C11;
pub(super) const BORDER_DOCK: u32 = 0x292C31;
pub(super) const PILL_BG: u32 = 0x1F242C;
pub(super) const PILL_HOVER: u32 = 0x2B313A;
pub(super) const ACTIVE_BG: u32 = 0x333C27;
pub(super) const ACTIVE_BORDER: u32 = 0xD9FF38;
pub(super) const ICON_IDLE: u32 = 0xC3C5BF;
pub(super) const PRIMARY_CTA: u32 = 0xD9FF38;
pub(super) const PRIMARY_HOVER: u32 = 0xE5FF6B;
pub(super) const PRIMARY_PRESSED: u32 = 0xC2E826;
pub(super) const PRIMARY_INK: u32 = 0x10140C;
pub(super) const REC_RED: u32 = 0xFF4D5E;
pub(super) const STOP_BG: u32 = 0x2B171D;
pub(super) const STOP_HOVER: u32 = 0x3C1E26;
pub(super) const VU_GREEN: u32 = 0xD9FF38;
pub(super) const TEXT_MAIN: u32 = 0xF7F8EF;
pub(super) const TEXT_MUTED: u32 = 0x929A9F;
pub(super) const DIVIDER: u32 = 0x292C31;

#[derive(Default)]
pub(super) struct FontPool {
    dpi: Cell<u32>,
    regular: Cell<HFONT>,
    bold: Cell<HFONT>,
    mono: Cell<HFONT>,
    tooltip: Cell<HWND>,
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
        self.mono.set(make_font(dpi, 12, 600, "Consolas"));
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
                SendMessageW(tip, TTM_SETTIPBKCOLOR, Some(WPARAM(0x110C09)), None);
                SendMessageW(tip, TTM_SETTIPTEXTCOLOR, Some(WPARAM(0xEFF8F7)), None);
                SendMessageW(tip, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(360)));
                self.tooltip.set(tip);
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

    unsafe fn clear_fonts(&self) {
        self.dpi.set(0);
        for cell in [&self.regular, &self.bold, &self.mono] {
            let hf = cell.replace(HFONT::default());
            if !hf.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hf.0));
            }
        }
    }

    pub(super) unsafe fn clear(&self) {
        self.clear_fonts();
        let tip = self.tooltip.replace(HWND::default());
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

pub(super) unsafe fn apply_strip_region(hwnd: HWND, w: i32, h: i32) {
    let _ = (w, h);
    modal_shell::apply_dark_frame(hwnd);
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
    for (i, thresh) in thresholds.into_iter().enumerate() {
        let full_h = max_h * (i as i32 + 2) / 4;
        let lit = active && !muted && vu >= thresh;
        let h_px = if lit { full_h } else { (full_h / 3).max(2) };
        let color = if !active || muted {
            0x4A5158
        } else if lit {
            VU_GREEN
        } else {
            0x2E343C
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
