//! Owned extended-style bits for whole-pin input transparency without state coupling.
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::{Error, Result};
use windows::Win32::Foundation::{SetLastError, WIN32_ERROR};
use windows::Win32::System::Threading::GetCurrentThreadId;

const BITS: u32 = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;

#[derive(Clone, Copy)]
pub struct Styles(u32);
impl Styles {
    pub unsafe fn snapshot(hwnd: HWND, owns: &impl Fn() -> bool) -> Result<Self> {
        Ok(Self(read(hwnd, owns)? & BITS))
    }
    pub unsafe fn enable(hwnd: HWND, owns: &impl Fn() -> bool) -> Result<()> {
        set(hwnd, BITS, owns)
    }
    pub unsafe fn restore(self, hwnd: HWND, owns: &impl Fn() -> bool) -> Result<()> {
        set(hwnd, self.0, owns)
    }
}

unsafe fn read(hwnd: HWND, owns: &impl Fn() -> bool) -> Result<u32> {
    if !owns() || GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() {
        return Err(Error::new(E_HANDLE, "Pin input style owner changed"));
    }
    SetLastError(WIN32_ERROR(0));
    let result = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if result == 0 && GetLastError() != WIN32_ERROR(0) {
        return Err(Error::from_win32());
    }
    Ok(result as u32)
}

unsafe fn set(hwnd: HWND, bits: u32, owns: &impl Fn() -> bool) -> Result<()> {
    let before = read(hwnd, owns)?;
    let after = (before & !BITS) | bits;
    if before != after {
        SetLastError(WIN32_ERROR(0));
        if SetWindowLongPtrW(hwnd, GWL_EXSTYLE, after as isize) == 0
            && GetLastError() != WIN32_ERROR(0)
        {
            return Err(Error::from_win32());
        }
        read(hwnd, owns)?;
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        )?;
    }
    if read(hwnd, owns)? & (BITS | WS_EX_NOREDIRECTIONBITMAP.0)
        != after & (BITS | WS_EX_NOREDIRECTIONBITMAP.0)
    {
        return Err(Error::new(E_FAIL, "Pin input style did not take effect"));
    }
    Ok(())
}
