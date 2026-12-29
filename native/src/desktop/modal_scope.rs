//! Application-wide modal-state observation; weak references neither extend document lifetime nor change independent document Guards.
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
use windows::Win32::{
    Foundation::HWND,
    UI::{
        Input::KeyboardAndMouse::IsWindowEnabled,
        WindowsAndMessaging::{GetWindow, IsWindowVisible, GW_OWNER},
    },
};

#[derive(Clone, Default)]
pub(super) struct Scope {
    flags: Rc<RefCell<Vec<Weak<Cell<bool>>>>>,
    popup: Rc<Cell<Option<usize>>>,
    export: Rc<Cell<Option<(HWND, usize)>>>,
    watermark: Rc<RefCell<super::export_job::WatermarkKeys>>,
}

pub(super) struct ExportGuard {
    scope: Scope,
    _active: Rc<Cell<bool>>,
}

impl Drop for ExportGuard {
    fn drop(&mut self) {
        self.scope.export.set(None);
        self.scope.watermark.take();
    }
}

pub(super) struct PopupGuard {
    popup: Rc<Cell<Option<usize>>>,
    previous: Option<usize>,
}

impl Drop for PopupGuard {
    fn drop(&mut self) {
        self.popup.set(self.previous);
    }
}

impl Scope {
    pub fn export_open(&self) -> bool {
        self.export.get().is_some()
    }

    #[cfg(test)]
    pub fn enter_export(&self, dialog: HWND) -> ExportGuard {
        self.enter_export_with_keys(dialog, Default::default())
    }

    pub fn enter_export_with_keys(
        &self,
        dialog: HWND,
        keys: super::export_job::WatermarkKeys,
    ) -> ExportGuard {
        // The selector's guards unwind as soon as this window opens. Only the
        // export's own gate can be exempted, never a subsequent file dialog.
        let active = Rc::new(Cell::new(true));
        self.register(&active);
        self.watermark.replace(keys);
        self.export
            .set(Some((dialog, Rc::as_ptr(&active) as usize)));
        ExportGuard {
            scope: self.clone(),
            _active: active,
        }
    }

    pub unsafe fn translate_export(
        &self,
        msg: &windows::Win32::UI::WindowsAndMessaging::MSG,
    ) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::*;
        self.export.get().is_some_and(|(h, _)| {
            (WM_KEYFIRST..=WM_KEYLAST).contains(&msg.message)
                && ({
                    let keys = self.watermark.borrow().clone();
                    keys.translate(msg)
                } || ((msg.hwnd == h || IsChild(h, msg.hwnd).as_bool())
                    && IsDialogMessageW(h, msg).as_bool()))
        })
    }

    pub unsafe fn export_hotkey(&self, hwnd: HWND, command: usize) -> Option<PopupGuard> {
        let (dialog, flag) = self.export.get()?;
        if !matches!(
            command,
            super::capture_input::DEFAULT | super::capture_input::FROZEN
        ) || !IsWindowVisible(dialog).as_bool()
            || !IsWindowEnabled(dialog).as_bool()
            || !(IsWindowEnabled(hwnd).as_bool() || GetWindow(dialog, GW_OWNER).ok() == Some(hwnd))
        {
            return None;
        }
        Some(PopupGuard {
            popup: self.popup.clone(),
            previous: self.popup.replace(Some(flag)),
        })
    }

    pub fn register(&self, flag: &Rc<Cell<bool>>) {
        let mut flags = self.flags.borrow_mut();
        flags.retain(|flag| flag.strong_count() != 0);
        let weak = Rc::downgrade(flag);
        if !flags.iter().any(|entry| entry.ptr_eq(&weak)) {
            flags.push(weak);
        }
    }

    pub fn blocked(&self) -> bool {
        // Query read-only Cells without Win32 or list borrows across modal message loops.
        self.flags
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .any(|flag| flag.get())
    }

    /// Mark `flag` as an open native popup menu (tray or pin context menu) so background tasks
    /// still see `blocked() == true` while global capture hotkeys (`Ctrl+1`) remain admitted.
    pub fn enter_popup(&self, flag: &Cell<bool>) -> PopupGuard {
        let addr = flag as *const Cell<bool> as usize;
        let previous = self.popup.replace(Some(addr));
        PopupGuard {
            popup: self.popup.clone(),
            previous,
        }
    }

    /// Temporarily clear popup exemption while a nested capture session runs inside an open menu.
    pub fn suspend_popup(&self) -> PopupGuard {
        let previous = self.popup.replace(None);
        PopupGuard {
            popup: self.popup.clone(),
            previous,
        }
    }

    pub fn has_active_popup(&self) -> bool {
        self.popup.get().is_some()
    }

    pub fn is_popup_flag(&self, flag: &Cell<bool>) -> bool {
        self.popup.get() == Some(flag as *const Cell<bool> as usize)
    }

    pub fn blocked_excluding_popup(&self) -> bool {
        let popup = self.popup.get();
        self.flags
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .any(|flag| flag.get() && Some(Rc::as_ptr(&flag) as usize) != popup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observes_other_documents_without_sharing_their_local_lock() {
        let scope = Scope::default();
        let first = Rc::new(Cell::new(false));
        let second = Rc::new(Cell::new(false));
        scope.register(&first);
        scope.register(&second);
        let other = scope.clone();
        let guard = crate::desktop::file_dialog::Guard::begin(&first).unwrap();
        assert!(other.blocked());
        assert!(!second.get());
        let second_guard = crate::desktop::file_dialog::Guard::begin(&second).unwrap();
        drop(guard);
        assert!(other.blocked());
        drop(second_guard);
        assert!(!scope.blocked());
    }
    #[test]
    fn duplicate_registration_and_closed_document_do_not_retain_state() {
        let scope = Scope::default();
        let flag = Rc::new(Cell::new(true));
        scope.register(&flag);
        scope.register(&flag);
        assert_eq!(scope.flags.borrow().len(), 1);
        assert_eq!(Rc::strong_count(&flag), 1);
        drop(flag);
        assert!(!scope.blocked());
        let next = Rc::new(Cell::new(false));
        scope.register(&next);
        assert_eq!(scope.flags.borrow().len(), 1);
    }
    #[test]
    fn popup_exemption_admits_hotkey_capture_until_suspended_or_another_modal_blocks() {
        let scope = Scope::default();
        let tray_flag = Rc::new(Cell::new(false));
        let other_modal = Rc::new(Cell::new(false));
        scope.register(&tray_flag);
        scope.register(&other_modal);

        let _fg = crate::desktop::file_dialog::Guard::begin(&tray_flag).unwrap();
        assert!(scope.blocked());
        assert!(scope.blocked_excluding_popup());

        let popup = scope.enter_popup(&tray_flag);
        assert!(scope.blocked());
        assert!(scope.has_active_popup());
        assert!(scope.is_popup_flag(&tray_flag));
        assert!(!scope.blocked_excluding_popup());

        // Suspending during nested capture restores full blocking until capture exits.
        {
            let _suspend = scope.suspend_popup();
            assert!(!scope.has_active_popup());
            assert!(scope.blocked_excluding_popup());
        }
        assert!(!scope.blocked_excluding_popup());

        // Any independent modal still blocks even while popup is open.
        other_modal.set(true);
        assert!(scope.blocked_excluding_popup());
        other_modal.set(false);
        drop(popup);
        assert!(scope.blocked_excluding_popup());
    }
}
