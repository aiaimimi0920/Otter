//! Minimal Foundation re-exports shared across desktop modules without expanding wildcard namespaces.
#[cfg(any(test, feature = "test-support"))]
pub use windows::Win32::Foundation::WAIT_OBJECT_0;
pub use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, E_ABORT, E_ACCESSDENIED, E_FAIL, E_HANDLE,
    E_INVALIDARG, E_OUTOFMEMORY, E_UNEXPECTED, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    RECT, SIZE, S_OK, WPARAM,
};
