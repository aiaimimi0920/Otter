//! Observe the real modal dialog, not a second implementation of its command routing.
use super::*;
use crate::desktop::{modal_bitmap_fixture, workspace_window_fixture, Apartment, Window};
use std::cell::Cell;
use windows::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::GetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

thread_local! {
    static HOST: RefCell<Option<std::rc::Rc<crate::desktop::State>>> = const { RefCell::new(None) };
    static OWNER: Cell<HWND> = Cell::new(HWND::default());
    static DRIVEN: Cell<bool> = const { Cell::new(false) };
    static START: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static ACTION: Cell<i32> = const { Cell::new(0) };
    static LIGHT: Cell<bool> = const {Cell::new(false)};
    static COMMANDS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    static FAILURE: RefCell<Option<Box<dyn std::any::Any + Send>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn observe(
    h: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_COMMAND && wp.0 >> 16 == BN_CLICKED as usize {
        let cmd = (wp.0 & 0xffff) as i32;
        if [1, 2, 359].contains(&cmd) {
            COMMANDS.with_borrow_mut(|commands| commands.push(cmd));
        }
    }
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(observe), id);
    }
    DefSubclassProc(h, message, wp, lp)
}

unsafe fn exercise(h: HWND) {
    let action = ACTION.get();
    let host = HOST.with_borrow(|host| host.clone().unwrap());
    assert!(host.modals.export_open() && !host.modals.blocked());
    let mut selected = None;
    crate::desktop::global_capture::dispatch_primary_for_test(OWNER.get(), &host, |cmd| {
        selected = Some(cmd);
    });
    assert_eq!(selected, Some(crate::desktop::capture_input::DEFAULT));
    assert!(!host.modals.has_active_popup());
    // The dialog manager assigns the first tab stop after WM_INITDIALOG returns.
    assert_eq!(
        GetFocus(),
        GetDlgItem(Some(h), 359).unwrap(),
        "initial export focus"
    );
    assert!(SetWindowSubclass(h, Some(observe), 1, 0).as_bool());
    assert_eq!(read_field(h, 108), "Otter_fixture.png");
    if action == 1 {
        if LIGHT.get() {
            modal_bitmap_fixture::print_with_surface(
                h,
                "export-light",
                neuro_mini_ui::theme::Graphite::Light.colors().panel,
            );
        } else {
            modal_bitmap_fixture::print(h, "export-default");
        }
        // Reject the wrong suffix, retaining both the modal and the typed value.
        label(h, 108, "lake.jpg").unwrap();
        SendDlgItemMessageW(h, 1, BM_CLICK, WPARAM(0), LPARAM(0));
        assert_eq!(read_field(h, 108), "lake.jpg");
        assert_eq!(
            read_field(h, 201),
            crate::ui_text::text("export-extension-mismatch")
        );
        assert_eq!(COMMANDS.take(), [1]);
        if !LIGHT.get() {
            modal_bitmap_fixture::print(h, "export-error");
        }
    }
    label(h, 108, "lake.png").unwrap();
    let button = GetDlgItem(Some(h), action).unwrap();
    assert!(IsWindowVisible(button).as_bool());
    SendMessageW(button, BM_CLICK, None, None);
}

unsafe extern "system" fn find(h: HWND, out: LPARAM) -> windows::core::BOOL {
    if IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).ok() == Some(OWNER.get()) {
        *(out.0 as *mut HWND) = h;
        return false.into();
    }
    true.into()
}

// The timer runs inside DialogBox on this private thread; never unwind through Win32.
unsafe extern "system" fn drive(_: HWND, _: u32, timer: usize, _: u32) {
    let mut h = HWND::default();
    let _ = EnumThreadWindows(
        GetCurrentThreadId(),
        Some(find),
        LPARAM(std::ptr::addr_of_mut!(h) as isize),
    );
    let expired = START.get().is_some_and(|t| t.elapsed().as_secs() >= 5);
    if h.is_invalid() {
        if expired {
            let _ = KillTimer(None, timer);
            FAILURE.replace(Some(Box::new("no owned export dialog")));
            PostQuitMessage(1);
        }
        return;
    }
    if let Err(error) = std::panic::catch_unwind(|| {
        // Capture a settled preview rather than a timing-dependent placeholder.
        assert!(!expired, "export preview did not settle");
        if read_field(h, layout::STATUS_LABEL_ID) == crate::ui_text::text("export-size-pending") {
            return;
        }
        assert!(
            !DRIVEN.replace(true),
            "footer action did not dismiss the dialog"
        );
        exercise(h);
    }) {
        let _ = KillTimer(None, timer);
        FAILURE.replace(Some(error));
        window::close(h);
    }
}

unsafe fn replay(action: i32, light: bool) {
    let owner = Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("fixture"),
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
    let source = Source {
        image: Image {
            width: 8,
            height: 8,
            pixels: vec![255; 8 * 8 * 4].into(),
        },
        editor: crate::editor::Editor::default(),
        style: Default::default(),
        opacity: 1.0,
    };
    let dir = std::env::temp_dir().join(format!("otter-footer-{}-{action}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    struct EmptyDir(PathBuf);
    impl Drop for EmptyDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    let _dir = EmptyDir(dir.clone());
    let pref = preference::Preference::load(None).unwrap();
    ACTION.set(action);
    LIGHT.set(light);
    let profile = crate::desktop::application::appearance::Shared::default();
    let mut doc = crate::app_settings_document::Document::default();
    if light {
        doc.set_ui_theme(neuro_mini_ui::theme::Preference::Light)
            .unwrap();
    }
    profile.install_startup_tool_profiles(&doc);
    DRIVEN.set(false);
    let host = std::rc::Rc::new(crate::desktop::State::new(None, false).unwrap());
    host.modals.register(&host.file_dialog);
    crate::desktop::global_capture::update(&host, true, |_, _| Ok(())).unwrap();
    HOST.replace(Some(host.clone()));
    OWNER.set(owner.0);
    START.set(Some(std::time::Instant::now()));
    let timer = SetTimer(None, 0, 10, Some(drive));
    assert_ne!(timer, 0);
    let result = choose_remembered(
        owner.0,
        source,
        "Otter_fixture".into(),
        dir.clone(),
        &pref,
        &|| None,
        None,
        Some(&profile),
        Some(&host),
    );
    HOST.replace(None);
    crate::desktop::global_capture::update(&host, false, |_, _| Ok(())).unwrap();
    assert!(!host.modals.export_open());
    let _ = KillTimer(None, timer);
    LAST_DIR.with_borrow_mut(|slot| *slot = None);
    if let Some(error) = FAILURE.take() {
        std::panic::resume_unwind(error);
    }
    let picked = result.unwrap();
    assert_eq!(COMMANDS.take(), [action]);
    assert_eq!(picked.is_some(), action == 1);
    if let Some(choice) = picked {
        assert_eq!(choice.path, dir.join("lake.png"));
        assert_eq!(choice.format, Format::Png);
        let png = choice.draft.encode(&false.into()).unwrap();
        let decoded = crate::desktop::export::decode_png(png.to_vec());
        assert_eq!((decoded.width, decoded.height), (8, 8));
        assert_eq!(&decoded.pixels[..], &[255; 8 * 8 * 4]);
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    eprintln!(
        "export focus=359 command={action} count=1 choice={} writes=0",
        u8::from(action == 1)
    );
}

#[test]
fn export_footer_returns_one_choice_only_on_valid_confirmation() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        for light in [false, true] {
            for action in [1, 2, 359] {
                replay(action, light);
            }
        }
    });
}
