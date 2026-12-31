//! Curated Win32 symbol subsets replacing wide `::*` globs on high-fanout roots.
pub(crate) mod foundation {
    #[cfg(test)]
    #[allow(unused_imports)]
    pub(crate) use windows::Win32::Foundation::WAIT_OBJECT_0;
    pub(crate) use windows::Win32::Foundation::{
        GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, E_ABORT, E_ACCESSDENIED, E_FAIL,
        E_HANDLE, E_INVALIDARG, E_OUTOFMEMORY, E_UNEXPECTED, HANDLE, HINSTANCE, HWND, LPARAM,
        LRESULT, POINT, RECT, SIZE, S_OK, WPARAM,
    };
}
#[path = "win_prelude_accessibility.rs"]
pub(crate) mod accessibility;
#[path = "win_prelude_gdi.rs"]
pub(crate) mod gdi;
#[path = "win_prelude_gdi_surface.rs"]
pub(crate) mod gdi_surface;
#[path = "win_prelude_windowsandmessaging.rs"]
pub(crate) mod windowsandmessaging;
#[path = "win_prelude_wm_app.rs"]
pub(crate) mod wm_app;
#[path = "win_prelude_wm_desktop.rs"]
pub(crate) mod wm_desktop;
