//! Targeted-hook owner for the same-package DLL; input and independent recovery share loading/rollback/unloading, never installing on thread 0.
use crate::live_window_target::Target;
use std::os::windows::ffi::OsStrExt;
use windows::{
    core::{s, Error, Result, PCWSTR},
    Win32::{Foundation::*, System::LibraryLoader::*, UI::WindowsAndMessaging::*},
};
#[cfg(test)]
#[path = "live_hook_package_tests.rs"]
mod package_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Missing,
    Unreadable,
    Mismatch,
}
impl Component {
    fn failure(self) -> Error {
        match self {
            Self::Missing => Error::new(ERROR_FILE_NOT_FOUND.to_hresult(), "Live hook DLL missing"),
            Self::Unreadable => Error::new(
                ERROR_BAD_EXE_FORMAT.to_hresult(),
                "Live hook DLL could not be loaded",
            ),
            Self::Mismatch => Error::new(
                ERROR_REVISION_MISMATCH.to_hresult(),
                "Live hook package or ABI mismatch",
            ),
        }
    }
    pub(crate) fn classify(error: &Error) -> Option<Self> {
        [Self::Missing, Self::Unreadable, Self::Mismatch]
            .into_iter()
            .find(|c| c.failure().code() == error.code())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hover,
    Native,
    Layer,
}
pub struct Hooks {
    hooks: Vec<HHOOK>,
    module: HMODULE,
}
impl Hooks {
    pub fn install(target: &Target, kind: Kind) -> Result<Self> {
        target.validate()?;
        let thread = unsafe { GetWindowThreadProcessId(target.hwnd(), None) };
        if thread == 0 {
            return Err(Error::new(E_ABORT, "Live source thread closed"));
        }
        target.validate()?;
        #[cfg(test)]
        if kind == Kind::Layer
            && target.process_id()
                == unsafe { windows::Win32::System::Threading::GetCurrentProcessId() }
        {
            return Self::local_layer(target, thread);
        }
        let path = std::env::current_exe()
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?
            .parent()
            .ok_or_else(|| Error::new(E_FAIL, "Live executable directory missing"))?
            .join("otter_live_hover_hook.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if matches!(path.try_exists(), Ok(false)) {
            return Err(Component::Missing.failure());
        }
        unsafe {
            let module = LoadLibraryExW(
                PCWSTR(wide.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .map_err(|_| Component::Unreadable.failure())?;
            let mut owner = Self {
                hooks: Vec::new(),
                module,
            };
            // No metadata function call across an unknown ABI. This compatibility check
            // runs after Windows loads the image; it is not publisher authentication.
            let marker = windows::core::PCSTR(otter_live_hover_hook::PACKAGE_MARKER.as_ptr());
            if GetProcAddress(module, marker).is_none() {
                return Err(Component::Mismatch.failure());
            }
            let exports = match kind {
                Kind::Layer => [
                    (WH_GETMESSAGE, s!("otter_live_layer_get")),
                    (WH_CALLWNDPROC, s!("otter_live_layer_call")),
                    (WH_CALLWNDPROCRET, s!("otter_live_native_return")),
                ],
                _ => [
                    (WH_GETMESSAGE, s!("otter_live_hover_hook")),
                    (WH_CALLWNDPROC, s!("otter_live_native_call")),
                    (WH_CALLWNDPROCRET, s!("otter_live_native_return")),
                ],
            };
            let callbacks = exports
                .into_iter()
                .take(if kind == Kind::Hover { 1 } else { 3 })
                .map(|(kind_id, name)| {
                    GetProcAddress(module, name)
                        .map(|proc| (kind_id, proc))
                        .ok_or_else(|| Component::Mismatch.failure())
                })
                .collect::<Result<Vec<_>>>()?;
            for (kind_id, proc) in callbacks {
                target.validate()?;
                owner.hooks.push(SetWindowsHookExW(
                    kind_id,
                    Some(std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
                    >(proc)),
                    Some(HINSTANCE(module.0)),
                    thread,
                )?);
            }
            target.validate()?;
            Ok(owner) // The same Drop rolls back any partial installation failure; do not lose the local DLL reference.
        }
    }
    #[cfg(test)]
    fn local_layer(target: &Target, thread: u32) -> Result<Self> {
        // Only this test process's owned windows use rlib callbacks; cross-process use still requires the actual same-package DLL.
        let mut owner = Self {
            hooks: Vec::new(),
            module: HMODULE::default(),
        };
        for (kind, callback) in [
            (
                WH_GETMESSAGE,
                otter_live_hover_hook::native_layer_dispatch::otter_live_layer_get
                    as unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
            ),
            (
                WH_CALLWNDPROC,
                otter_live_hover_hook::native_layer_dispatch::otter_live_layer_call,
            ),
            (
                WH_CALLWNDPROCRET,
                otter_live_hover_hook::native_popup::otter_live_native_return,
            ),
        ] {
            target.validate()?;
            owner
                .hooks
                .push(unsafe { SetWindowsHookExW(kind, Some(callback), None, thread)? });
        }
        target.validate()?;
        Ok(owner)
    }
    pub fn closed(&self) -> bool {
        self.hooks.is_empty() && self.module.is_invalid()
    }
    pub fn detach(&mut self) -> Result<()> {
        unsafe {
            while let Some(&hook) = self.hooks.last() {
                if let Err(error) = UnhookWindowsHookEx(hook) {
                    if error.code() != ERROR_INVALID_HOOK_HANDLE.to_hresult() {
                        return Err(error); // Without confirmed unloading, do not release a module that may still execute callbacks.
                    }
                }
                self.hooks.pop();
            }
            if !self.module.is_invalid() {
                FreeLibrary(self.module)?;
                self.module = HMODULE::default();
            }
        }
        Ok(())
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        if let Err(error) = self.detach() {
            eprintln!("native-live-hook-cleanup: {error}");
        }
    }
}
