//! Mouse-passthrough desktop outward-expansion ghost popup (`WS_EX_LAYERED | WS_EX_TRANSPARENT`).
//! Manages popup HWND lifetime, screen-space union bounds, and `UpdateLayeredWindow` presentation.
use super::super::{State, Window};
use super::ghost_raster::paint_ghost;
use super::preview_surface::MAX_PREVIEW_BYTES;
use super::region_box::visible_rect;
use crate::win_prelude::foundation::*;
use crate::{
    raster_reframe::{EdgeColors, IntRect},
    viewport::checked_image_bytes,
};
use std::{cell::Cell, rc::Rc};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowRect, IsWindowVisible, SetPropW,
    SetWindowDisplayAffinity, ShowWindow, UpdateLayeredWindow, HTTRANSPARENT, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WM_ERASEBKGND, WM_NCDESTROY,
    WM_NCHITTEST, WS_DISABLED, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const SUBCLASS_ID: usize = 0x4352_4748;
const MAX_GHOST_BYTES: usize = MAX_PREVIEW_BYTES * 16;
type GhostKey = ([i32; 4], [i32; 4], [i32; 4], EdgeColors);

struct Frame {
    hwnd: Cell<HWND>,
    last_key: Cell<Option<GhostKey>>,
}

pub(in crate::desktop) struct Ghost {
    frame: Rc<Frame>,
}

impl Ghost {
    unsafe fn create(owner: HWND) -> Result<Self> {
        let ex =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let window = Window(CreateWindowExW(
            ex,
            w!("STATIC"),
            w!(""),
            WS_POPUP | WS_DISABLED,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            None,
            None,
        )?);
        SetPropW(window.0, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
        SetWindowDisplayAffinity(window.0, WDA_EXCLUDEFROMCAPTURE)?;
        let frame = Rc::new(Frame {
            hwnd: Cell::new(window.0),
            last_key: Cell::new(None),
        });
        let raw = Rc::into_raw(frame.clone());
        if !SetWindowSubclass(window.0, Some(subclass_proc), SUBCLASS_ID, raw as usize).as_bool() {
            drop(Rc::from_raw(raw));
            return Err(Error::from_win32());
        }
        std::mem::forget(window);
        Ok(Self { frame })
    }

    #[cfg(test)]
    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.frame.hwnd.get()
    }
}

impl Drop for Ghost {
    fn drop(&mut self) {
        let hwnd = self.frame.hwnd.get();
        if !hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

pub(in crate::desktop) unsafe fn hide(state: &State) {
    drop(state.crop_ghost.borrow_mut().take());
    if state.crop_dibs.borrow().1.allocated_bytes() > MAX_PREVIEW_BYTES * 2 {
        state.crop_dibs.borrow_mut().1 = Default::default();
    }
}

unsafe fn suspend(state: &State) {
    if let Some(ghost) = state.crop_ghost.borrow().as_ref() {
        let hwnd = ghost.frame.hwnd.get();
        if !hwnd.is_invalid() && IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
            ghost.frame.last_key.set(None);
        }
    }
}

/// Compute screen-space `target_rect` for an active outward-expanding Region drag (`None` if purely inward).
pub(in crate::desktop) unsafe fn target_screen_rect(
    owner: HWND,
    canvas: &super::super::canvas::Canvas,
    pin_rc: RECT,
) -> Option<(RECT, RECT, IntRect, EdgeColors)> {
    let (rect, colors) = super::expand_paint::active_reframe(canvas)?;
    let vis = visible_rect(canvas)?;
    let vis_size = (vis.width.ceil() as u32, vis.height.ceil() as u32);
    if !rect.has_outward_expansion(vis_size) {
        return None;
    }
    let dpi_scale = f64::from(GetDpiForWindow(owner).max(96)) / 96.0;
    let vp = canvas.viewport;
    let map_x = |vx: f64| -> i32 {
        pin_rc.left
            + ((f64::from(vp.origin.x) + (vis.x + vx) * f64::from(vp.scale)) * dpi_scale).round()
                as i32
    };
    let map_y = |vy: f64| -> i32 {
        pin_rc.top
            + ((f64::from(vp.origin.y) + (vis.y + vy) * f64::from(vp.scale)) * dpi_scale).round()
                as i32
    };
    let vis_rc = RECT {
        left: map_x(0.0),
        top: map_y(0.0),
        right: map_x(vis.width),
        bottom: map_y(vis.height),
    };
    let target_rc = RECT {
        left: map_x(f64::from(rect.left)),
        top: map_y(f64::from(rect.top)),
        right: map_x(f64::from(rect.right)),
        bottom: map_y(f64::from(rect.bottom)),
    };
    (target_rc.right > target_rc.left && target_rc.bottom > target_rc.top)
        .then_some((vis_rc, target_rc, rect, colors))
}

pub(in crate::desktop) unsafe fn sync(owner: HWND, state: &State) {
    let mut pin_rc = RECT::default();
    if GetWindowRect(owner, &mut pin_rc).is_err() {
        hide(state);
        return;
    }
    let snap = {
        let canvas = state.canvas.borrow();
        target_screen_rect(owner, &canvas, pin_rc)
    };
    let Some((vis_rc, target_rc, _, colors)) = snap else {
        suspend(state);
        return;
    };
    let pad = 6i32;
    let union_rc = RECT {
        left: target_rc.left.saturating_sub(pad),
        top: target_rc.top.saturating_sub(pad),
        right: target_rc.right.saturating_add(pad),
        bottom: target_rc.bottom.saturating_add(pad),
    };
    let (gw, gh) = (
        (union_rc.right - union_rc.left).max(1) as u32,
        (union_rc.bottom - union_rc.top).max(1) as u32,
    );
    if checked_image_bytes(gw, gh).is_none_or(|b| b > MAX_GHOST_BYTES) {
        hide(state);
        return;
    }
    let arr = |r: RECT| [r.left, r.top, r.right, r.bottom];
    let key: GhostKey = (arr(union_rc), arr(vis_rc), arr(target_rc), colors);
    let outcome = {
        let mut slot = state.crop_ghost.borrow_mut();
        if slot
            .as_ref()
            .is_none_or(|g| g.frame.hwnd.get().is_invalid())
        {
            *slot = Ghost::create(owner).ok();
        }
        let Some(ghost) = slot.as_ref() else { return };
        let hwnd = ghost.frame.hwnd.get();
        if ghost.frame.last_key.get() == Some(key) && IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let mut dibs = state.crop_dibs.borrow_mut();
        let dc = dibs.1.paint_custom((gw, gh), MAX_GHOST_BYTES, |b, s| {
            paint_ghost(b, s, (gw, gh), union_rc, vis_rc, target_rc, colors);
        });
        dc.map(|dc| (hwnd, dc))
    };
    let Some((hwnd, dc)) = outcome else {
        hide(state);
        return;
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let pos = POINT {
        x: union_rc.left,
        y: union_rc.top,
    };
    let sz = SIZE {
        cx: gw as i32,
        cy: gh as i32,
    };
    if UpdateLayeredWindow(
        hwnd,
        None,
        Some(&pos),
        Some(&sz),
        Some(dc),
        Some(&POINT::default()),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    )
    .is_err()
    {
        hide(state);
        return;
    }
    if !IsWindowVisible(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    if let Some(ghost) = state.crop_ghost.borrow().as_ref() {
        ghost.frame.last_key.set(Some(key));
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
            Rc::from_raw(data as *const Frame).hwnd.set(HWND::default());
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}
