//! Actual product EXE under the production Job/pipe policy, with only owned offscreen windows.
#![cfg(windows)]
use otter_runtime::{live_browser_scroll, live_source_uia, live_source_uia_test_window::Window};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*},
};

fn product() -> crate::native_product::Product {
    crate::native_product::Product::resolve(Path::new(env!("CARGO_BIN_EXE_otter-native")))
        .expect("resolve exact Live worker product")
}

fn pump_until<T>(worker: thread::JoinHandle<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(6);
    while !worker.is_finished() {
        assert!(Instant::now() < deadline, "Live worker fixture deadline");
        Window::pump();
        // Wake on provider messages; Sleep(1) can add a scheduler quantum
        // per COM call which a normal GetMessage event loop does not incur.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
        }
    }
    worker.join().unwrap()
}

#[test]
fn product_capture_geometry_worker_resolves_owned_control_and_rejects_password() {
    use otter_runtime::{
        capture_hover_session::{Session, REFINEMENT_LIMIT},
        capture_uia_probe::{physical_pixels_for_test, Request},
    };
    let product = product();
    let _physical = physical_pixels_for_test();
    let window = Window::new();
    let rect = |id| unsafe {
        let mut r = RECT::default();
        GetWindowRect(GetDlgItem(Some(window.hwnd), id).unwrap(), &mut r).unwrap();
        [r.left, r.top, r.right, r.bottom]
    };
    let input = rect(101);
    let password = rect(102);
    // Both items belong to the same LISTBOX HWND; HWND-only hit testing
    // cannot distinguish them. Ask the owner for their actual pixel bounds.
    let (parent, rows) = unsafe {
        let list = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("LISTBOX"),
            None,
            WS_CHILD | WS_VISIBLE,
            8,
            72,
            200,
            72,
            Some(window.hwnd),
            None,
            None,
            None,
        )
        .unwrap();
        let mut bounds = RECT::default();
        GetWindowRect(list, &mut bounds).unwrap();
        let rows = [w!("Synthetic A"), w!("Synthetic B")].map(|label| {
            let index = SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(label.as_ptr() as _)));
            assert!(index.0 >= 0);
            let mut r = RECT::default();
            assert_ne!(
                SendMessageW(
                    list,
                    LB_GETITEMRECT,
                    Some(WPARAM(index.0 as usize)),
                    Some(LPARAM((&mut r as *mut RECT) as isize))
                )
                .0,
                -1
            );
            [
                bounds.left + r.left,
                bounds.top + r.top,
                bounds.left + r.right,
                bounds.top + r.bottom,
            ]
        });
        ([bounds.left, bounds.top, bounds.right, bounds.bottom], rows)
    };
    let root = window.hwnd.0 as usize;
    pump_until(thread::spawn(move || {
        for _ in 0..3 {
            let until = Instant::now() + Duration::from_secs(2);
            let mut session = loop {
                if let Some(s) = Session::start_product_for_test(product.path().into()) {
                    break s;
                }
                assert!(Instant::now() < until, "prior Job did not retire");
                thread::yield_now();
            };
            let mut sample = |label: &str, r: [i32; 4]| {
                let req = Request {
                    hwnd: root,
                    pid: std::process::id(),
                    point: [r[0] + 4, r[1] + 4],
                };
                let ready = Instant::now() + Duration::from_secs(2);
                while !session.request(req, Instant::now()) {
                    assert!(Instant::now() < ready, "packaged worker not ready");
                    thread::yield_now();
                }
                let start = Instant::now();
                loop {
                    if let Some(result) = session.poll() {
                        eprintln!("{label}: {:?}", start.elapsed());
                        break result;
                    }
                    assert!(
                        start.elapsed() < REFINEMENT_LIMIT,
                        "{label}: background deadline"
                    );
                    thread::yield_now();
                }
            };
            assert!(
                sample("edit", input).contains(&input),
                "first hover must not need a warm-up scan"
            );
            assert!(
                sample("password", password).is_empty(),
                "password geometry denied"
            );
            for (i, row) in rows.iter().enumerate() {
                let chain = sample(if i == 0 { "row A" } else { "row B" }, *row);
                assert!(
                    chain.contains(row),
                    "missing logical row {i}: {chain:?} vs {row:?}"
                );
                assert!(!chain.contains(&rows[1 - i]));
                let mut tree = otter_core::rect_hierarchy::Hierarchy::new(
                    parent,
                    [row[0] + 4, row[1] + 4],
                    &chain,
                )
                .unwrap();
                assert_eq!(tree.selected(), *row);
                assert_eq!(tree.wheel(120), parent);
                assert_eq!(tree.wheel(-120), *row);
            }
        }
    }));
}

#[test]
fn product_observation_worker_reads_owned_edit_without_password() {
    let product = product();
    let window = Window::new();
    let target = otter_runtime::live_window_target::Target::bind(window.hwnd).unwrap();
    let samples = pump_until(thread::spawn(move || {
        let mut worker =
            live_source_uia::process::Worker::start_product_for_test(target, product.path())
                .expect("product observation worker startup");
        worker.scan(&|| false).expect("product observation scan")
    }));
    let edits: Vec<_> = samples
        .iter()
        .filter(|sample| sample.locator.control_type == "Edit")
        .collect();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].value.as_ref().unwrap()["value"]["text"],
        "value-seven"
    );
    assert!(!serde_json::to_string(&samples)
        .unwrap()
        .contains("password-secret"));
}

struct ChromiumWindow(HWND);
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
impl ChromiumWindow {
    fn new() -> Self {
        unsafe {
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("Chrome_WidgetWin_1");
            assert_ne!(
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance,
                    lpszClassName: class,
                    ..Default::default()
                }),
                0
            );
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                w!("Otter owned scroll fixture"),
                WS_POPUP,
                -20000,
                -20000,
                120,
                80,
                None,
                None,
                Some(instance),
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Self(hwnd)
        }
    }
}
impl Drop for ChromiumWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0).unwrap() };
    }
}

#[test]
fn product_browser_scroll_worker_completes_uia_handshake() {
    let product = product();
    let window = ChromiumWindow::new();
    let target = otter_runtime::live_window_target::Target::bind(window.0).unwrap();
    assert!(live_browser_scroll::eligible(&target));
    pump_until(thread::spawn(move || {
        // The ready reply follows identity checks and UIA initialization, not just process spawn.
        let _worker = live_browser_scroll::Worker::start_product_for_test(target, product.path())
            .expect("product Chromium scroll worker handshake");
    }));
}
