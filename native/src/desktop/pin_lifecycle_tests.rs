//! Owner-level assertions are strict; process counters include Windows' shared pools.
use super::*;
use crate::{editor::Tool, viewport::Point as ImagePoint};
use std::time::{Duration, Instant};
use windows::Win32::System::{Diagnostics::ToolHelp::*, Threading::*};

#[path = "pin_repaint_measurements.rs"]
mod repaint;

#[derive(Debug)]
struct Sample {
    gdi: u32,
    user: u32,
    windows: usize,
    threads: usize,
    private: usize,
}

// PROCESS_MEMORY_COUNTERS_EX: two DWORDs followed by the nine SIZE_T counters.
#[derive(Default)]
#[repr(C)]
struct Memory {
    cb: u32,
    faults: u32,
    working_sets_and_quotas: [usize; 6],
    pagefile: usize,
    peak_commit: usize,
    private: usize,
}

unsafe fn memory() -> Memory {
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(process: HANDLE, counters: *mut Memory, cb: u32) -> i32;
    }
    let cb = std::mem::size_of::<Memory>() as u32;
    let mut counters = Memory {
        cb,
        ..Default::default()
    };
    assert_ne!(
        GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, cb),
        0
    );
    counters
}

unsafe fn sample() -> Sample {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    unsafe extern "system" fn count(_: HWND, param: LPARAM) -> windows::core::BOOL {
        *(param.0 as *mut usize) += 1;
        true.into()
    }
    let snapshot =
        OwnedHandle::from_raw_handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap().0);
    let raw = HANDLE(snapshot.as_raw_handle());
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    Thread32First(raw, &mut entry).unwrap();
    let mut threads = 0;
    let mut windows = 0usize;
    loop {
        if entry.th32OwnerProcessID == std::process::id() {
            threads += 1;
            // EnumThreadWindows returns false also for threads with no non-child windows.
            let _ = EnumThreadWindows(
                entry.th32ThreadID,
                Some(count),
                LPARAM((&mut windows as *mut usize) as isize),
            );
        }
        if let Err(error) = Thread32Next(raw, &mut entry) {
            assert_eq!(error.code(), ERROR_NO_MORE_FILES.to_hresult());
            break;
        }
    }
    Sample {
        gdi: GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS),
        user: GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS),
        windows,
        threads,
        private: memory().private,
    }
}

unsafe fn cycle(app: &mut Application) {
    let image = desktop::image::Image {
        width: 128,
        height: 96,
        pixels: [31, 77, 95, 255].repeat(128 * 96).into(),
    };
    let pixels = image.pixels.downgrade();
    let state = State::new(Some(image), true).unwrap();
    state.canvas.borrow_mut().software_renderer = true;
    app.add_state(state, false).unwrap();
    let doc = &app.documents[1];
    let (host, panel, unit) = (doc.window.0, doc.panel.0, doc.state.unit_id.clone());
    doc.show_content(SW_SHOWNOACTIVATE);
    app.sync_workspace_chrome(true);
    {
        let mut c = app.documents[1].state.canvas.borrow_mut();
        assert!(c.pinned && c.editor.elements().is_empty());
        c.viewport.scale = 1.;
        c.viewport.origin = ImagePoint::default();
        c.select_tool(Tool::Rectangle);
        let end = ImagePoint { x: 45., y: 60. };
        assert!(c.pointer_down(ImagePoint { x: 10., y: 12. }));
        c.pointer_move(end);
        assert!(c.pointer_up(end));
        assert_eq!(c.editor.elements().len(), 1);
        assert!(c.editor.undo() && c.editor.elements().is_empty());
        assert!(c.editor.redo());
        assert_eq!(c.editor.elements().len(), 1);
    }
    SendMessageW(host, WM_PAINT, None, None);
    assert!(app.documents[1].state.error.borrow().is_none());
    SendMessageW(host, WM_CLOSE, None, None);
    app.collect_closed();
    app.sync_workspace_chrome(true);
    assert_eq!(app.documents.len(), 1);
    assert!(!app.workspace.contains(&unit));
    assert!(!IsWindow(Some(host)).as_bool() && !IsWindow(Some(panel)).as_bool());
    assert!(
        pixels.upgrade().is_none(),
        "closed pin retained source storage"
    );
    assert!(app.error.is_none());
}

unsafe fn settled(app: &mut Application, cycles: usize) -> Sample {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.collect_closed();
        if app.retired_edits.deadline().is_none() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "retired worker after cycle {cycles}"
        );
        std::thread::yield_now();
    }
    let result = sample();
    println!("pin-lifecycle cycles={cycles} {result:?}");
    result
}

fn run(step: usize, batches: usize) {
    desktop::workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = app();
        // Five creations do not warm the native heap and worker pools: on the
        // measured host they expanded through the first 250 cycles. Exercise the
        // same strict per-owner checks during warm-up, then sample 500 more.
        let warmup = if batches >= 5 { 250 } else { 5 };
        for _ in 0..warmup {
            cycle(&mut app);
        }
        println!("pin-lifecycle warmup={warmup}");
        let mut history = vec![settled(&mut app, 0)];
        for batch in 1..=batches {
            for _ in 0..step {
                cycle(&mut app);
            }
            let now = settled(&mut app, batch * step);
            let warm = &history[0];
            assert_eq!(now.windows, warm.windows);
            assert!(
                now.gdi <= warm.gdi && now.user <= warm.user,
                "handle growth: {warm:?} -> {now:?}"
            );
            history.push(now);
        }
        if batches >= 5 {
            for range in history.windows(6) {
                assert!(
                    !range.windows(2).all(|w| w[1].threads > w[0].threads),
                    "thread growth: {range:?}"
                );
                assert!(
                    !range.windows(2).all(|w| w[1].private > w[0].private),
                    "private commit growth: {range:?}"
                );
            }
        }
        app.shutdown();
    });
}

#[test]
fn pin_annotation_history_and_close_return_to_warm_owners() {
    run(2, 2);
}

#[test]
#[ignore = "500 native pin lifecycles in a dedicated process"]
fn isolated_500_pin_lifecycles() {
    run(50, 10);
}
