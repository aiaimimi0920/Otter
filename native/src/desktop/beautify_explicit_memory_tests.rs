//! Drive the real export modal on a private desktop against an isolated profile.
use super::*;
use crate::{
    app_settings_document::Document, desktop::application::appearance::Shared, image_decode::Image,
    ui_text::text,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use windows::core::w;

struct Dialog(HWND);
impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(
                Some(self.0),
                WM_COMMAND,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            );
        }
    }
}
unsafe fn find(tid: u32) -> Dialog {
    unsafe extern "system" fn visit(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let mut class = [0; 8];
        let len = GetClassNameW(hwnd, &mut class) as usize;
        if String::from_utf16_lossy(&class[..len]) == "#32770" && IsWindowVisible(hwnd).as_bool() {
            *(lp.0 as *mut HWND) = hwnd;
            return false.into();
        }
        true.into()
    }
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let mut h = HWND::default();
        let _ = EnumThreadWindows(tid, Some(visit), LPARAM(&mut h as *mut HWND as isize));
        if !h.is_invalid() {
            return Dialog(h);
        }
        assert!(Instant::now() < until, "export dialog did not open");
        std::thread::sleep(Duration::from_millis(10));
    }
}
unsafe fn open(
    owner: HWND,
    profile: &Path,
    pass: u8,
    stored_labels: Option<(String, String)>,
) -> (Option<Choice>, (String, String)) {
    let shared = Shared::fixture(profile.to_owned());
    let tid = windows::Win32::System::Threading::GetCurrentThreadId();
    let worker = std::thread::spawn(move || {
        let dialog = find(tid);
        let h = dialog.0;
        let click = |id| SendDlgItemMessageW(h, id, BM_CLICK, WPARAM(0), LPARAM(0));
        let badge = |key| assert_eq!(read_field(h, remember::ID), text(key));
        let swatches =
            || IsWindowVisible(GetDlgItem(Some(h), beautify::BG_BASE).unwrap()).as_bool();
        let labels = || {
            (
                read_field(h, beautify::PADDING_LABEL),
                read_field(h, beautify::RADIUS_LABEL),
            )
        };
        if pass < 2 {
            badge("beautify-remember-default");
            assert!(!swatches());
            click(beautify::TOGGLE);
            click(beautify::BG_BASE + 2);
            for id in [beautify::PADDING, beautify::RADIUS] {
                SendDlgItemMessageW(h, id, WM_KEYDOWN, WPARAM(0x27), LPARAM(0));
            }
            if pass == 1 {
                click(beautify::AUTO_BALANCE);
                click(remember::ID);
            }
        } else if pass < 4 {
            badge("beautify-remembered");
            assert!(swatches());
            assert_eq!(Some(labels()), stored_labels);
            if pass == 2 {
                // The real layered window must not leave scrolled-out controls
                // sitting over the destination or footer on template restore.
                let bounds = |id| {
                    let mut r = RECT::default();
                    GetWindowRect(GetDlgItem(Some(h), id).unwrap(), &mut r).unwrap();
                    r
                };
                let file = bounds(layout::FILE_EDIT_ID);
                let save = bounds(IDOK.0);
                for id in [
                    beautify::HEADER_BASE,
                    layout::WM_VIS_SWITCH,
                    layout::WM_CONFIG_BTN,
                ] {
                    let r = bounds(id);
                    assert!(r.bottom <= file.top || r.top >= save.bottom, "{id}: {r:?}");
                }
                crate::desktop::modal_bitmap_fixture::print(h, "export-restored-template");
                click(beautify::AUTO_BALANCE);
                badge("beautify-update-default");
                click(beautify::AUTO_BALANCE);
                badge("beautify-remembered");
                click(beautify::BG_BASE + 3);
                badge("beautify-update-default");
            } else {
                click(remember::ID);
            }
        } else {
            badge("beautify-remember-default");
            assert!(!swatches());
        }
        let until = Instant::now() + Duration::from_secs(8);
        let wait_label = |key| {
            while read_field(h, remember::ID) != text(key) {
                assert!(Instant::now() < until, "template did not settle to {key}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        if pass == 1 {
            wait_label("beautify-remembered");
        }
        if pass == 3 {
            wait_label("beautify-remember-default");
        }
        let values = labels();
        if matches!(pass, 0 | 2) {
            PostMessageW(Some(h), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0)).unwrap();
            std::mem::forget(dialog);
        }
        values
    });
    let source = Source {
        image: Image {
            width: 8,
            height: 8,
            pixels: vec![255; 256].into(),
        },
        editor: crate::editor::Editor::default(),
        style: Default::default(),
        opacity: 1.0,
    };
    let folder = profile.parent().unwrap();
    let choice = choose_remembered(
        owner,
        source,
        format!("beautify-{pass}"),
        folder.to_owned(),
        &preference::Preference::load(Some(folder)).unwrap(),
        &|| None,
        None,
        Some(&shared),
        None,
    )
    .unwrap();
    (choice, worker.join().unwrap())
}

#[test]
fn beautify_explicit_memory_survives_reopen_and_drafts_never_write() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let root = crate::test_temp_root().join(format!(
            "otter-beautify-{:?}",
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).unwrap();
            }
        }
        let _cleanup = Cleanup(root.clone());
        let profile = root.join("app-settings.json");
        let initial = br#"{"schemaVersion":2,"other":{"keep":true}}"#;
        fs::write(&profile, initial).unwrap();
        let owner = crate::desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("beautify fixture"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        open(owner.0, &profile, 0, None)
            .0
            .unwrap()
            .commit()
            .unwrap();
        assert_eq!(fs::read(&profile).unwrap(), initial);
        let (_, labels) = open(owner.0, &profile, 1, None);
        let stored = fs::read(&profile).unwrap();
        let (template, balance) = Document::decode(&stored)
            .unwrap()
            .export_beautify_memory()
            .unwrap()
            .unwrap();
        assert!(balance);
        assert_eq!(template.background, beautify::BACKGROUNDS[2]);
        assert!(template.enabled);
        assert_ne!(template.padding, beautify::Controls::default().padding);
        assert_ne!(template.radius, beautify::Controls::default().radius);
        open(owner.0, &profile, 2, Some(labels.clone()))
            .0
            .unwrap()
            .commit()
            .unwrap();
        assert_eq!(fs::read(&profile).unwrap(), stored);
        open(owner.0, &profile, 3, Some(labels));
        assert!(Document::decode(&fs::read(&profile).unwrap())
            .unwrap()
            .export_beautify_default()
            .unwrap()
            .is_none());
        open(owner.0, &profile, 4, None);
    });
}
