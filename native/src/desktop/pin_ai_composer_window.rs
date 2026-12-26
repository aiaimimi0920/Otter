//! Top-level 100% solid opaque AI dialog composer capsule (`WS_POPUP`), exploding from top-left
//! `(0, 0)` at the circular `✦` orb's coordinates, hosting `@rXXXX` dual-index reference chips,
//! `+` spatial picker menu, exclusive `预设流程` menu, and conditional `2..=6` layer stepper.
#[path = "pin_ai_composer_layout.rs"]
pub(in crate::desktop) mod layout;
#[path = "pin_ai_composer_proc.rs"]
mod proc;

use super::target::{dip_px, sync_popup_z_above_owner, topmost_ex_style};
use crate::{
    ai_flow_contract::PresetFlow, desktop::pin_layer_tree_paint::gdi_rgb, ui_text::text as tr,
};
use layout::{compute_composer_layout, ComposerHit};
use proc::{composer_proc, edit_subclass_proc};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::OnceLock,
};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::EM_SETCUEBANNER, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::SetFocus,
            Shell::SetWindowSubclass, WindowsAndMessaging::*,
        },
    },
};

pub(super) const BG_SOLID: u32 = 0x181e29;
pub(super) const BORDER_FOCUS: u32 = 0x9ec628;
pub(super) const TEXT_FG: u32 = 0xeef4fc;

pub(in crate::desktop) const ACT_PICK_PIN: usize = 1;
pub(in crate::desktop) const ACT_PICK_LAYER: usize = 2;
pub(in crate::desktop) const ACT_PICK_FILE: usize = 3;
pub(in crate::desktop) const ACT_PRESET_NONE: usize = 10;
pub(in crate::desktop) const ACT_PRESET_SPLIT: usize = 11;
pub(in crate::desktop) const ACT_PRESET_FILL: usize = 12;
pub(in crate::desktop) const ACT_PRESET_EXTRACT: usize = 13;
pub(in crate::desktop) const ACT_PRESET_MASK: usize = 14;
pub(in crate::desktop) const ACT_LAYER_MINUS: usize = 20;
pub(in crate::desktop) const ACT_LAYER_PLUS: usize = 21;
pub(in crate::desktop) const ACT_REMOVE_REF_BASE: usize = 100;

pub(super) struct ComposerRoute {
    pub hwnd: Cell<HWND>,
    pub edit: Cell<HWND>,
    pub owner: Cell<HWND>,
    pub origin: Cell<POINT>,
    pub bg_brush: HBRUSH,
    pub font: Cell<HFONT>,
    pub mono_font: Cell<HFONT>,
    pub hover: Cell<Option<ComposerHit>>,
    pub hover_chip: Cell<Option<usize>>,
    pub has_text: Cell<bool>,
    pub mask_hint: Cell<bool>,
    pub mask_hint_drawn: Cell<bool>,
    pub in_menu: Cell<bool>,
    pub preset: Cell<PresetFlow>,
    pub ref_labels: RefCell<Vec<(String, String)>>,
}

pub(in crate::desktop) struct ComposerPopup {
    route: Rc<ComposerRoute>,
}

impl ComposerPopup {
    pub(super) fn set_mask_hint(&self, needed: bool) {
        self.route.mask_hint.set(needed);
        self.route.mask_hint_drawn.set(false);
    }
    pub(in crate::desktop) fn mask_hint_drawn(&self) -> bool {
        self.route.mask_hint_drawn.get()
    }
    pub(in crate::desktop) unsafe fn new(owner: HWND) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Otter.Native.SpatialAiComposer");
        static CLASS: OnceLock<std::result::Result<(), windows::core::HRESULT>> = OnceLock::new();
        CLASS
            .get_or_init(|| {
                let wc = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(composer_proc),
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

        let bg_brush = CreateSolidBrush(gdi_rgb(BG_SOLID));
        let route = Rc::new(ComposerRoute {
            hwnd: Cell::new(HWND::default()),
            edit: Cell::new(HWND::default()),
            owner: Cell::new(owner),
            origin: Cell::new(POINT::default()),
            bg_brush,
            font: Cell::new(HFONT::default()),
            mono_font: Cell::new(HFONT::default()),
            hover: Cell::new(None),
            hover_chip: Cell::new(None),
            has_text: Cell::new(false),
            mask_hint: Cell::new(false),
            mask_hint_drawn: Cell::new(false),
            in_menu: Cell::new(false),
            preset: Cell::new(PresetFlow::None),
            ref_labels: RefCell::new(Vec::new()),
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | topmost_ex_style(owner),
            class,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            layout::COMPOSER_W_DIP,
            92,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        route.hwnd.set(hwnd);
        let raw = Rc::into_raw(route.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);

        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            12,
            10,
            280,
            40,
            Some(hwnd),
            None,
            Some(instance),
            None,
        )?;
        route.edit.set(edit);
        let _ = SendMessageW(edit, 0x00c5, Some(WPARAM(4000)), Some(LPARAM(0)));
        let _ = SetWindowSubclass(edit, Some(edit_subclass_proc), 1, hwnd.0 as usize);

        Ok(Self { route })
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.route.hwnd.get()
    }

    pub(in crate::desktop) fn origin(&self) -> POINT {
        self.route.origin.get()
    }

    pub(in crate::desktop) fn is_visible(&self) -> bool {
        let h = self.hwnd();
        !h.is_invalid() && unsafe { IsWindowVisible(h).as_bool() }
    }

    pub(in crate::desktop) fn contains(&self, target: HWND) -> bool {
        !target.is_invalid() && (target == self.hwnd() || target == self.route.edit.get())
    }

    pub(in crate::desktop) unsafe fn read_text(&self) -> String {
        let edit = self.route.edit.get();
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
        self.route.hover.set(None);
        self.route.hover_chip.set(None);
        let h = self.hwnd();
        if !h.is_invalid() && IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }

    pub(in crate::desktop) unsafe fn sync_controls(
        &self,
        owner: HWND,
        preset: PresetFlow,
        ref_labels: Vec<(String, String)>,
        focus_edit: bool,
    ) -> Result<()> {
        self.place_internal(
            owner,
            self.route.origin.get(),
            None,
            preset,
            ref_labels,
            focus_edit,
        )
    }

    pub(in crate::desktop) unsafe fn open_at(
        &self,
        owner: HWND,
        origin: POINT,
        initial_text: &str,
        preset: PresetFlow,
        ref_labels: Vec<(String, String)>,
    ) -> Result<()> {
        self.route.origin.set(origin);
        self.place_internal(owner, origin, Some(initial_text), preset, ref_labels, true)
    }

    unsafe fn place_internal(
        &self,
        owner: HWND,
        origin: POINT,
        initial_text: Option<&str>,
        preset: PresetFlow,
        ref_labels: Vec<(String, String)>,
        focus_edit: bool,
    ) -> Result<()> {
        let h = self.hwnd();
        let edit = self.route.edit.get();
        self.route.owner.set(owner);
        self.route.preset.set(preset);
        *self.route.ref_labels.borrow_mut() = ref_labels;
        let dpi = GetDpiForWindow(owner).max(96);

        let lay = {
            let refs = self.route.ref_labels.borrow();
            compute_composer_layout(&refs, preset, dpi)
        };
        let w = lay.width;
        let h_px = lay.height;

        let anchor = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + 1,
            bottom: origin.y + 1,
        };
        let work = crate::desktop::tool_panel::position::work_area(&anchor)?;
        let x = origin.x.clamp(work.left, (work.right - w).max(work.left));
        let y = origin.y.clamp(work.top, (work.bottom - h_px).max(work.top));

        let old_font = self.route.font.get();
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
        self.route.font.set(new_font);
        let old_mono = self.route.mono_font.get();
        let new_mono = CreateFontW(
            -dip_px(11, dpi),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Consolas"),
        );
        self.route.mono_font.set(new_mono);
        let _ = SendMessageW(
            edit,
            WM_SETFONT,
            Some(WPARAM(new_font.0 as usize)),
            Some(LPARAM(1)),
        );
        if !old_font.is_invalid() {
            let _ = DeleteObject(old_font.into());
        }
        if !old_mono.is_invalid() {
            let _ = DeleteObject(old_mono.into());
        }

        let cue = HSTRING::from(tr("pin-ai-composer-placeholder"));
        let _ = SendMessageW(
            edit,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(cue.as_ptr() as isize)),
        );
        if let Some(seed) = initial_text {
            let _ = SetWindowTextW(edit, &HSTRING::from(seed));
            self.route.has_text.set(!seed.trim().is_empty());
        } else {
            self.route.has_text.set(GetWindowTextLengthW(edit) > 0);
        }

        let er = lay.edit_rect;
        let _ = SetWindowPos(
            edit,
            None,
            er.left,
            er.top,
            (er.right - er.left).max(40),
            (er.bottom - er.top).max(20),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );

        let r = dip_px(14, dpi);
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h_px + 1, r * 2, r * 2);
        let _ = SetWindowRgn(h, Some(rgn), false);
        let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
        let z = sync_popup_z_above_owner(h, owner);
        let _ = SetWindowPos(
            h,
            Some(z),
            x,
            y,
            w,
            h_px,
            SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
        );
        let _ = InvalidateRect(Some(h), None, false);
        if focus_edit {
            let _ = SetFocus(Some(edit));
            let text_len = GetWindowTextLengthW(edit) as usize;
            let _ = SendMessageW(
                edit,
                0x00b1,
                Some(WPARAM(text_len)),
                Some(LPARAM(text_len as isize)),
            );
        }
        Ok(())
    }
}

impl Drop for ComposerPopup {
    fn drop(&mut self) {
        let h = self.route.hwnd.replace(HWND::default());
        if !h.is_invalid() {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
        for f in [self.route.font.get(), self.route.mono_font.get()] {
            if !f.is_invalid() {
                unsafe {
                    let _ = DeleteObject(f.into());
                }
            }
        }
        if !self.route.bg_brush.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.route.bg_brush.into());
            }
        }
    }
}
