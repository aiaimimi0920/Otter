//! Logical hiding consistent with the baseline; called only by armed shared leases, without SW_HIDE or delayed sleep.
use super::*;
impl Snapshot {
    pub fn apply_hidden(&self) -> Result<()> {
        self.apply_hidden_mode(false)
    }

    /// Keep DWM + WGC compositing minimized or tray-hidden (`SW_HIDE`) windows at `alpha = 1` behind all windows;
    /// when recovering a tray-hidden source, add `WS_EX_TOOLWINDOW` so its taskbar button remains absent until recalled.
    pub fn apply_hidden_mode(&self, keep_tray_rendering: bool) -> Result<()> {
        self.target.validate()?;
        unsafe {
            let hwnd = self.target.hwnd();
            let tray_hidden = (self.visible || keep_tray_rendering)
                && !IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool();
            let mut style =
                self.extended_style | WS_EX_LAYERED.0 as isize | WS_EX_TRANSPARENT.0 as isize;
            if tray_hidden {
                style = (style | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
            }
            self.target.validate()?;
            SetLastError(ERROR_SUCCESS);
            let previous = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
            if previous == 0 && GetLastError() != ERROR_SUCCESS {
                return Err(Error::new(HIDE_DENIED, "Cannot change Live source style"));
            }
            self.target.validate()?;
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & style != style {
                return Err(Error::new(
                    HIDE_DENIED,
                    "Live source rejected transparency style",
                ));
            }
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)
                .map_err(|_| Error::new(HIDE_DENIED, "Cannot set Live source opacity"))?;
            self.target.validate()?;
            // Apply `alpha = 1` before `SW_SHOWNOACTIVATE` so un-minimizing or un-hiding a tray window never flashes on screen.
            if IsIconic(hwnd).as_bool() || tray_hidden {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                self.target.validate()?;
                if IsIconic(hwnd).as_bool() {
                    return Err(Error::new(E_FAIL, "Live source remained minimized"));
                }
                if tray_hidden && !IsWindowVisible(hwnd).as_bool() {
                    return Err(Error::new(E_FAIL, "Live source remained hidden"));
                }
            }
            SetWindowPos(
                hwnd,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )?;
            self.target.validate()
        }
    }
}
