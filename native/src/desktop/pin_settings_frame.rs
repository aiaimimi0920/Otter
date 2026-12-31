//! A tab change owns one redraw transaction across both mini-ui containers and delegates button owner-draw to Scheme B.
use super::{Field, Kind, PropertyPanel, Rc, State, Tab, TAB_LAYERS, TAB_NODE, TAB_SETTINGS};
use crate::desktop::button_visual_scheme::selection;
use crate::win_prelude::foundation::*;
use std::cell::RefCell;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, HDC, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetDlgItem, GetParent, GetPropW, GetWindow, GetWindowLongW, GetWindowRect,
    IsWindowVisible, RemovePropW, SendMessageW, SetPropW, SetWindowLongW, ShowWindow, GWL_STYLE,
    GW_CHILD, PRF_CLIENT, SW_HIDE, WM_DRAWITEM, WM_NCDESTROY, WM_PAINT, WM_PRINTCLIENT,
    WM_SETREDRAW, WS_CLIPCHILDREN, WS_VISIBLE,
};

const CHROME: usize = 0x4f54_5442;
const STATUS_MASK: PCWSTR = w!("Otter.PinSettings.StatusMask");
pub(in crate::desktop) const LOOM_STATE_MASK: usize = 0b11;
pub(in crate::desktop) const LOOM_CONNECTING: usize = 1;
pub(in crate::desktop) const LOOM_CONNECTED: usize = 2;
pub(in crate::desktop) const RECEIPT_PENDING: usize = 1 << 2;
pub(in crate::desktop) const RECEIVE_MODE: usize = 1 << 3;
pub(in crate::desktop) const HAS_RECEIVE_SOURCE: usize = 1 << 4;

thread_local! {
    static WELL_TEXT: RefCell<Vec<(isize, [String; 2])>> = const { RefCell::new(Vec::new()) };
}

fn well_slot(field_id: u16) -> Option<usize> {
    match field_id {
        217 => Some(0),
        219 => Some(1),
        _ => None,
    }
}

pub(in crate::desktop) fn status_well_value(viewport: HWND, field_id: u16) -> Option<String> {
    let slot = well_slot(field_id)?;
    WELL_TEXT.with(|map| {
        map.borrow()
            .iter()
            .find(|(h, _)| *h == viewport.0 as isize)
            .map(|(_, vals)| vals[slot].clone())
    })
}

// Scalar bits only, not a pointer. An absent property is the idle sender (0).
pub(in crate::desktop) unsafe fn status_mask(viewport: HWND) -> usize {
    GetPropW(viewport, STATUS_MASK).0 as usize
}

// Publish before update_sections: owner-draw can reenter during control updates.
// Repaint a changed lamp or display value even when the accessibility label stays identical.
pub(super) unsafe fn sync_status(
    panel: &PropertyPanel,
    tab: Tab,
    mask: usize,
    sections: &[Vec<(Field, bool)>],
) -> Result<()> {
    let root = panel
        .window()
        .ok_or_else(|| Error::new(E_HANDLE, "Missing settings panel"))?;
    let viewport = if panel.is_open() {
        GetWindow(root, GW_CHILD)?
    } else {
        bind(root, tab)?
    };
    selection::publish(
        viewport,
        sections.iter().flatten().filter_map(|(f, enabled)| {
            (*enabled && matches!(f.kind, Kind::Action { active: true, .. })).then_some(f.id)
        }),
    )?;
    let mut next_vals: [String; 2] = Default::default();
    for (f, _) in sections.iter().flatten() {
        if let (Some(slot), Kind::Label { value, .. }) = (well_slot(f.id), &f.kind) {
            next_vals[slot].clone_from(value);
        }
    }
    let val_changed = WELL_TEXT.with(|map| {
        let mut map = map.borrow_mut();
        if let Some((_, cur)) = map.iter_mut().find(|(h, _)| *h == viewport.0 as isize) {
            let diff = [0, 1].map(|i| cur[i] != next_vals[i]);
            *cur = next_vals;
            diff
        } else {
            map.push((viewport.0 as isize, next_vals));
            [true; 2]
        }
    });
    let changed = status_mask(viewport) ^ mask;
    if changed != 0 {
        SetPropW(viewport, STATUS_MASK, Some(HANDLE(mask as *mut _)))?;
    }
    for (idx, field, bits) in [
        (0, 217, LOOM_STATE_MASK | RECEIPT_PENDING),
        (1, 219, RECEIVE_MODE | HAS_RECEIVE_SOURCE),
    ] {
        if (changed & bits != 0) || val_changed[idx] {
            if let Ok(child) = GetDlgItem(Some(viewport), field * 4) {
                let _ = InvalidateRect(Some(child), None, false);
            }
        }
    }
    Ok(())
}

pub(super) unsafe fn bind(root: HWND, tab: Tab) -> Result<HWND> {
    let viewport = GetWindow(root, GW_CHILD)?;
    super::opacity_lock::bind(viewport)?;
    let active = match tab {
        Tab::Settings => TAB_SETTINGS,
        Tab::Layers => TAB_LAYERS,
        Tab::Node => TAB_NODE,
    };
    for (hwnd, selected) in [(root, 0), (viewport, usize::from(active))] {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        if style as u32 & WS_CLIPCHILDREN.0 == 0 {
            SetWindowLongW(hwnd, GWL_STYLE, style | WS_CLIPCHILDREN.0 as i32);
        }
        let mut old = 0;
        if !GetWindowSubclass(hwnd, Some(chrome), CHROME, Some(&mut old)).as_bool()
            || old != selected
        {
            SetWindowSubclass(hwnd, Some(chrome), CHROME, selected).ok()?;
        }
    }
    Ok(viewport)
}

// Resolve the two rows from their real child rectangles, including DPI rounding and scroll.
// The outer 2 DIP extend into the padding, so paint the same frame on both clipped layers.
unsafe fn projection_frame(hwnd: HWND, active: usize, dc: HDC) {
    use crate::desktop::modal_shell::aa;
    let viewport = if active == 0 {
        let Ok(viewport) = GetWindow(hwnd, GW_CHILD) else {
            return;
        };
        viewport
    } else if active == usize::from(TAB_SETTINGS) {
        hwnd
    } else {
        return;
    };
    let receive = status_mask(viewport) & RECEIVE_MODE != 0;
    let bounds = |id: i32| {
        let h = GetDlgItem(Some(viewport), id * 4).ok()?;
        if GetWindowLongW(h, GWL_STYLE) as u32 & WS_VISIBLE.0 == 0 {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some(r)
    };
    let (Some(first), Some(last), Some(link)) = (
        bounds(if receive { 205 } else { 212 }),
        bounds(if receive { 211 } else { 218 }),
        bounds(223),
    ) else {
        return;
    };
    let mut origin = POINT::default();
    if !ClientToScreen(hwnd, &mut origin).as_bool() {
        return;
    }
    let pad = crate::desktop::modal_shell::px(hwnd, 2);
    let r = RECT {
        left: first.left - origin.x - pad,
        top: first.top - origin.y - pad,
        right: link.right - origin.x + pad,
        bottom: last.bottom - origin.y + pad,
    };
    let (body, edge) = match crate::desktop::strip_theme::current() {
        neuro_mini_ui::theme::Graphite::Dark => (0x171b21, 0x2d333d),
        neuro_mini_ui::theme::Graphite::Light => (0xf5f7f8, 0xdce1e4),
    };
    aa::rounded(dc, r, pad * 3, body, edge);
}

unsafe extern "system" fn chrome(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    active: usize,
) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            if active != 0 {
                selection::clear(hwnd);
                let _ = RemovePropW(hwnd, STATUS_MASK);
                WELL_TEXT.with(|map| map.borrow_mut().retain(|(h, _)| *h != hwnd.0 as isize));
            }
            let _ = RemoveWindowSubclass(hwnd, Some(chrome), id);
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            projection_frame(hwnd, active, HDC(wp.0 as *mut _));
            return result;
        }
        WM_PAINT => {
            let mut bounds = RECT::default();
            if GetClientRect(hwnd, &mut bounds).is_ok() {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if !dc.is_invalid() && ps.rcPaint.right > ps.rcPaint.left {
                    let print = |out: HDC| {
                        DefSubclassProc(
                            hwnd,
                            WM_PRINTCLIENT,
                            WPARAM(out.0 as usize),
                            LPARAM(PRF_CLIENT as isize),
                        );
                        projection_frame(hwnd, active, out);
                        Ok(())
                    };
                    if neuro_mini_ui::paint_batch::control(dc, bounds, print).is_err() {
                        let _ = print(dc);
                    }
                }
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
        }
        WM_DRAWITEM if active != 0 && lp.0 != 0 => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            if crate::desktop::button_visual_scheme::paint_property_item(hwnd, item, active as u16)
            {
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) struct Frame<'a> {
    state: &'a State,
    panel: Rc<PropertyPanel>,
    root: HWND,
    viewport: HWND,
}

impl<'a> Frame<'a> {
    pub(super) unsafe fn begin(
        state: &'a State,
        panel: Rc<PropertyPanel>,
        tab: Tab,
    ) -> Result<Self> {
        let root = panel
            .window()
            .ok_or_else(|| Error::new(E_HANDLE, "Missing settings panel"))?;
        let viewport = GetWindow(root, GW_CHILD)?;
        if !IsWindowVisible(viewport).as_bool() {
            return Err(Error::new(E_HANDLE, "Settings viewport is hidden"));
        }
        state.pin_settings.borrow_mut().switching = true;
        let frame = Self {
            state,
            panel,
            root,
            viewport,
        };
        SendMessageW(root, WM_SETREDRAW, Some(WPARAM(0)), None);
        if frame.alive() {
            SendMessageW(viewport, WM_SETREDRAW, Some(WPARAM(0)), None);
            bind(root, tab)?;
        }
        Ok(frame)
    }
    unsafe fn alive(&self) -> bool {
        self.panel.window() == Some(self.root) && GetParent(self.viewport).ok() == Some(self.root)
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        unsafe {
            if self.alive() {
                SendMessageW(self.viewport, WM_SETREDRAW, Some(WPARAM(1)), None);
            }
            if self.panel.window() == Some(self.root) {
                SendMessageW(self.root, WM_SETREDRAW, Some(WPARAM(1)), None);
                if self.panel.window() == Some(self.root) {
                    if self.panel.is_open() {
                        if let Err(e) = neuro_mini_ui::paint_batch::present(self.root) {
                            eprintln!("native-pin-settings-present: {e}");
                        }
                    } else {
                        let _ = ShowWindow(self.root, SW_HIDE);
                    }
                }
            }
            self.state.pin_settings.borrow_mut().switching = false;
        }
    }
}
