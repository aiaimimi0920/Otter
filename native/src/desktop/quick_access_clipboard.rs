//! Opt-in Windows clipboard listener. UI messages signal the latest sequence only;
//! delayed rendering and decoding never hold the UI thread or the dock borrow.
use super::{admission, Image, Payload, State};
use crate::desktop::{
    clipboard_dib,
    paste_input::{self, text},
};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    cell::{Cell, RefCell},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc,
    },
    time::Duration,
};
use windows::core::w;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::DataExchange::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowThreadProcessId, PostMessageW, WM_NULL,
};

const LIMIT: usize = 64 * 1024 * 1024;
thread_local! {
    static WATCH: RefCell<Option<Watcher>> = const { RefCell::new(None) };
    static FAILED: Cell<HWND> = Cell::default();
}

struct Watcher {
    owner: HWND,
    latest: Arc<AtomicU32>,
    wake: SyncSender<()>,
    ready: Receiver<Payload>,
    worker: JoinHandle<()>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.latest.store(0, Ordering::Release);
        unsafe {
            let _ = RemoveClipboardFormatListener(self.owner);
        }
        // Dropping both channel ends releases the worker, even when sending a
        // completed snapshot. Never join a delayed-render provider on the UI.
    }
}

pub(in crate::desktop) fn stop() {
    FAILED.set(HWND::default());
    drop(WATCH.take());
}

pub(in crate::desktop) fn detached(hwnd: HWND) {
    if FAILED.get() == hwnd || WATCH.with_borrow(|w| w.as_ref().is_some_and(|w| w.owner == hwnd)) {
        stop();
    }
}

pub(in crate::desktop) unsafe fn changed(hwnd: HWND) {
    notify(hwnd, GetClipboardSequenceNumber());
}

fn notify(hwnd: HWND, seq: u32) {
    WATCH.with_borrow(|watch| {
        if let Some(w) = watch.as_ref().filter(|w| w.owner == hwnd) {
            if seq != 0 && w.latest.swap(seq, Ordering::AcqRel) != seq {
                let _ = w.wake.try_send(());
            }
        }
    });
}

pub(in crate::desktop) unsafe fn poll(hwnd: HWND, state: &State) {
    if !state.quick_access_prefs.get().collect_clipboard
        || state.force_redaction()
        || state.session_end.paused()
    {
        stop();
        return;
    }
    // A registration error must not spawn a new worker for every mouse move.
    if FAILED.get() == hwnd {
        return;
    }
    if !WATCH.with_borrow(|w| {
        w.as_ref()
            .is_some_and(|w| w.owner == hwnd && !w.worker.is_finished())
    }) {
        stop();
        match start(hwnd, |seq, signal| {
            snapshot(seq, &|| signal.load(Ordering::Acquire) == 0)
        }) {
            Ok(w) => {
                WATCH.set(Some(w));
            }
            Err(error) => {
                FAILED.set(hwnd);
                eprintln!("native-qa-clipboard-listener: {error}");
            }
        }
    }
    let result = WATCH.with_borrow(|w| w.as_ref()?.ready.try_recv().ok());
    if let Some(payload) = result {
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        admission::clipboard(state, payload, cursor);
    }
}

unsafe fn start(
    owner: HWND,
    read: impl Fn(u32, &AtomicU32) -> Option<Payload> + Send + 'static,
) -> windows::core::Result<Watcher> {
    // Establish a baseline without reading any pre-existing clipboard contents.
    let latest = Arc::new(AtomicU32::new(GetClipboardSequenceNumber()));
    let signal = latest.clone();
    let (wake, requests) = sync_channel(1);
    let (send, ready) = sync_channel(1);
    let raw = owner.0 as isize;
    let worker = spawn_typed("otter-qa-clipboard", move || {
        let mut previous = 0;
        while requests.recv().is_ok() {
            let seq = signal.load(Ordering::Acquire);
            if seq == 0 {
                break;
            }
            if seq == previous {
                continue;
            }
            previous = seq;
            if let Some(payload) = read(seq, &signal) {
                if signal.load(Ordering::Acquire) == 0 || send.send(payload).is_err() {
                    break;
                }
                let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_NULL, WPARAM(0), LPARAM(0));
            }
        }
    })
    .map_err(|_| windows::core::Error::from(E_FAIL))?;
    AddClipboardFormatListener(owner)?;
    Ok(Watcher {
        owner,
        latest,
        wake,
        ready,
        worker,
    })
}

unsafe fn permitted() -> bool {
    if let Ok(owner) = GetClipboardOwner() {
        let mut pid = 0;
        GetWindowThreadProcessId(owner, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
    }
    // Respect application privacy markers before requesting any content.
    for name in [
        w!("ExcludeClipboardContentFromMonitorProcessing"),
        w!("Clipboard Viewer Ignore"),
    ] {
        let format = RegisterClipboardFormatW(name);
        if format == 0 || IsClipboardFormatAvailable(format).is_ok() {
            return false;
        }
    }
    let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
    history != 0
        && (IsClipboardFormatAvailable(history).is_err()
            || paste_input::copy_hglobal(history, 64)
                .is_some_and(|v| v.starts_with(&1u32.to_le_bytes())))
}

unsafe fn open(seq: u32, stopped: &impl Fn() -> bool) -> Option<paste_input::Clipboard> {
    for delay in [0, 5, 15, 35, 70] {
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        if stopped() || GetClipboardSequenceNumber() != seq {
            return None;
        }
        if OpenClipboard(None).is_ok() {
            let guard = paste_input::Clipboard;
            return (GetClipboardSequenceNumber() == seq && permitted()).then_some(guard);
        }
    }
    None
}

fn size_allowed(bytes: &[u8], png: bool) -> bool {
    if bytes.len() < 24 {
        return false;
    }
    let (w, h) = if png {
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
            return false;
        }
        (
            u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
            u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
        )
    } else {
        (
            u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
            i32::from_le_bytes(bytes[8..12].try_into().unwrap()).unsigned_abs(),
        )
    };
    (1..=16384).contains(&w) && (1..=16384).contains(&h) && w * h <= LIMIT as u32 / 4
}

fn decode(bytes: &[u8], png: bool, stopped: &impl Fn() -> bool) -> Option<Payload> {
    if stopped() || !size_allowed(bytes, png) {
        return None;
    }
    let image = if png {
        // WIC needs a COM apartment on this worker, not just on the UI thread.
        let _apartment = crate::desktop::Apartment::new().ok()?;
        Image::from_encoded_container(
            bytes,
            windows::Win32::Graphics::Imaging::GUID_ContainerFormatPng,
            stopped,
        )
    } else {
        clipboard_dib::decode_with_cancel(bytes, stopped)
    };
    image.ok().map(Payload::Image)
}

fn decode_text(units: &[u16]) -> Option<Payload> {
    // Validate against the text-pin contract, but keep original line endings on copy.
    text::normalize(units).ok()?;
    Some(Payload::Text(String::from_utf16(units).ok()?.into()))
}

unsafe fn snapshot(seq: u32, stopped: &impl Fn() -> bool) -> Option<Payload> {
    let png = RegisterClipboardFormatW(w!("PNG"));
    for format in [png, 17, 8, text::FORMAT] {
        if format == 0 || IsClipboardFormatAvailable(format).is_err() {
            continue;
        }
        let guard = open(seq, stopped)?;
        if format == text::FORMAT {
            let units = text::snapshot().ok()?;
            drop(guard);
            return decode_text(&units);
        }
        let bytes = paste_input::copy_hglobal(format, LIMIT + 4096);
        drop(guard);
        if let Some(payload) = bytes.and_then(|b| decode(&b, format == png, stopped)) {
            return Some(payload);
        }
    }
    None
}

#[test]
fn clipboard_listener_ignores_baseline_and_stops_on_disable() {
    use crate::desktop::{document_window::DocumentWindow, workspace_window_fixture as fixture};
    fixture::with_private_input_desktop(|| unsafe {
        let doc =
            DocumentWindow::create(fixture::register(), State::new(None, false).unwrap(), false)
                .unwrap();
        let hwnd = doc.window.0;
        // Exercise native registration and worker handoff, never real clipboard content.
        let watcher = start(hwnd, |seq, _| Some(Payload::Text(seq.to_string().into()))).unwrap();
        let baseline = watcher.latest.load(Ordering::Acquire);
        let next = baseline.wrapping_add(1).max(1);
        let latest = watcher.latest.clone();
        WATCH.set(Some(watcher));
        notify(hwnd, baseline);
        notify(HWND::default(), next);
        assert_eq!(latest.load(Ordering::Acquire), baseline);
        notify(hwnd, next);
        notify(hwnd, next);
        let payload = WATCH.with_borrow(|w| {
            w.as_ref()
                .unwrap()
                .ready
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
        });
        assert!(matches!(payload, Payload::Text(value) if value.as_ref() == next.to_string()));
        poll(hwnd, &doc.state);
        assert_eq!(latest.load(Ordering::Acquire), 0);
        assert!(WATCH.with_borrow(Option::is_none));
    });
}

#[test]
fn clipboard_decodes_bounded_dib_and_unicode_without_touching_system_data() {
    let png = include_bytes!("../../assets/branding/32x32.png");
    let decoded = decode(png, true, &|| false).expect("WIC decode on a fresh thread");
    let image = decoded.image().unwrap();
    assert_eq!((image.width, image.height), (32, 32));
    let mut dib = [0u8; 44];
    dib[0] = 40;
    dib[4] = 1;
    dib[8] = 1;
    dib[12] = 1;
    dib[14] = 24;
    dib[40..43].copy_from_slice(&[12, 34, 56]);
    let payload = decode(&dib, false, &|| false).unwrap();
    assert_eq!(&payload.image().unwrap().pixels[..], &[12, 34, 56, 255]);
    assert!(decode(&dib, false, &|| true).is_none());
    assert!(!size_allowed(&dib, true));
    dib[4..8].copy_from_slice(&16384u32.to_le_bytes());
    dib[8..12].copy_from_slice(&(-16384i32).to_le_bytes());
    assert!(!size_allowed(&dib, false));
    let sample = "🦦 测试\r\nhello";
    assert!(
        matches!(decode_text(&sample.encode_utf16().collect::<Vec<_>>()), Some(Payload::Text(s)) if s.as_ref() == sample)
    );
    assert!(decode_text(&[0xd800]).is_none());
    assert!(decode_text(&[32, 10]).is_none());
}
