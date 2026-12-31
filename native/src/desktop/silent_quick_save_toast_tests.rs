//! Selection shortcuts (`Ctrl+T` / `Ctrl+S` / preset intent), zero-modal silent quick-save, and `SilentToast` no-activate window contract tests.
use super::super::{
    capture_region::release::test_select_ordinary_with_preset,
    document_window::DocumentWindow,
    export,
    image::Image,
    quick_access_dock as dock,
    silent_capture_toast::{self, Action, Tone},
    State,
};
use super::{shutdown as save_shutdown, start, test_wait_finished};
use otter_core::capture_commit_intent::Intent;
use std::{ffi::OsString, fs, path::PathBuf};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, GetWindowDisplayAffinity, GetWindowLongW, IsWindowVisible, SendMessageW, GWL_EXSTYLE,
    MA_NOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WM_CLOSE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        unsafe {
            save_shutdown();
            dock::shutdown();
            silent_capture_toast::shutdown();
        }
    }
}

struct EnvDirGuard {
    dir: PathBuf,
    prev: Option<OsString>,
}
impl EnvDirGuard {
    fn new() -> Self {
        let guid = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("otter-silent-save-{guid:?}"));
        let prev = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
        std::env::set_var("OTTER_NATIVE_PROFILE_DIR", &dir);
        Self { dir, prev }
    }
}
impl Drop for EnvDirGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("OTTER_NATIVE_PROFILE_DIR", v),
            None => std::env::remove_var("OTTER_NATIVE_PROFILE_DIR"),
        }
        let saved = self.dir.join("saved");
        if saved.is_dir() {
            for entry in fs::read_dir(&saved).into_iter().flatten().flatten() {
                let _ = fs::remove_file(entry.path());
            }
            let _ = fs::remove_dir(&saved);
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

struct KeyRestore([u8; 256]);
impl Drop for KeyRestore {
    fn drop(&mut self) {
        unsafe {
            let _ = SetKeyboardState(&self.0);
        }
    }
}

unsafe fn drag_key_intent(
    vk: usize,
    preset: Option<Intent>,
    modifiers: &[VIRTUAL_KEY],
    tab: bool,
) -> Option<Intent> {
    let mut keys = [0u8; 256];
    // Enter refinement with bare Tab, not Ctrl+Tab or the Shift+Tab loupe shortcut.
    SetKeyboardState(&keys).unwrap();
    for modifier in modifiers {
        keys[modifier.0 as usize] = 0x80;
    }
    let screen = RECT {
        left: -300,
        top: -100,
        right: 0,
        bottom: 100,
    };
    test_select_ordinary_with_preset(screen, preset, |hwnd| {
        let start = Some(LPARAM(50 | (40 << 16)));
        let end = Some(LPARAM(110 | (80 << 16)));
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), start);
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), end);
        if tab {
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_TAB.0 as usize)), None);
            SendMessageW(hwnd, WM_LBUTTONUP, None, end);
        }
        if vk != 0 {
            SetKeyboardState(&keys).unwrap();
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(vk)), Some(LPARAM(0)));
        } else {
            SendMessageW(hwnd, WM_LBUTTONUP, None, end);
        }
        // Close rejected cases without hanging if a positive dispatch regresses.
        SendMessageW(hwnd, WM_CLOSE, None, None);
    })
    .unwrap()
    .map(|picked| picked.0.intent)
}

#[test]
fn ctrl_t_ctrl_s_selection_and_quick_save_writes_incremented_png_without_modal() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut original = [0u8; 256];
        GetKeyboardState(&mut original).unwrap();
        let _keys = KeyRestore(original);
        for tab in [false, true] {
            assert_eq!(drag_key_intent(0x51, None, &[VK_CONTROL], tab), None);
            assert_eq!(
                drag_key_intent(0x54, None, &[VK_CONTROL], tab),
                Some(Intent::SilentOcr)
            );
            assert_eq!(
                drag_key_intent(0x53, None, &[VK_CONTROL], tab),
                Some(Intent::QuickSave)
            );
            assert_eq!(
                drag_key_intent(0x54, None, &[VK_CONTROL, VK_MENU], tab),
                None
            );
            assert_eq!(
                drag_key_intent(0x53, None, &[VK_CONTROL, VK_SHIFT], tab),
                None
            );
        }
        assert_eq!(
            drag_key_intent(0, Some(Intent::SilentOcr), &[], false),
            Some(Intent::SilentOcr)
        );
        assert_eq!(
            drag_key_intent(13, Some(Intent::QuickSave), &[], true),
            Some(Intent::QuickSave)
        );
    });

    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = super::super::Apartment::new().unwrap();
        let _cleanup = Cleanup;
        let guard = EnvDirGuard::new();
        let _language = dock::test_notice_language();
        let instance = crate::desktop::workspace_window_fixture::register();
        let state = State::new(None, false).unwrap();
        state.naming.borrow_mut().sticker_save_pattern = "Otter_{width}x{height}".into();
        let doc = DocumentWindow::create(instance, state, false).unwrap();

        let color = [11u8, 22, 33, 255];
        let image = Image {
            width: 2,
            height: 2,
            pixels: color.repeat(4).into(),
        };
        let origin = POINT { x: 12, y: 24 };
        start(doc.window.0, &doc.state, image.clone(), origin);
        test_wait_finished();
        // Dispatch through the real host: drag-out also consumes timer messages.
        SendMessageW(doc.window.0, WM_TIMER, Some(WPARAM(super::TIMER)), None);
        let (toast, tone, _) = silent_capture_toast::test_snapshot();
        assert_eq!(tone, Tone::Success);
        assert!(IsWindowVisible(toast).as_bool());
        use neuro_mini_ui::theme::{Graphite, Preference};
        let switch = |mode| {
            let mut profile = crate::app_settings_document::Document::default();
            profile.set_ui_theme(mode).unwrap();
            doc.state.appearance.install_startup_tool_profiles(&profile);
        };
        let action = silent_capture_toast::test_palette(toast, "toast-dark");
        assert!(action.right > action.left);
        switch(Preference::Light);
        assert_eq!(crate::desktop::strip_theme::current(), Graphite::Light);
        assert_eq!(
            silent_capture_toast::test_palette(toast, "toast-light"),
            action
        );
        switch(Preference::Dark);
        assert_eq!(
            silent_capture_toast::test_palette(toast, "toast-restored"),
            action
        );

        dock::enqueue(doc.window.0, &doc.state, image.clone(), origin, None, None).unwrap();
        let id = dock::test_card_ids()[0];
        super::start_card(doc.window.0, &doc.state, image.clone(), origin, Some(id));
        test_wait_finished();
        let progress = dock::test_notice(id).expect("save feedback before completion");
        dock::test_print_notice(id, "quick-saving");
        assert!(IsWindowVisible(progress).as_bool());
        assert!(dock::saved_path(progress).is_none());
        assert!(!dock::test_delivery_pending(id));
        SendMessageW(doc.window.0, WM_TIMER, Some(WPARAM(super::TIMER)), None);
        let notice = dock::test_notice(id).unwrap();
        dock::test_print_notice(id, "quick-save");
        {
            let cards = dock::test_card_ids();
            switch(Preference::Light);
            assert_eq!(crate::desktop::strip_theme::current(), Graphite::Light);
            dock::test_print_notice(id, "quick-save-light");
            assert_eq!(dock::test_notice(id), Some(notice));
            assert_eq!(dock::test_card_ids(), cards);
            switch(Preference::Dark);
            assert_eq!(crate::desktop::strip_theme::current(), Graphite::Dark);
            dock::test_print_notice(id, "quick-save-restored");
        }
        assert!(IsWindowVisible(notice).as_bool());
        assert!(!IsWindowVisible(toast).as_bool());

        assert!(!doc.state.modals.blocked());
        assert!(doc.state.new_pin.borrow().is_none());

        let saved = guard.dir.join("saved");
        let mut files: Vec<PathBuf> = fs::read_dir(&saved)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].file_name().unwrap(), "Otter_2x2.png");
        assert_eq!(files[1].file_name().unwrap(), "Otter_2x2_2.png");
        assert_eq!(dock::saved_path(notice).as_ref(), Some(&files[1]));
        for path in &files {
            let decoded = export::decode_png(fs::read(path).unwrap());
            assert_eq!((decoded.width, decoded.height), (2, 2));
            assert_eq!(&*decoded.pixels, &*image.pixels);
        }
    });
}

#[test]
fn silent_toast_window_never_activates_and_excludes_from_capture() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = super::super::Apartment::new().unwrap();
        let _cleanup = Cleanup;
        silent_capture_toast::show(
            HWND::default(),
            Some(POINT { x: 100, y: 100 }),
            Tone::Success,
            "ok",
            "sub",
            Action::ToPin,
            Some(2000),
        )
        .unwrap();
        let (hwnd, tone, _) = silent_capture_toast::test_snapshot();
        assert!(!hwnd.is_invalid());
        assert_eq!(tone, Tone::Success);
        assert_eq!(
            SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None),
            LRESULT(MA_NOACTIVATE as isize)
        );
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let required = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        assert_eq!(ex_style & required.0, required.0);
        assert_eq!(GetPropW(hwnd, w!("NonRudeHWND")).0 as usize, 1);
        let mut affinity = 0u32;
        GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
    });
}
