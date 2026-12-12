//! Run a staged copy in each package directory; the source is always this test's child.
use super::*;
use crate::{
    live_input::{Controller, Event},
    live_window_target::{
        input_backend::{Backend, Error as InputError},
        recovery::popup_layer::fixture::Fixture,
    },
};
use std::{
    cell::Cell,
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use windows::core::w;

thread_local! {
    static EDGES: Cell<(u32, u32, u32)> = const { Cell::new((0,0,0)) };
}

unsafe extern "system" fn record(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    EDGES.with(|edges| {
        let (mut down, mut up, mut moves) = edges.get();
        match msg {
            WM_KEYDOWN if wp.0 == 65 => down += 1,
            WM_KEYUP if wp.0 == 65 => up += 1,
            WM_MOUSEMOVE => moves += 1,
            _ => {}
        }
        edges.set((down, up, moves));
    });
    DefWindowProcW(hwnd, msg, wp, lp)
}

#[test]
#[ignore = "owned off-screen source child of the package matrix"]
fn owned_window_child() {
    let matched = std::env::var("OTTER_HOOK_CASE").unwrap() == "matched";
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Otter package test"),
            WS_POPUP,
            -24000,
            -24000,
            160,
            90,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, record as *const () as isize);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        println!("owned_window={}", hwnd.0 as usize);
        std::io::stdout().flush().unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut msg = MSG::default();
        while IsWindow(Some(hwnd)).as_bool() {
            assert!(Instant::now() < deadline, "parent deadline");
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let (down, up, moves) = EDGES.with(Cell::get);
        assert_eq!((down, up), (1, 1), "held input not released exactly once");
        assert_eq!(moves > 0, matched, "motion crossed component gate");
    }
}

struct Source(Child);
impl Drop for Source {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "requires a staged Live package and the interactive desktop"]
fn cross_process_window_package_and_input_release() {
    let expected = match std::env::var("OTTER_HOOK_CASE").unwrap().as_str() {
        "matched" => None,
        "missing" => Some(Component::Missing),
        "damaged" => Some(Component::Unreadable),
        "old" => Some(Component::Mismatch),
        _ => panic!("invalid fixture case"),
    };
    let mut child = Source(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "live_native_hooks::package_tests::owned_window_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let raw: usize = BufReader::new(child.0.stdout.as_mut().unwrap())
        .lines()
        .take(8)
        .find_map(|line| line.unwrap().split_once("owned_window=")?.1.parse().ok())
        .unwrap();
    let target = Target::bind(HWND(raw as *mut _)).unwrap();
    assert_eq!(target.process_id(), child.0.id());
    let fixture = Fixture::new();
    let backend = Backend::new_local(target.clone(), None)
        .unwrap()
        .with_hover(Some(fixture.owner.identity().capture_control().unwrap()));
    let mut control = Controller::new(backend);
    control.enable().unwrap();
    control
        .dispatch(
            1,
            Event::Key {
                code: 65,
                down: true,
            },
        )
        .unwrap();
    let motion = control.dispatch(2, Event::Move { point: [0.5, 0.5] });
    if let Some(reason) = expected {
        assert!(
            matches!(motion, Err(crate::live_input::Error::Backend(InputError::HookPackage(actual))) if actual == reason),
            "{motion:?}"
        );
    } else {
        motion.unwrap();
    }
    assert_eq!(control.cancel().failed, 0);
    drop(control);
    for kind in [Kind::Hover, Kind::Layer] {
        match Hooks::install(&target, kind) {
            Ok(mut hooks) => {
                assert!(expected.is_none());
                hooks.detach().unwrap();
                assert!(hooks.closed());
            }
            Err(error) => assert_eq!(Some(Component::classify(&error).unwrap()), expected),
        }
    }
    unsafe {
        assert!(GetModuleHandleW(w!("otter_live_hover_hook.dll")).is_err());
        target.validate().unwrap();
        PostMessageW(Some(target.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
    }
    assert!(
        child.0.wait().unwrap().success(),
        "source rejected input trace"
    );
}
