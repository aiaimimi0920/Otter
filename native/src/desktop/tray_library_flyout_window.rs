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
impl Window {
    pub unsafe fn new(anchor: RECT, lib: usize, data: Arc<Data>) -> Result<Self> {
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST), &mut mi).ok()?;
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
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
        m.dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(48);
        m.filter();
        let (width, height) = (m.px(356), m.px(390));
        let b = place(anchor, mi.rcWork, width, height);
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
    pub unsafe fn redraw(&self) {
        let _ = InvalidateRect(Some(self.hwnd), None, false);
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
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as _),
        WM_ERASEBKGND => return LRESULT(1),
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
