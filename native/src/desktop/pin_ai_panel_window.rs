//! Owned Win32 `WS_POPUP` lifecycle, geometry placement, Win32 hover tooltip (`TOOLTIPS_CLASSW`),
//! and inline `EDIT` synchronization for the Alt+E Bottom-Attached AI Panel.
#[path = "pin_ai_panel_proc.rs"]
mod proc;

use super::{
    panel_layout::{compute_layout, compute_panel_size, place_below_pin, primary_slot, HitPart},
    target::{dip_px, sync_popup_z_above_owner, topmost_ex_style},
};
use crate::{
    desktop::{pin_layer_tree_paint::gdi_rgb, State},
    ui_text::text as tr,
};
use proc::{inline_edit_proc, panel_proc};
use std::{cell::Cell, rc::Rc, sync::OnceLock};
use windows::{
    core::{w, Error, Result, HSTRING, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{
                EM_SETCUEBANNER, TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ACTIVATE, TTM_ADDTOOLW,
                TTM_SETMAXTIPWIDTH, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::SetFocus,
            Shell::SetWindowSubclass,
            WindowsAndMessaging::*,
        },
    },
};

const EDIT_BG: u32 = 0x181e29;

pub(super) struct PanelRoute {
    pub hwnd: Cell<HWND>,
    pub owner: Cell<HWND>,
    pub inline_edit: Cell<HWND>,
    pub tooltip: Cell<HWND>,
    pub edit_brush: HBRUSH,
    pub edit_font: Cell<HFONT>,
    font_dpi: Cell<u32>,
    region_key: Cell<(i32, i32, u32)>,
    pub hover: Cell<Option<HitPart>>,
    pub pressed: Cell<Option<HitPart>>,
    pub editing_has_text: Cell<bool>,
    pub mask_hint_drawn: Cell<bool>,
}

impl PanelRoute {
    pub(super) unsafe fn update_tooltip(&self, text: Option<&str>) {
        let tip = self.tooltip.get();
        let hwnd = self.hwnd.get();
        if tip.is_invalid() || hwnd.is_invalid() {
            return;
        }
        let mut wide: Vec<u16> = text
            .unwrap_or("")
            .encode_utf16()
            .chain(core::iter::once(0))
            .collect();
        let mut info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd,
            uId: 1,
            lpszText: PWSTR(wide.as_mut_ptr()),
            ..Default::default()
        };
        let _ = SendMessageW(
            tip,
            TTM_UPDATETIPTEXTW,
            Some(WPARAM(0)),
            Some(LPARAM(&mut info as *mut _ as isize)),
        );
        let _ = SendMessageW(
            tip,
            TTM_ACTIVATE,
            Some(WPARAM(usize::from(text.is_some()))),
            Some(LPARAM(0)),
        );
    }
}

pub(in crate::desktop) struct BottomAiPanel {
    route: Rc<PanelRoute>,
}

impl BottomAiPanel {
    pub(super) fn mask_hint_drawn(&self) -> bool {
        self.route.mask_hint_drawn.get()
    }
    pub(in crate::desktop) unsafe fn new(owner: HWND) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Otter.Native.BottomAiPanel");
        static CLASS: OnceLock<std::result::Result<(), windows::core::HRESULT>> = OnceLock::new();
        CLASS
            .get_or_init(|| {
                let wc = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(panel_proc),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    ..Default::default()
                };
                if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    Err(Error::from_win32().code())
                } else {
                    Ok(())
                }
            })
            .map_err(Error::from)?;

        let edit_brush = CreateSolidBrush(gdi_rgb(EDIT_BG));
        let route = Rc::new(PanelRoute {
            hwnd: Cell::new(HWND::default()),
            owner: Cell::new(owner),
            inline_edit: Cell::new(HWND::default()),
            tooltip: Cell::new(HWND::default()),
            edit_brush,
            edit_font: Cell::new(HFONT::default()),
            font_dpi: Cell::new(0),
            region_key: Cell::default(),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            editing_has_text: Cell::new(false),
            mask_hint_drawn: Cell::new(false),
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | topmost_ex_style(owner),
            class,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        route.hwnd.set(hwnd);
        let raw = Rc::into_raw(route.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);

        if let Ok(tip) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            TOOLTIPS_CLASSW,
            w!(""),
            WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
            0,
            0,
            0,
            0,
            Some(hwnd),
            None,
            Some(instance),
            None,
        ) {
            route.tooltip.set(tip);
            let mut empty = [0u16];
            let mut info = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_SUBCLASS,
                hwnd,
                uId: 1,
                rect: RECT {
                    left: 0,
                    top: 0,
                    right: 4096,
                    bottom: 512,
                },
                lpszText: PWSTR(empty.as_mut_ptr()),
                ..Default::default()
            };
            let _ = SendMessageW(
                tip,
                TTM_ADDTOOLW,
                Some(WPARAM(0)),
                Some(LPARAM(&mut info as *mut _ as isize)),
            );
            let _ = SendMessageW(tip, TTM_SETMAXTIPWIDTH, Some(WPARAM(0)), Some(LPARAM(320)));
        }

        let inline_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            10,
            10,
            Some(hwnd),
            None,
            Some(instance),
            None,
        )?;
        route.inline_edit.set(inline_edit);
        let _ = SendMessageW(inline_edit, 0x00c5, Some(WPARAM(4000)), Some(LPARAM(0)));
        let _ = SetWindowSubclass(inline_edit, Some(inline_edit_proc), 1, hwnd.0 as usize);

        Ok(Self { route })
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.route.hwnd.get()
    }

    pub(in crate::desktop) fn contains(&self, target: HWND) -> bool {
        !target.is_invalid() && (target == self.hwnd() || target == self.route.inline_edit.get())
    }

    pub(in crate::desktop) unsafe fn read_inline_text(&self) -> String {
        let edit = self.route.inline_edit.get();
        if edit.is_invalid() {
            return String::new();
        }
        let len = GetWindowTextLengthW(edit);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(edit, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..copied])
    }

    pub(in crate::desktop) unsafe fn hide(&self) {
        let edit = self.route.inline_edit.get();
        if !edit.is_invalid() {
            let _ = ShowWindow(edit, SW_HIDE);
        }
        let h = self.hwnd();
        if !h.is_invalid() && IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }

    unsafe fn target_rect(owner: HWND, state: &State, dpi: u32) -> Result<RECT> {
        let mut anchor = RECT::default();
        GetWindowRect(owner, &mut anchor)?;
        let work = crate::desktop::tool_panel::position::work_area(&anchor)?;
        let outer = crate::desktop::pin_border_style::outer_rect(owner, state, anchor, dpi);
        let stack = crate::desktop::tool_panel::strip::position::visible_stack(state)?;
        let s = state.pin_ai_spatial.borrow();
        // Only the empty row depends on its slot. Moving an expanded list must not scan tasks.
        let compact_slot = primary_slot(s.batch_mode, s.extra_expand, s.review.is_some(), &[]);
        let size = compute_panel_size(
            outer.right - outer.left,
            work.right - work.left,
            s.tasks.len(),
            compact_slot,
            dpi,
        );
        Ok(place_below_pin(outer, work, size, stack, dpi))
    }

    pub(super) unsafe fn follow_position(&self, owner: HWND, state: &State) -> Result<()> {
        let h = self.hwnd();
        let dpi = GetDpiForWindow(owner).max(96);
        let target = Self::target_rect(owner, state, dpi)?;
        let size = (target.right - target.left, target.bottom - target.top);
        let mut old = RECT::default();
        if IsWindowVisible(h).as_bool()
            && self.route.region_key.get() == (size.0, size.1, dpi)
            && GetWindowRect(h, &mut old).is_ok()
            && (old.right - old.left, old.bottom - old.top) == size
        {
            if old != target {
                SetWindowPos(
                    h,
                    None,
                    target.left,
                    target.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
            }
            return Ok(());
        }
        self.sync_and_place(owner, state, false, None)
    }

    pub(in crate::desktop) unsafe fn sync_and_place(
        &self,
        owner: HWND,
        state: &State,
        focus_inline: bool,
        inline_seed: Option<&str>,
    ) -> Result<()> {
        let h = self.hwnd();
        self.route.owner.set(owner);
        let dpi = GetDpiForWindow(owner).max(96);
        let target_rc = Self::target_rect(owner, state, dpi)?;
        let w = target_rc.right - target_rc.left;
        let h_px = target_rc.bottom - target_rc.top;
        let (editing_id, layout) = {
            let s = state.pin_ai_spatial.borrow();
            let slot = primary_slot(s.batch_mode, s.extra_expand, s.review.is_some(), &s.tasks);
            let layout = compute_layout(
                w,
                &s.tasks,
                s.editing_task_id,
                s.extra_expand,
                s.review.is_some(),
                slot,
                s.scroll_index,
                dpi,
            );
            (s.editing_task_id, layout)
        };
        debug_assert_eq!((layout.width, layout.height), (w, h_px));
        if self.route.region_key.get() != (w, h_px, dpi) {
            let r = dip_px(9, dpi);
            let rgn = CreateRoundRectRgn(0, 0, w + 1, h_px + 1, r * 2, r * 2);
            if rgn.is_invalid() {
                return Err(Error::from_win32());
            }
            if SetWindowRgn(h, Some(rgn), false) == 0 {
                let error = Error::from_win32();
                // Windows takes ownership only on success.
                let _ = DeleteObject(rgn.into());
                return Err(error);
            }
            self.route.region_key.set((w, h_px, dpi));
        }
        let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);

        let mut old = RECT::default();
        let was_vis = IsWindowVisible(h).as_bool();
        if !was_vis || GetWindowRect(h, &mut old).is_err() || old != target_rc {
            let z = sync_popup_z_above_owner(h, owner);
            SetWindowPos(
                h,
                Some(z),
                target_rc.left,
                target_rc.top,
                w,
                h_px,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )?;
        }

        let edit = self.route.inline_edit.get();
        if let Some(row_rc) =
            editing_id.and_then(|eid| layout.rows.iter().find(|r| r.task_id == eid))
        {
            let old_font = self.route.edit_font.get();
            if old_font.is_invalid() || self.route.font_dpi.get() != dpi {
                let new_font = CreateFontW(
                    -dip_px(12, dpi),
                    0,
                    0,
                    0,
                    FW_NORMAL.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH.0 as u32,
                    w!("Segoe UI"),
                );
                if new_font.is_invalid() {
                    return Err(Error::from_win32());
                }
                self.route.edit_font.set(new_font);
                self.route.font_dpi.set(dpi);
                let _ = SendMessageW(
                    edit,
                    WM_SETFONT,
                    Some(WPARAM(new_font.0 as usize)),
                    Some(LPARAM(1)),
                );
                if !old_font.is_invalid() {
                    let _ = DeleteObject(old_font.into());
                }
            }
            let cue = HSTRING::from(tr("pin-ai-composer-placeholder"));
            let _ = SendMessageW(
                edit,
                EM_SETCUEBANNER,
                Some(WPARAM(1)),
                Some(LPARAM(cue.as_ptr() as isize)),
            );
            if let Some(seed) = inline_seed {
                let _ = SetWindowTextW(edit, &HSTRING::from(seed));
                self.route.editing_has_text.set(!seed.trim().is_empty());
            }
            let p = row_rc.prompt;
            let _ = SetWindowPos(
                edit,
                None,
                p.left,
                p.top + dip_px(1, dpi),
                (p.right - p.left).max(24),
                (p.bottom - p.top).max(16),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            if focus_inline {
                let _ = SetFocus(Some(edit));
                let tl = GetWindowTextLengthW(edit) as usize;
                let _ = SendMessageW(edit, 0x00b1, Some(WPARAM(tl)), Some(LPARAM(tl as isize)));
            }
        } else {
            let _ = ShowWindow(edit, SW_HIDE);
        }

        let _ = InvalidateRect(Some(h), None, false);
        Ok(())
    }

    pub(in crate::desktop) unsafe fn moving_rect(
        &self,
        owner: HWND,
        state: &State,
        proposed: RECT,
        work: RECT,
        ctrl_e_stack: Option<RECT>,
    ) -> Option<(HWND, RECT)> {
        let h = self.hwnd();
        if h.is_invalid() || !IsWindowVisible(h).as_bool() {
            return None;
        }
        let mut cur = RECT::default();
        GetWindowRect(h, &mut cur).ok()?;
        let dpi = GetDpiForWindow(owner).max(96);
        let outer = crate::desktop::pin_border_style::outer_rect(owner, state, proposed, dpi);
        let size = (cur.right - cur.left, cur.bottom - cur.top);
        Some((h, place_below_pin(outer, work, size, ctrl_e_stack, dpi)))
    }
}

impl Drop for BottomAiPanel {
    fn drop(&mut self) {
        let tip = self.route.tooltip.replace(HWND::default());
        if !tip.is_invalid() {
            unsafe {
                let _ = DestroyWindow(tip);
            }
        }
        let h = self.route.hwnd.replace(HWND::default());
        if !h.is_invalid() {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
        let f = self.route.edit_font.get();
        if !f.is_invalid() {
            unsafe {
                let _ = DeleteObject(f.into());
            }
        }
        if !self.route.edit_brush.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.route.edit_brush.into());
            }
        }
    }
}
