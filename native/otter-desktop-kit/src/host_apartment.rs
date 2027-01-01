//! RAII guards for single-threaded COM apartments and owned HWNDs.
use crate::win_prelude::foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindow};

pub struct Apartment;
impl Apartment {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            use windows::Win32::System::Com::*;
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::System::Com::CoUninitialize();
        }
    }
}

/// Owned by the creating thread; Drop after explicit destruction must not destroy HWND again.
pub struct Window(pub HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = crate::smoke_timing::run("window-destroy", || DestroyWindow(self.0));
            }
        }
    }
}
