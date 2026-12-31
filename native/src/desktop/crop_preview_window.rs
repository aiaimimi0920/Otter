//! Borderless, chrome-free, mouse-transparent live preview popup for Rect / StripCut / StripInsert drags.
//! Uses atomic `UpdateLayeredWindow` (`ULW_ALPHA`) over a reusable DIBSection for zero-tearing presentation.
use super::super::{State, Window};
use super::preview_surface::MAX_PREVIEW_BYTES;
use crate::win_prelude::foundation::*;
use crate::{raster_strip::PreviewOp, viewport::checked_image_bytes};
use std::cell::Cell;
use std::mem::size_of;
use std::rc::Rc;
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetSystemMetrics, GetWindowRect, IsWindowVisible, SetPropW,
    SetWindowDisplayAffinity, ShowWindow, UpdateLayeredWindow, HTTRANSPARENT, SM_CXSCREEN,
    SM_CYSCREEN, SW_SHOWNOACTIVATE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WM_ERASEBKGND, WM_NCDESTROY,
    WM_NCHITTEST, WS_DISABLED, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const SUBCLASS_ID: usize = 0x4352_5056;
type FrameKey = ([i32; 4], (u32, u32), PreviewOp, u64);

struct Frame {
    hwnd: Cell<HWND>,
    last_key: Cell<Option<FrameKey>>,
}

pub(in crate::desktop) struct Preview {
    frame: Rc<Frame>,
}

impl Preview {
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
        // WM_NCDESTROY clears `frame.hwnd`; forget `Window` so Drop only destroys live HWNDs.
        std::mem::forget(window);
        Ok(Self { frame })
    }

    #[cfg(test)]
    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.frame.hwnd.get()
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        let hwnd = self.frame.hwnd.get();
        if !hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

pub(crate) use super::super::crop_window::preview_placement as compute_placement;

pub(in crate::desktop) unsafe fn hide(state: &State) {
    super::ghost::hide(state);
    hide_self(state);
}

unsafe fn hide_self(state: &State) {
    drop(state.crop_preview.borrow_mut().take());
}

pub(in crate::desktop) unsafe fn sync(owner: HWND, state: &State) {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
    let work = if GetMonitorInfoW(mon, &mut info).as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(1),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(1),
        }
    };
    sync_in_work_rect(owner, state, work);
}

pub(in crate::desktop) unsafe fn sync_in_work_rect(owner: HWND, state: &State, work_rect: RECT) {
    let snap = {
        let canvas = state.canvas.borrow();
        let rev = canvas.editor.revision();
        super::preview_spec(&canvas).and_then(|(vis, op, res_sz)| {
            let mut pin_rect = RECT::default();
            GetWindowRect(owner, &mut pin_rect).ok()?;
            if let Some((_, target_rc, _, _)) =
                super::ghost::target_screen_rect(owner, &canvas, pin_rect)
            {
                pin_rect.left = pin_rect.left.min(target_rc.left);
                pin_rect.top = pin_rect.top.min(target_rc.top);
                pin_rect.right = pin_rect.right.max(target_rc.right);
                pin_rect.bottom = pin_rect.bottom.max(target_rc.bottom);
            }
            let dpi = GetDpiForWindow(owner).max(96);
            let scale = f64::from(canvas.viewport.scale) * f64::from(dpi) / 96.0;
            let rect = compute_placement(pin_rect, work_rect, res_sz, scale, dpi)?;
            let fast_ann = canvas
                .editor
                .elements()
                .is_empty()
                .then(|| canvas.editor.layers())
                .flatten()
                .and_then(|l| {
                    l.annotations
                        .as_ref()
                        .map(|a| (a.clone(), l.annotation_dimensions()))
                });
            let (vis, image) = if fast_ann.is_some() {
                (vis, canvas.image.as_ref()?.clone())
            } else {
                super::preview_source(&canvas, vis)?
            };
            Some((
                rect,
                vis,
                op,
                rev,
                image.pixels,
                (image.width, image.height),
                fast_ann,
            ))
        })
    };
    let Some((rect, vis, op, rev, base, base_sz, ann)) = snap else {
        hide_self(state);
        return;
    };
    let (pw, ph) = (
        (rect.right - rect.left).max(1) as u32,
        (rect.bottom - rect.top).max(1) as u32,
    );
    if checked_image_bytes(pw, ph).is_none_or(|b| b > MAX_PREVIEW_BYTES) {
        hide_self(state);
        return;
    }
    let key: FrameKey = (
        [rect.left, rect.top, rect.right, rect.bottom],
        vis.size,
        op,
        rev,
    );
    let outcome = {
        let mut slot = state.crop_preview.borrow_mut();
        if slot
            .as_ref()
            .is_none_or(|p| p.frame.hwnd.get().is_invalid())
        {
            *slot = Preview::create(owner).ok();
        }
        let Some(preview) = slot.as_ref() else {
            return;
        };
        let hwnd = preview.frame.hwnd.get();
        if preview.frame.last_key.get() == Some(key) && IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let ann_ref = ann.as_ref().map(|(p, sz)| (&p[..], *sz));
        let dc =
            state
                .crop_dibs
                .borrow_mut()
                .0
                .render((&base, base_sz), ann_ref, vis, op, (pw, ph));
        dc.map(|dc| (hwnd, dc))
    };
    let Some((hwnd, dc)) = outcome else {
        hide_self(state);
        return;
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    if UpdateLayeredWindow(
        hwnd,
        None,
        Some(&POINT {
            x: rect.left,
            y: rect.top,
        }),
        Some(&SIZE {
            cx: pw as i32,
            cy: ph as i32,
        }),
        Some(dc),
        Some(&POINT::default()),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    )
    .is_err()
    {
        hide_self(state);
        return;
    }
    if !IsWindowVisible(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    if let Some(preview) = state.crop_preview.borrow().as_ref() {
        preview.frame.last_key.set(Some(key));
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
