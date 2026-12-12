//! A protected, non-activating sibling of the dialog, never a document or
//! canvas. Only this HWND owns the temporary full-size comparison raster.
use super::*;
use crate::desktop::pin_print_raster::render_page_to_dc;
use otter_core::print_page_plan::Rect;
use std::{cell::Cell, rc::Rc};
use windows::{
    core::w,
    Win32::{
        Graphics::Gdi::*,
        UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

struct Route {
    hwnd: Cell<Option<HWND>>,
    image: Image,
    failed: Cell<bool>,
}

pub(super) struct Overlay {
    route: Rc<Route>,
    owner: HWND,
    placed: Option<RECT>,
}

pub(super) unsafe fn protected(hwnd: HWND) -> bool {
    let mut affinity = 0;
    GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok() && affinity == WDA_EXCLUDEFROMCAPTURE.0
}

impl Overlay {
    pub(super) unsafe fn new(owner: HWND, dialog: HWND, image: Image) -> Result<Self> {
        let window = crate::desktop::Window(CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            None,
            None,
        )?);
        let route = Rc::new(Route {
            hwnd: Cell::new(Some(window.0)),
            image,
            failed: Cell::new(false),
        });
        // The subclass owns one reference through WM_NCDESTROY, including
        // when USER32 closes the popup because its owner went away first.
        let ptr = Rc::into_raw(route.clone());
        if !SetWindowSubclass(window.0, Some(procedure), 1, ptr as usize).as_bool() {
            drop(Rc::from_raw(ptr));
            return Err(E_FAIL.into());
        }
        std::mem::forget(window);
        let mut overlay = Self {
            route,
            owner,
            placed: None,
        };
        let rect = overlay.bounds()?;
        leave_room(dialog, rect);
        overlay.present(dialog, true)?;
        Ok(overlay)
    }

    unsafe fn bounds(&self) -> Result<RECT> {
        let mut area = RECT::default();
        let mut origin = POINT::default();
        GetClientRect(self.owner, &mut area)?;
        if !ClientToScreen(self.owner, &mut origin).as_bool() || area.right <= 0 || area.bottom <= 0
        {
            return Err(E_FAIL.into());
        }
        let im = &self.route.image;
        let [w, h] = paint::fit(
            [im.width, im.height],
            [area.right as u32, area.bottom as u32],
        );
        let left = origin.x + (area.right - w as i32) / 2;
        let top = origin.y + (area.bottom - h as i32) / 2;
        Ok(RECT {
            left,
            top,
            right: left + w as i32,
            bottom: top + h as i32,
        })
    }

    pub(super) unsafe fn present(&mut self, dialog: HWND, visible: bool) -> Result<()> {
        let h = self.hwnd().ok_or_else(|| Error::from(E_FAIL))?;
        if !visible {
            if self.placed.is_some() {
                SetWindowPos(
                    h,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE
                        | SWP_NOZORDER
                        | SWP_NOOWNERZORDER
                        | SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_HIDEWINDOW,
                )?;
                if IsWindowVisible(h).as_bool() {
                    return Err(Error::new(E_FAIL, "AI comparison hide failed"));
                }
                self.placed = None;
            }
            return Ok(());
        }
        // A hidden popup may have lost its DWM redirection surface. Bind
        // capture exclusion again *before* each return to the visible state.
        if self.placed.is_none() {
            SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
        }
        if !protected(h) || self.route.failed.get() {
            return Err(Error::new(E_FAIL, "AI comparison surface unavailable"));
        }
        let r = self.bounds()?;
        if self.placed != Some(r) {
            SetWindowPos(
                h,
                Some(dialog),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )?;
            let _ = InvalidateRect(Some(h), None, false);
            let _ = UpdateWindow(h);
            if self.route.failed.get() || !IsWindowVisible(h).as_bool() || !protected(h) {
                return Err(Error::new(E_FAIL, "AI comparison display failed"));
            }
            self.placed = Some(r);
        }
        Ok(())
    }

    pub(super) fn hwnd(&self) -> Option<HWND> {
        self.route.hwnd.get()
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if let Some(h) = self.hwnd() {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = DestroyWindow(h);
            }
        }
    }
}

// Keep the comparison unobstructed when a side of the pin has enough room.
// Otherwise the user can still move the dialog by its title.
unsafe fn leave_room(dialog: HWND, pin: RECT) {
    let mut rect = RECT::default();
    let mut work = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetWindowRect(dialog, &mut rect).is_err()
        || !IntersectRect(&mut RECT::default(), &rect, &pin).as_bool()
        || !GetMonitorInfoW(
            MonitorFromWindow(dialog, MONITOR_DEFAULTTONEAREST),
            &mut work,
        )
        .as_bool()
    {
        return;
    }
    let area = work.rcWork;
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    for (x, y) in [
        (pin.right + 8, rect.top),
        (pin.left - w - 8, rect.top),
        (rect.left, pin.bottom + 8),
        (rect.left, pin.top - h - 8),
    ] {
        if x >= area.left && x + w <= area.right && y >= area.top && y + h <= area.bottom {
            let _ = SetWindowPos(
                dialog,
                None,
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            );
            return;
        }
    }
}

unsafe extern "system" fn procedure(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let ptr = data as *const Route;
    let route = &*ptr;
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(procedure), id);
            route.hwnd.set(None);
            drop(Rc::from_raw(ptr));
        }
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PRINT | WM_PRINTCLIENT => return LRESULT(0),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            // USER32 can deliver an internal paint with no exposed pixels
            // during a visibility transition. StretchDIBits returns zero for
            // an empty clip; this is not a failed draw of a visible candidate.
            if dc.is_invalid() {
                route.failed.set(true);
                return LRESULT(0);
            }
            if ps.rcPaint.right <= ps.rcPaint.left
                || ps.rcPaint.bottom <= ps.rcPaint.top
                || !IsWindowVisible(h).as_bool()
                || GetClipBox(dc, &mut RECT::default()) == NULLREGION
            {
                let _ = EndPaint(h, &ps);
                return LRESULT(0);
            }
            let mut r = RECT::default();
            if GetClientRect(h, &mut r).is_err()
                || render_page_to_dc(
                    dc,
                    &route.image,
                    Rect {
                        x: 0,
                        y: 0,
                        w: r.right as u32,
                        h: r.bottom as u32,
                    },
                    None,
                    [0; 2],
                    96,
                )
                .is_err()
            {
                route.failed.set(true);
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, w, l)
}
