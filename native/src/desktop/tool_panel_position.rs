//! Monitor work area shared by anchored pin controls.
use windows::{
    core::{Error, Result},
    Win32::{Foundation::RECT, Graphics::Gdi::*},
};
pub(in crate::desktop) unsafe fn work_area(rect: &RECT) -> Result<RECT> {
    let monitor = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return Err(Error::from_win32());
    }
    Ok(info.rcWork)
}
