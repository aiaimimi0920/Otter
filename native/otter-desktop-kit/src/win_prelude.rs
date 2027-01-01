//! Curated Win32 symbol subsets replacing wide `::*` globs on high-fanout roots.
pub mod foundation {
    #[cfg(any(test, feature = "test-support"))]
    #[allow(unused_imports)]
    pub use windows::Win32::Foundation::WAIT_OBJECT_0;
    pub use windows::Win32::Foundation::{
        GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, E_ABORT, E_ACCESSDENIED, E_FAIL,
        E_HANDLE, E_INVALIDARG, E_OUTOFMEMORY, E_UNEXPECTED, HANDLE, HINSTANCE, HWND, LPARAM,
        LRESULT, POINT, RECT, SIZE, S_OK, WPARAM,
    };
}
#[path = "win_prelude_accessibility.rs"]
pub mod accessibility;
#[path = "win_prelude_gdi.rs"]
pub mod gdi;
#[path = "win_prelude_gdi_surface.rs"]
pub mod gdi_surface;
#[path = "win_prelude_windowsandmessaging.rs"]
pub mod windowsandmessaging;
#[path = "win_prelude_wm_app.rs"]
pub mod wm_app;
#[path = "win_prelude_wm_desktop.rs"]
pub mod wm_desktop;
