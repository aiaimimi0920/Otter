//! Manual M6 probes. Run each case in a fresh process, flat first. Real private
//! HWNDs and synchronous submissions, not physical input, scanout or GPU timing.
use super::{
    data, doc, encode, Destination, Directory, Editor, Layer, LayerStack, PreparedPinLayers,
    PreparedRestore,
};
use crate::{
    desktop::{
        application::chrome::tests::app,
        pin_window::{self, animation, preview, stationary},
        session_binding::Bound,
        session_job, workspace_window_fixture, Apartment, State,
    },
    editor::Tool,
    erase_layers::Layers,
    pixels::{Pixels, Storage},
};
use sha2::{Digest, Sha256};
use std::{
    sync::{atomic::AtomicBool, Weak},
    time::Instant,
};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::SystemServices::MK_CONTROL;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindow, SendMessageW, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, WM_CLOSE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
};

const SIZE: (u32, u32) = (3840, 2160);

use crate::desktop::pin_test_memory::memory;

// Deterministic opaque source and distinct full-resolution translucent planes.
// The flat case uses the ordinary inline PNG path, not a one-layer manifest.
fn source(count: usize) -> Editor {
    let pixels = |index: usize| -> Pixels {
        let alpha = if index == 0 { 255 } else { 128 };
        let row: Vec<u8> = (0..SIZE.0)
            .flat_map(|x| [index as u8 * 16, (x % 127) as u8, 92, alpha])
            .collect();
        row.repeat(SIZE.1 as usize).into()
    };
    if count == 1 {
        return Editor::with_layers(Layers {
            size: SIZE,
            base: pixels(0),
            annotations: None,
            annotation_size: None,
        })
        .unwrap();
    }
    let mut stack = LayerStack::from_base(SIZE, pixels(0), "base".into()).unwrap();
    for i in 1..count {
        stack.layers.push(Layer {
            id: i as u64 + 1,
            name: format!("plane-{i}"),
            pixels: pixels(i),
            size: SIZE,
            visible: true,
            locked: false,
            opacity: 255,
            offset: (0, 0),
        });
    }
    PreparedPinLayers::compose(Editor::default().document_stamp(), stack, || false)
        .unwrap()
        .into_new_document()
}

fn owners(editor: &Editor) -> Vec<Weak<Storage>> {
    let mut owners = vec![editor.layers().unwrap().base.downgrade()];
    if let Some(stack) = editor.pin_layers() {
        owners.extend(stack.layers.iter().map(|layer| layer.pixels.downgrade()));
    }
    owners
}

fn roundtrip(count: usize) -> State {
    let directory = Directory::new().unwrap();
    let path = directory.target();
    let store = (count > 1).then(|| directory.child(".otter-pin-layers").unwrap());
    let cancel = AtomicBool::new(false);
    let mut pin = doc("perf-4k");
    pin.pinned = true;
    (pin.frame.width, pin.frame.height) = SIZE;
    pin.editor = source(count);
    let original = owners(&pin.editor);
    let expected = Sha256::digest(&*pin.editor.layers().unwrap().base);
    let snapshot = data(vec![pin]);
    let start = Instant::now();
    let (candidate, batch) = encode(snapshot, &cancel);
    let disk = Destination::New(path.clone())
        .prepare(&candidate, batch, &cancel)
        .unwrap();
    assert!(disk.is_for(&candidate));
    disk.commit(&cancel).unwrap();
    let save_us = start.elapsed().as_micros();
    let manifest = candidate.bytes.len();
    drop(candidate);
    assert!(original.iter().all(|owner| owner.upgrade().is_none()));
    let resource_bytes: u64 = store
        .iter()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap())
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(
        resource_bytes,
        if count == 1 {
            0
        } else {
            (count as u64) * 3840 * 2160 * 4
        }
    );

    let start = Instant::now();
    let bytes =
        session_job::file::read_limited(&path, &cancel, crate::session_document::MAX_SESSION_BYTES)
            .unwrap();
    let prepared = PreparedRestore::prepare_at(bytes, None, None, &path, &cancel).unwrap();
    let mut restored = Bound::from_prepared(prepared, None)
        .into_parts_for(None, &cancel)
        .ok()
        .unwrap()
        .prepare_states(&cancel)
        .unwrap();
    let restore_us = start.elapsed().as_micros();
    assert_eq!(restored.state_count(), 1);
    let state = restored.states.pop().unwrap();
    {
        let c = state.canvas.borrow();
        let raster = c.editor.layers().unwrap();
        assert_eq!(raster.size, SIZE);
        assert_eq!(Sha256::digest(&*raster.base), expected);
        assert_eq!(
            c.editor.pin_layers().map(|s| s.layers.len()),
            (count > 1).then_some(count)
        );
    }
    println!("pin-layers-4k count={count} save_us={save_us} read_to_state_us={restore_us} json_bytes={manifest} resource_bytes={resource_bytes}");
    state
}

unsafe fn rect(hwnd: HWND) -> RECT {
    let mut result = RECT::default();
    GetWindowRect(hwnd, &mut result).unwrap();
    result
}

unsafe fn measure(hwnd: HWND, state: &State, count: usize) -> HWND {
    let initial = rect(hwnd);
    let (w, h) = (initial.right - initial.left, initial.bottom - initial.top);
    let dpi = GetDpiForWindow(hwnd);
    let stamp = state.canvas.borrow().editor.document_stamp();
    let mut drag = [0; 100];
    let mut zoom = [0; 100];
    let start = Instant::now();
    SendMessageW(hwnd, WM_ENTERSIZEMOVE, None, None);
    let begin_us = start.elapsed().as_micros();
    let proxy = preview::handle(state).expect("missing movement preview");
    let bounds = rect(proxy);
    for (i, time) in drag.iter_mut().enumerate() {
        let dx = if i % 2 == 0 { 8 } else { 0 };
        let start = Instant::now();
        SetWindowPos(
            hwnd,
            None,
            initial.left + dx,
            initial.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        *time = start.elapsed().as_micros();
        assert_eq!(rect(hwnd).left, initial.left + dx);
        assert_eq!(rect(proxy).left, bounds.left + dx);
        assert!(preview::fresh(state) && state.error.borrow().is_none());
    }
    SendMessageW(hwnd, WM_EXITSIZEMOVE, None, None);
    preview::SUBMITS.take();
    for (i, time) in zoom.iter_mut().enumerate() {
        let delta: i16 = if i % 2 == 0 { -120 } else { 120 };
        let wp = WPARAM(((delta as u16 as usize) << 16) | MK_CONTROL.0 as usize);
        let scale = state.canvas.borrow().viewport.scale;
        // Call the production zoom handler without touching keyboard or cursor
        // state. The idle timer is drained after the burst, outside samples.
        let start = Instant::now();
        pin_window::wheel(hwnd, state, wp, LPARAM(140 | (140 << 16)));
        *time = start.elapsed().as_micros();
        assert_ne!(state.canvas.borrow().viewport.scale, scale);
        assert!(preview::fresh(state) && state.error.borrow().is_none());
    }
    let submits = preview::SUBMITS.take();
    assert!(submits >= 100);
    animation::settle(hwnd, state);
    assert!(stationary::active(state) && preview::fresh(state));
    assert!(state.error.borrow().is_none());
    assert!(stamp.matches(&state.canvas.borrow().editor));
    drag.sort_unstable();
    zoom.sort_unstable();
    println!("pin-layers-4k count={count} host={w}x{h} dpi={dpi} renderer=software samples=100 drag_begin_us={begin_us} move_p95_us={} wheel_submit_p95_us={} submits={submits}", drag[94], zoom[94]);
    preview::handle(state).expect("missing parked zoom preview")
}

fn run(count: usize) {
    workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let before = memory().private;
        let state = roundtrip(count);
        let pixels = owners(&state.canvas.borrow().editor);
        state.canvas.borrow_mut().software_renderer = true;
        app.add_state(state, false).unwrap();
        let doc = &app.documents[1];
        let (host, panel) = (doc.window.0, doc.panel.0);
        {
            let mut canvas = doc.state.canvas.borrow_mut();
            canvas.select_tool(Tool::Pan);
            canvas.viewport.origin = Default::default();
            canvas.viewport.scale = 96. / GetDpiForWindow(host) as f32;
        }
        SetWindowPos(
            host,
            None,
            100,
            100,
            SIZE.0 as i32,
            SIZE.1 as i32,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
        .unwrap();
        app.sync_workspace_chrome(true);
        let proxy = measure(host, &app.documents[1].state, count);
        assert!([host, panel, proxy]
            .iter()
            .all(|hwnd| IsWindow(Some(*hwnd)).as_bool()));
        let active = memory().private;
        SendMessageW(host, WM_CLOSE, None, None);
        app.collect_closed();
        app.sync_workspace_chrome(true);
        assert_eq!(app.documents.len(), 1);
        assert!(app.error.is_none());
        assert!([host, panel, proxy]
            .iter()
            .all(|hwnd| !IsWindow(Some(*hwnd)).as_bool()));
        assert!(pixels.iter().all(|owner| owner.upgrade().is_none()));
        let after = memory();
        println!("pin-layers-4k count={count} before_private={before} active_private={active} closed_private={} process_peak_ws={} process_peak_commit={} freed_pixel_owners={} closed_hwnds=3", after.private, after.peak_ws, after.peak_commit, pixels.len());
        app.shutdown();
    });
}

#[test]
#[ignore = "M6: private desktop 4K flat baseline, run in a fresh process"]
fn pin_layers_4k_1_flat() {
    run(1);
}

#[test]
#[ignore = "M6: private desktop 4K three layers, run in a fresh process"]
fn pin_layers_4k_3_layers() {
    run(3);
}

#[test]
#[ignore = "M6: private desktop 4K six layers, run in a fresh process"]
fn pin_layers_4k_6_layers() {
    run(6);
}
