//! Real consent controls and worker admission, with no network or clipboard publication.
use super::*;
use crate::desktop::{
    image::Image, pin_egress_dialog_proc::USER, pin_egress_dialog_state::Header,
    strip_theme::modeless, workspace_window_fixture,
};
use otter_core::mcp_context_policy::ContextLeaseTtl;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Once,
    },
    time::{Duration, Instant},
};
use windows::core::w;
use windows::Win32::Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

struct Controls {
    hwnd: HWND,
    _header: Box<Header>,
}
unsafe extern "system" fn control_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, message, wp, lp)
}
impl Controls {
    unsafe fn new() -> Self {
        static REGISTER: Once = Once::new();
        let instance = HINSTANCE::from(GetModuleHandleW(None).unwrap());
        REGISTER.call_once(|| {
            assert_ne!(
                RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: w!("Otter.McpConsent.Test"),
                    lpfnWndProc: Some(control_proc),
                    cbWndExtra: (3 * size_of::<isize>()) as i32,
                    ..Default::default()
                }),
                0
            );
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("Otter.McpConsent.Test"),
            w!(""),
            WS_POPUP,
            0,
            0,
            400,
            300,
            None,
            None,
            Some(instance),
            None,
        )
        .unwrap();
        let shared = [
            ui::Item::button(ui::ACCEPT, [0; 4], "Confirm"),
            ui::Item::label(ui::STATUS, [0; 4], ""),
        ];
        let specific = options::layout();
        let header = Box::new(Header::from_items(&shared, &specific));
        let controls = Self {
            hwnd,
            _header: header,
        };
        SetWindowLongPtrW(hwnd, USER, &*controls._header as *const Header as isize);
        for item in shared.iter().chain(&specific) {
            let (class, style) = match item.kind {
                ui::Kind::Combo => (w!("COMBOBOX"), CBS_DROPDOWNLIST as u32),
                ui::Kind::Edit => (w!("EDIT"), ES_AUTOHSCROLL as u32),
                ui::Kind::Static => (w!("STATIC"), 0),
                _ => (w!("BUTTON"), BS_PUSHBUTTON as u32),
            };
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                w!(""),
                WINDOW_STYLE(WS_CHILD.0 | style),
                0,
                0,
                80,
                20,
                Some(hwnd),
                Some(HMENU(item.id as usize as _)),
                Some(instance),
                None,
            )
            .unwrap();
        }
        controls
    }

    unsafe fn assert_enabled(&self, enabled: bool) {
        for id in [ui::ACCEPT, options::NODE, 126, 127, 128, 122, 123] {
            assert_eq!(
                IsWindowEnabled(GetDlgItem(Some(self.hwnd), id.into()).unwrap()).as_bool(),
                enabled,
                "control {id}"
            );
        }
    }
}
impl Drop for Controls {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, USER, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn finish(job: &mut Job<Result<Work>>) -> Result<Work> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(done) = job.poll() {
            return done.expect("MCP fixture worker panicked");
        }
        assert!(Instant::now() < deadline, "MCP fixture worker timed out");
        std::thread::yield_now();
    }
}

fn prepared(hwnd: HWND, slot: Slot<Result<Work>>) -> Panel<'static> {
    let target = Arc::new(Target::Remote(crate::loom_remote_connection::Document {
        schema_version: 1,
        origin: "https://fixture.invalid".into(),
        loom_id: "fixture-node".into(),
        certificate_pem: "fixture certificate never used".into(),
        device_id: Some("fixture-device".into()),
    }));
    Panel {
        owner: hwnd,
        slot,
        current: &|_| true,
        profile: PathBuf::from("C:/unused-mcp-fixture"),
        draft: Some(Draft {
            frame: Frozen {
                png: vec![13, 37, 80].into(),
                digest: "fixture-digest".into(),
                dimensions: [1, 1],
                preview: Image {
                    width: 1,
                    height: 1,
                    pixels: vec![255; 4].into(),
                },
            },
            targets: vec![target],
        }),
        ocr: Some(Zeroizing::new("confirmed OCR".into())),
        cancel: Arc::new(Cancel::new()),
        job: None,
        attempted: false,
        sequence: 0,
    }
}

#[test]
fn cancelling_ready_mcp_dialog_never_admits_an_upload() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let panel = prepared(HWND::default(), Slot::default());
        ui::fixture::push_pair(&panel.draft.as_ref().unwrap().targets);
    });
    use std::cell::Cell;
    struct CancelReady<'a> {
        panel: Panel<'static>,
        dialog: &'a Cell<HWND>,
        ready: &'a Cell<bool>,
        submitted: &'a Cell<bool>,
    }
    impl ui::Panel for CancelReady<'_> {
        unsafe fn init(&mut self, hwnd: HWND) {
            self.dialog.set(hwnd);
            self.panel.init(hwnd);
            let draft = self.panel.draft.as_ref().unwrap();
            options::ready(hwnd, &draft.targets, &draft.frame.digest);
            self.panel.selected(hwnd);
            self.ready.set(
                modeless::tracks(hwnd)
                    && GetDlgItem(Some(hwnd), ui::ACCEPT.into())
                        .is_ok_and(|button| IsWindowEnabled(button).as_bool()),
            );
            if PostMessageW(
                Some(hwnd),
                WM_COMMAND,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            )
            .is_err()
            {
                let _ = EndDialog(hwnd, -1);
            }
        }
        unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
            if id == ui::ACCEPT {
                self.submitted.set(true);
            } else {
                self.panel.command(hwnd, id, code);
            }
        }
        unsafe fn tick(&mut self, hwnd: HWND) {
            self.panel.tick(hwnd);
        }
        unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
            self.panel.draw(item);
        }
    }
    // A modal input thread can still be busy when switching desktops. Check
    // our HWNDs before thread exit, then join before closing its desktop.
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let controls = Controls::new();
        let slot = Slot::default();
        let dialog = Cell::new(HWND::default());
        let ready = Cell::new(false);
        let submitted = Cell::new(false);
        let panel = prepared(controls.hwnd, slot.clone());
        let cancel = panel.cancel.clone();
        ui::show(
            controls.hwnd,
            CancelReady {
                panel,
                dialog: &dialog,
                ready: &ready,
                submitted: &submitted,
            },
            tr("pin-mcp-title"),
            tr("pin-mcp-confirm"),
            &options::layout(),
        )
        .unwrap();
        assert!(ready.get() && !submitted.get());
        assert!(slot.is_idle() && cancel.is_stopped());
        let hwnd = dialog.get();
        assert_ne!(hwnd, HWND::default());
        assert!(!modeless::tracks(hwnd) && !IsWindow(Some(hwnd)).as_bool());
        let owner = controls.hwnd;
        drop(controls);
        assert!(!IsWindow(Some(owner)).as_bool());
    });
}

#[test]
fn mcp_start_failure_preserves_consent_and_explicit_retry_sends_only_once() {
    workspace_window_fixture::with_private_desktop(|| unsafe {
        let controls = Controls::new();
        let hwnd = controls.hwnd;
        let slot = Slot::default();
        let (release, gate) = mpsc::channel();
        let mut occupied = slot
            .start("test-mcp-busy", None, move |_| {
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(Work::Posted(String::new()))
            })
            .unwrap()
            .unwrap();
        let mut panel = prepared(hwnd, slot);
        let target = panel.draft.as_ref().unwrap().targets[0].clone();
        options::init(hwnd, true);
        options::ready(
            hwnd,
            &panel.draft.as_ref().unwrap().targets,
            "fixture-digest",
        );
        panel.selected(hwnd);
        ui::set_segment(hwnd, 121, 2);
        ui::set_checked(hwnd, 122, true);
        ui::value(hwnd, 123, "keep this note");
        controls.assert_enabled(true);
        assert!(panel
            .submit_using(hwnd, |_, _, _, _| panic!("unadmitted worker sent"))
            .is_err());
        assert!(!panel.attempted && panel.job.is_none());
        let draft = panel.draft.as_ref().unwrap();
        assert_eq!(draft.targets.len(), 1);
        assert!(Arc::ptr_eq(&draft.targets[0], &target));
        assert_eq!(
            panel.ocr.as_deref().map(String::as_str),
            Some("confirmed OCR")
        );
        let (lease, note, include) = options::confirm(hwnd);
        assert_eq!(lease, ContextLeaseTtl::Hour1);
        assert_eq!(note.as_str(), "keep this note");
        assert!(include);
        controls.assert_enabled(true);

        release.send(()).unwrap();
        assert!(finish(&mut occupied).is_ok());
        let sent = Arc::new(AtomicUsize::new(0));
        let count = sent.clone();
        panel
            .submit_using(hwnd, move |actual, push, _, _| {
                assert!(Arc::ptr_eq(&actual, &target));
                assert_eq!(&*push.png, &[13, 37, 80]);
                assert_eq!(push.note.as_str(), "keep this note");
                assert_eq!(push.lease, ContextLeaseTtl::Hour1);
                assert_eq!(
                    push.ocr.as_deref().map(String::as_str),
                    Some("confirmed OCR")
                );
                count.fetch_add(1, Ordering::AcqRel);
                Err(E_FAIL.into()) // An admitted send failure must not permit another POST.
            })
            .unwrap();
        assert!(panel.attempted && panel.ocr.is_none());
        controls.assert_enabled(false);
        assert!(finish(panel.job.as_mut().unwrap()).is_err());
        panel.job.take();
        panel
            .submit_using(hwnd, |_, _, _, _| {
                panic!("duplicate POST after send failure")
            })
            .unwrap();
        assert_eq!(sent.load(Ordering::Acquire), 1);
    });
}
