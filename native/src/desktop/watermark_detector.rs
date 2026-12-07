//! Inputs and bounded worker for the Watermark Settings blind detector.
use crate::desktop::{clipboard, clipboard_dib, image::Image};
use crate::pixels::Pixels;
use crate::ui_text::text as tr;
use otter_core::invisible_watermark::{self, Detection};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*},
        UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
    },
};

const MAX_WEBP_BYTES: u64 = 64 * 1024 * 1024;
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn decode_any_image(path: &Path, stopped: &impl Fn() -> bool) -> Option<Image> {
    if let Ok(img) = Image::open_with_cancel(path, stopped) {
        return Some(img);
    }
    if stopped() {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_WEBP_BYTES {
        return None;
    }
    let bytes = read_webp_input(file, MAX_WEBP_BYTES)?;
    if stopped() {
        return None;
    }
    decode_webp_bytes(&bytes)
}

fn read_webp_input(input: impl Read, limit: u64) -> Option<Vec<u8>> {
    // The metadata check is only an early rejection. Bound the actual read
    // even if the opened file grows, and never decode a truncated prefix.
    let mut bytes = Vec::new();
    input
        .take(limit.checked_add(1)?)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn decode_webp_bytes(bytes: &[u8]) -> Option<Image> {
    let mut dec = image_webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = dec.dimensions();
    let count = crate::viewport::checked_image_bytes(w, h)?;
    let has_alpha = dec.has_alpha();
    let stride = if has_alpha { 4 } else { 3 };
    let buf_size = dec.output_buffer_size()?;
    if buf_size != count / 4 * stride {
        return None;
    }
    let lease = crate::pixels::reserve(count)?;
    let mut bgra = vec![0u8; count];
    dec.read_image(&mut bgra[..buf_size]).ok()?;
    if has_alpha {
        for pixel in bgra.chunks_exact_mut(4) {
            let a = u32::from(pixel[3]);
            pixel.swap(0, 2);
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * a + 127) / 255) as u8;
            }
        }
    } else {
        // Walk backwards so expanding an RGB pixel cannot clobber unread input.
        for index in (0..count / 4).rev() {
            let base = index * 3;
            let (r, g, b) = (bgra[base], bgra[base + 1], bgra[base + 2]);
            bgra[index * 4..index * 4 + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    Some(Image {
        width: w,
        height: h,
        pixels: crate::pixels::Pixels::from_reserved(bgra, lease),
    })
}

pub(in crate::desktop) unsafe fn pick_image_file(owner: HWND) -> Option<PathBuf> {
    let mut name = vec![0u16; 32768];
    let filter: Vec<u16> = format!(
        "{}\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.tif;*.tiff\0{}\0*.*\0\0",
        tr("file-filter-images"),
        tr("file-filter-all")
    )
    .encode_utf16()
    .collect();
    let mut opts = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut opts).as_bool() {
        return None;
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..len])))
}

pub(super) enum Input {
    File(PathBuf),
    Clipboard(u32),
}

impl Input {
    pub(super) unsafe fn clipboard() -> Self {
        Self::Clipboard(GetClipboardSequenceNumber())
    }
}

struct Active(&'static AtomicBool);
impl Active {
    fn acquire(gate: &'static AtomicBool) -> Option<Self> {
        gate.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(gate))
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(super) type Outcome = Result<Option<Detection>, &'static str>;

pub(super) struct Job {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Outcome>>,
}
impl Job {
    pub(super) fn start(input: Input, key: String) -> Result<Self, &'static str> {
        Self::spawn(&ACTIVE, move |stop| detect(input, &key, stop))
    }

    fn spawn(
        gate: &'static AtomicBool,
        work: impl FnOnce(&AtomicBool) -> Outcome + Send + 'static,
    ) -> Result<Self, &'static str> {
        let admission = Active::acquire(gate).ok_or("watermark-detect-busy")?;
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let worker = std::thread::Builder::new()
            .name("otter-watermark-detector".into())
            .spawn(move || {
                let _admission = admission;
                work(&signal)
            })
            .map_err(|_| "watermark-detect-worker-failed")?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }

    pub(super) fn poll(&mut self) -> Option<Outcome> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.worker
                .take()?
                .join()
                .unwrap_or(Err("watermark-detect-worker-failed")),
        )
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // Never join an active filesystem/clipboard call on the dialog thread.
        // The worker retains admission until it releases its input and exits.
        self.stop.store(true, Ordering::Release);
    }
}

fn detect(input: Input, key: &str, stop: &AtomicBool) -> Outcome {
    let stopped = || stop.load(Ordering::Acquire);
    if stopped() {
        return Ok(None);
    }
    let _apt = crate::desktop::Apartment::new().map_err(|_| "watermark-detect-worker-failed")?;
    let image = match input {
        Input::File(path) => decode_any_image(&path, &stopped),
        Input::Clipboard(sequence) => detect_clipboard_image(sequence, &stopped)?,
    }
    .ok_or("watermark-detect-input-failed")?;
    Ok(invisible_watermark::detect_bgra_with_cancel(
        &image.pixels,
        image.width,
        image.height,
        key,
        stopped,
    ))
}

fn detect_clipboard_image(
    mut sequence: u32,
    stopped: &impl Fn() -> bool,
) -> Result<Option<Image>, &'static str> {
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    decode_clipboard_formats(png, stopped, |format, limit| unsafe {
        read_clipboard_input(&mut sequence, format, limit)
    })
}

fn decode_clipboard_formats(
    png: u32,
    stopped: &impl Fn() -> bool,
    mut read: impl FnMut(u32, usize) -> Result<Option<Pixels>, &'static str>,
) -> Result<Option<Image>, &'static str> {
    for (format, limit, encoded) in [
        (png, 64 * 1024 * 1024, true),
        (17, 128 * 1024 * 1024, false), // CF_DIBV5
        (8, 128 * 1024 * 1024, false),  // CF_DIB
    ] {
        if stopped() {
            break;
        }
        if format == 0 {
            continue;
        }
        let Some(bytes) = read(format, limit)? else {
            continue;
        };
        let image = if encoded {
            Image::from_encoded_with_cancel(&bytes, stopped)
        } else {
            clipboard_dib::decode_with_cancel(&bytes, stopped)
        };
        if let Ok(image) = image {
            return Ok(Some(image));
        }
    }
    Ok(None)
}

unsafe fn read_clipboard_input(
    sequence: &mut u32,
    format: u32,
    limit: usize,
) -> Result<Option<Pixels>, &'static str> {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    OpenClipboard(None).map_err(|_| "watermark-detect-input-failed")?;
    let _g = Guard;
    read_admitted(
        sequence,
        || GetClipboardSequenceNumber(),
        || copy_hglobal(format, limit),
    )
}

fn read_admitted<T>(
    sequence: &mut u32,
    current: impl Fn() -> u32,
    read: impl FnOnce() -> T,
) -> Result<T, &'static str> {
    // The UI admitted one sequence; never inspect a replacement made before
    // this worker acquired the clipboard or mix formats from different opens.
    if *sequence == 0 || *sequence != current() {
        return Err("watermark-detect-clipboard-changed");
    }
    let bytes = read();
    // User32 may materialize a delayed format within this same open.
    // Save that sequence before closing; a later writer must never count.
    *sequence = current();
    Ok(bytes)
}

unsafe fn copy_hglobal(format: u32, max_bytes: usize) -> Option<Pixels> {
    let h = GetClipboardData(format).ok()?;
    let g = HGLOBAL(h.0);
    let size = GlobalSize(g);
    if size == 0 || size > max_bytes {
        return None;
    }
    let mut lease = crate::pixels::reserve(size)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size).ok()?;
    if !lease.grow_to(out.capacity()) {
        return None;
    }
    let ptr = GlobalLock(g);
    if ptr.is_null() {
        return None;
    }
    out.extend_from_slice(std::slice::from_raw_parts(ptr.cast::<u8>(), size));
    let _ = GlobalUnlock(g);
    Some(Pixels::from_reserved(out, lease))
}

pub(in crate::desktop) unsafe fn copy_text(owner: HWND, value: &str) {
    if !value.is_empty() {
        let _ = clipboard::copy_text_checked(owner, value, || IsWindow(Some(owner)).as_bool());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_detector_does_not_wait_or_admit_a_successor_while_work_is_live() {
        use std::{sync::mpsc, time::Duration};
        static GATE: AtomicBool = AtomicBool::new(false);
        let (release, wait) = mpsc::sync_channel(0);
        let mut job = Job::spawn(&GATE, move |stopped| {
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(stopped.load(Ordering::Acquire));
            Ok(None)
        })
        .unwrap();
        assert!(job.poll().is_none());
        // The test keeps a join handle solely to verify eventual retirement.
        let _hold = job.stop.clone();
        let worker = job.worker.take().unwrap();
        drop(job);
        assert!(_hold.load(Ordering::Acquire));
        assert_eq!(
            Job::spawn(&GATE, |_| panic!("duplicate admission")).err(),
            Some("watermark-detect-busy")
        );
        release.send(()).unwrap();
        assert!(worker.join().unwrap().unwrap().is_none());
        assert!(!GATE.load(Ordering::Acquire));
    }

    #[test]
    fn clipboard_fallback_accepts_own_delayed_render_but_not_a_replacement() {
        use std::cell::Cell;
        let mut admitted = 7;
        let current = Cell::new(admitted);
        let result = read_admitted(
            &mut admitted,
            || current.get(),
            || {
                current.set(8);
                "first format"
            },
        );
        assert_eq!(result, Ok("first format"));
        assert_eq!(admitted, 8);
        current.set(9);
        assert_eq!(
            read_admitted(
                &mut admitted,
                || current.get(),
                || panic!("read replacement")
            ),
            Err::<(), _>("watermark-detect-clipboard-changed")
        );
        assert_eq!(admitted, 8);
    }

    #[test]
    fn unreadable_png_falls_back_to_dib_and_never_reads_another_valid_format() {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut dib = vec![0u8; 44];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1u32.to_le_bytes());
        dib[8..12].copy_from_slice(&1u32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib[40..43].copy_from_slice(&[21, 43, 65]);
        let mut requested = Vec::new();
        let decoded = decode_clipboard_formats(100, &|| false, |format, _| {
            requested.push(format);
            Ok(Some(
                match format {
                    100 => b"not an encoded image".to_vec(),
                    17 => dib.clone(),
                    _ => panic!("must not read lower-priority DIB after decoding"),
                }
                .into(),
            ))
        })
        .unwrap()
        .unwrap();
        assert_eq!(requested, [100, 17]);
        assert_eq!(&*decoded.pixels, &[21, 43, 65, 255]);
    }

    #[test]
    fn webp_input_accepts_exact_limit_and_rejects_more_without_reading_to_eof() {
        assert_eq!(
            read_webp_input(&b"test"[..], 4).as_deref(),
            Some(&b"test"[..])
        );
        let mut input = Cursor::new(b"regular fixture");
        assert!(read_webp_input(&mut input, 4).is_none());
        assert_eq!(input.position(), 5);
    }

    #[test]
    fn webp_fallback_expands_rgb_and_premultiplies_rgba_in_pixel_order() {
        use image_webp::{ColorType, WebPEncoder};
        for (kind, input, expected) in [
            (
                ColorType::Rgb8,
                &[1, 2, 3, 4, 5, 6, 7, 8, 9][..],
                [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255],
            ),
            (
                ColorType::Rgba8,
                &[100, 80, 60, 128, 10, 20, 30, 255, 15, 25, 35, 0][..],
                [30, 40, 50, 128, 30, 20, 10, 255, 0, 0, 0, 0],
            ),
        ] {
            let mut encoded = Vec::new();
            WebPEncoder::new(&mut encoded)
                .encode(input, 3, 1, kind)
                .unwrap();
            let image = decode_webp_bytes(&encoded).unwrap();
            assert_eq!((image.width, image.height), (3, 1));
            assert_eq!(&*image.pixels, &expected);
        }
    }
}
