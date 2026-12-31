//! Background live desktop 15x15 sampler for the picker loupe; keeps DWM/GDI readbacks off the UI thread.
use super::{Bounds, Grid};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub(super) const READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x664;

struct Request {
    wanted: Option<POINT>,
    lock: Option<(u64, POINT)>,
    stop: bool,
}

pub(super) struct Shared {
    request: Mutex<Request>,
    wake: Condvar,
    latest: Mutex<Option<Grid>>,
    locked: Mutex<Option<(u64, Option<[u8; 3]>)>>,
    notified: AtomicBool,
}

pub(super) struct Sampler {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = ReleaseDC(None, self.0);
            }
        }
    }
}

struct PatchSurface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *const u8,
}

impl PatchSurface {
    unsafe fn new() -> Option<Self> {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 15,
                biHeight: -15,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            return None;
        };
        if bitmap.is_invalid() || bits.is_null() {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, bitmap.into());
        if previous.is_invalid() {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            return None;
        }
        Some(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast(),
        })
    }

    unsafe fn sample(&self, start: POINT, displays: &[Bounds]) -> Option<Grid> {
        let screen = ScreenDc(GetDC(None));
        if screen.0.is_invalid() {
            return None;
        }
        BitBlt(
            self.dc,
            0,
            0,
            15,
            15,
            Some(screen.0),
            start.x,
            start.y,
            SRCCOPY,
        )
        .ok()?;
        let _ = GdiFlush();
        let patch = std::slice::from_raw_parts(self.bits, 225 * 4);
        Some(std::array::from_fn(|i| {
            let x = start.x.saturating_add((i % 15) as i32);
            let y = start.y.saturating_add((i / 15) as i32);
            displays
                .iter()
                .any(|[l, t, r, b]| x >= *l && x < *r && y >= *t && y < *b)
                .then_some(())?;
            let base = i * 4;
            Some([patch[base + 2], patch[base + 1], patch[base]])
        }))
    }
}

impl Drop for PatchSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

impl Sampler {
    pub(super) fn start(
        hud_hwnd: HWND,
        displays: Vec<Bounds>,
        shared: Arc<Shared>,
    ) -> Option<Self> {
        let raw_hwnd = hud_hwnd.0 as isize;
        let worker_shared = shared.clone();
        let worker = otter_core::unwind::spawn_named("otter-loupe", move || unsafe {
            let Some(surface) = PatchSurface::new() else {
                let mut request = worker_shared.request.lock().unwrap();
                request.stop = true;
                if let Some((id, _)) = request.lock.take() {
                    *worker_shared.locked.lock().unwrap() = Some((id, None));
                    worker_shared.notify(raw_hwnd);
                }
                return;
            };
            let mut last_tick = Instant::now() - Duration::from_millis(16);
            loop {
                let (mut start, mut ticket) = {
                    let mut guard = worker_shared.request.lock().unwrap();
                    while guard.wanted.is_none() && guard.lock.is_none() && !guard.stop {
                        guard = worker_shared.wake.wait(guard).unwrap();
                    }
                    if guard.stop {
                        return;
                    }
                    match guard.lock.take() {
                        Some((id, point)) => {
                            if guard.wanted == Some(point) {
                                guard.wanted = None;
                            }
                            (point, Some(id))
                        }
                        None => (guard.wanted.take().unwrap(), None),
                    }
                };
                let elapsed = last_tick.elapsed();
                if elapsed < Duration::from_millis(8) {
                    let wait = Duration::from_millis(8) - elapsed;
                    let guard = worker_shared.request.lock().unwrap();
                    let (mut guard, _) = worker_shared
                        .wake
                        .wait_timeout_while(guard, wait, |r| !r.stop)
                        .unwrap();
                    if guard.stop {
                        return;
                    }
                    if ticket.is_none() {
                        if let Some((id, point)) = guard.lock.take() {
                            if guard.wanted == Some(point) {
                                guard.wanted = None;
                            }
                            start = point;
                            ticket = Some(id);
                        } else if let Some(point) = guard.wanted.take() {
                            start = point;
                        }
                    }
                }
                last_tick = Instant::now();
                let grid = surface.sample(start, &displays);
                if let Some(grid) = grid {
                    *worker_shared.latest.lock().unwrap() = Some(grid);
                }
                if let Some(id) = ticket {
                    *worker_shared.locked.lock().unwrap() = Some((id, grid.and_then(|g| g[112])));
                }
                if ticket.is_some() || grid.is_some() {
                    worker_shared.notify(raw_hwnd);
                }
            }
        })
        .ok()?;
        Some(Self {
            shared,
            worker: Some(worker),
        })
    }

    pub(super) fn request(&self, start: POINT, lock: Option<u64>) -> bool {
        let mut guard = self.shared.request.lock().unwrap();
        if guard.stop {
            return false;
        }
        if let Some(id) = lock {
            guard.lock = Some((id, start));
        }
        guard.wanted = Some(start);
        self.shared.wake.notify_one();
        true
    }
}

impl Shared {
    unsafe fn notify(&self, hwnd: isize) {
        if !self.notified.swap(true, Ordering::AcqRel)
            && PostMessageW(Some(HWND(hwnd as *mut _)), READY, WPARAM(0), LPARAM(0)).is_err()
        {
            self.notified.store(false, Ordering::Release);
        }
    }
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            request: Mutex::new(Request {
                wanted: None,
                lock: None,
                stop: false,
            }),
            wake: Condvar::new(),
            latest: Mutex::new(None),
            locked: Mutex::new(None),
            notified: AtomicBool::new(false),
        })
    }

    pub(super) fn take(&self) -> (Option<Grid>, Option<(u64, Option<[u8; 3]>)>) {
        self.notified.store(false, Ordering::Release);
        (
            self.latest.lock().unwrap().take(),
            self.locked.lock().unwrap().take(),
        )
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        {
            let mut guard = self.shared.request.lock().unwrap();
            guard.stop = true;
            self.shared.wake.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
