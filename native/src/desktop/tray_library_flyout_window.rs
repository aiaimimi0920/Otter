use super::*;
use std::{cell::RefCell, rc::Rc};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
pub(super) struct Window {
    hwnd: HWND,
    pub lib: usize,
    pub bounds: RECT,
    pub anchor: RECT,
    pub model: Rc<RefCell<Model>>,
}
pub(super) fn place(a: RECT, work: RECT, w: i32, h: i32) -> RECT {
    let left = if a.right + w > work.right {
        a.left - w
    } else {
        a.right
    }
    .clamp(work.left, (work.right - w).max(work.left));
    let top = a.top.clamp(work.top, (work.bottom - h).max(work.top));
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}
unsafe fn target(anchor: RECT) -> Result<(RECT, u32)> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut mi).ok()?;
    let (mut dx, mut dy) = (96, 96);
    GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)?;
    let work = mi.rcWork;
    let fit = |extent: i32, dip: u32| (extent.max(0) as u32).saturating_mul(96) / dip;
    Ok((
        work,
        dx.min(fit(work.right - work.left, 356))
            .min(fit(work.bottom - work.top, 390))
            .max(48),
    ))
}

impl Window {
    pub unsafe fn new(anchor: RECT, lib: usize, data: Arc<Data>) -> Result<Self> {
        let (work, dpi) = target(anchor)?;
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            // STATIC returns HTTRANSPARENT without SS_NOTIFY, causing Windows to route hover wheels behind the flyout.
            WS_POPUP | WINDOW_STYLE(windows::Win32::System::SystemServices::SS_NOTIFY.0),
            anchor.left,
            anchor.top,
            1,
            1,
            None,
            None,
            None,
            None,
        )?;
        let mut m = Model::default();
        m.lib = lib;
        m.data = data;
        m.dpi = dpi;
        m.filter();
        let (width, height) = (m.px(356), m.px(390));
        let b = place(anchor, work, width, height);
        let this = Self {
            hwnd: h,
            lib,
            anchor,
            bounds: b,
            model: Rc::new(RefCell::new(m)),
        };
        SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity)?;
        if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
            return Err(E_ACCESSDENIED.into());
        }
        let ptr = Rc::into_raw(this.model.clone());
        if !SetWindowSubclass(h, Some(proc), 1, ptr as usize).as_bool() {
            drop(Rc::from_raw(ptr));
            return Err(Error::from_win32());
        }
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            b.left,
            b.top,
            width,
            height,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        )?;
        Ok(this)
    }
    /// Reuse the live flyout HWND across History / Recent / Favorites switches so adjacent
    /// tray menu transitions never destroy-and-recreate or flash blank frames.
    pub unsafe fn retarget(&mut self, anchor: RECT, lib: usize, data: Arc<Data>) -> Result<()> {
        let (work, dpi) = target(anchor)?;
        let (width, height) = {
            let mut m = self.model.borrow_mut();
            if self.lib != lib {
                *m = Model::default();
                m.dpi = dpi;
                m.lib = lib;
                m.data = data;
                m.filter();
            } else if m.dpi != dpi {
                m.dpi = dpi;
                m.release_capture_state();
                m.hot = None;
            }
            (m.px(356), m.px(390))
        };
        let b = place(anchor, work, width, height);
        if b != self.bounds {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                b.left,
                b.top,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            self.bounds = b;
        }
        self.lib = lib;
        self.anchor = anchor;
        Ok(())
    }
    pub unsafe fn redraw(&self) {
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
    #[cfg(test)]
    pub(super) fn handle(&self) -> HWND {
        self.hwnd
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
unsafe extern "system" fn proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    p: usize,
) -> LRESULT {
    let ptr = p as *const RefCell<Model>;
    match msg {
        WM_NCHITTEST => return LRESULT(HTCLIENT as _),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as _),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEWHEEL => {
            Rc::increment_strong_count(ptr);
            let model = Rc::from_raw(ptr);
            if let Ok(mut m) = model.try_borrow_mut() {
                m.queued_wheel = m.queued_wheel.saturating_add((wp.0 >> 16) as i16 as i32);
            }
            let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(proc), id);
            drop(Rc::from_raw(ptr))
        }
        WM_PAINT => {
            Rc::increment_strong_count(ptr);
            let model = Rc::from_raw(ptr);
            let mut ps = PAINTSTRUCT::default();
            let target = BeginPaint(h, &mut ps);
            if let Ok(m) = model.try_borrow() {
                if let Ok(Some(frame)) =
                    desktop::buffered_paint::Frame::begin(target, &m.rect(0, 0, 356, 390))
                {
                    super::paint::paint(frame.dc, &m);
                    let _ = frame.commit();
                }
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
