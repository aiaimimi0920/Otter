//! Only budgeted, flattened frames reach the view. One cancellable worker
//! owns composition and diff; repeated threshold input coalesces.
use super::*;
use crate::image_stitch::Flat;
use otter_core::image_diff::{self, Alignment, Frame, Heat};
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc, Arc,
};
use windows::Win32::{Graphics::Imaging::*, System::Com::*};
enum Event {
    Frames(Arc<[Flat; 2]>),
    Heat(u8, Heat),
}
// One atomic request identifies both settings, including stale queued results.
const CENTER: u8 = 64;
fn alignment(request: u8) -> Alignment {
    if request & CENTER == 0 {
        Alignment::TopLeft
    } else {
        Alignment::Center
    }
}
pub(super) struct View {
    pub frames: Option<Arc<[Flat; 2]>>,
    pub heat: Option<(u8, Heat)>,
    pub diff: bool,
    pub blink: Option<bool>,
    pub horizontal: bool,
    pub split: f64,
    pub zoom: f64,
    pub pan: [i32; 2],
    pub drag: Option<(bool, [i32; 2])>,
    pub failed: bool,
    events: mpsc::Receiver<Result<Event>>,
    wake: mpsc::SyncSender<()>,
    request: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
}
impl View {
    pub(super) fn new(sources: [stitch::Source; 2]) -> Result<Self> {
        let (tx, events) = mpsc::sync_channel(2);
        let (wake, wait) = mpsc::sync_channel(1);
        let request = Arc::new(AtomicU8::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (level, cancel) = (request.clone(), stop.clone());
        std::thread::Builder::new()
            .name("otter-display-compare".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let _apt = crate::desktop::Apartment::new()?;
                    let wic: IWICImagingFactory = unsafe {
                        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?
                    };
                    let [a, b] = sources;
                    let pair = Arc::new([a.flatten(&cancel, &wic)?, b.flatten(&cancel, &wic)?]);
                    if tx.send(Ok(Event::Frames(pair.clone()))).is_err() {
                        return Ok(());
                    }
                    loop {
                        let t = level.load(Ordering::Acquire);
                        let frame = |i: usize| {
                            Frame::new([pair[i].width, pair[i].height], &pair[i].pixels)
                                .map_err(|_| Error::from(E_INVALIDARG))
                        };
                        match image_diff::compare(
                            frame(0)?,
                            frame(1)?,
                            alignment(t),
                            t & !CENTER,
                            || cancel.load(Ordering::Acquire) || level.load(Ordering::Acquire) != t,
                        ) {
                            Ok(h) => {
                                if tx.send(Ok(Event::Heat(t, h))).is_err() {
                                    break;
                                }
                            }
                            Err(image_diff::Failure::Cancelled) => {}
                            Err(_) => return Err(Error::from(E_OUTOFMEMORY)),
                        }
                        if cancel.load(Ordering::Acquire) || wait.recv().is_err() {
                            break;
                        }
                    }
                    Ok(())
                };
                if let Err(error) = run() {
                    let _ = tx.send(Err(error));
                }
            })
            .map_err(|_| Error::from(E_OUTOFMEMORY))?;
        Ok(Self {
            frames: None,
            heat: None,
            diff: false,
            blink: None,
            horizontal: false,
            split: 0.5,
            zoom: 1.,
            pan: [0; 2],
            drag: None,
            failed: false,
            events,
            wake,
            request,
            stop,
        })
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                Ok(Event::Frames(f)) => self.frames = Some(f),
                Ok(Event::Heat(t, h)) if t == self.request.load(Ordering::Acquire) => {
                    self.heat = Some((t & !CENTER, h))
                }
                Ok(_) => continue,
                Err(_) => self.failed = true,
            }
            changed = true;
        }
        changed
    }
    pub fn level(&self) -> u8 {
        self.request.load(Ordering::Acquire) & !CENTER
    }
    pub fn adjust(&mut self, delta: i32) {
        let t = (self.level() as i32 + delta).clamp(0, 32) as u8;
        self.update((self.request.load(Ordering::Acquire) & CENTER) | t);
        self.blink = None;
        self.diff = true;
    }
    fn update(&mut self, t: u8) {
        if self.request.swap(t, Ordering::AcqRel) != t {
            self.heat = None;
            let _ = self.wake.try_send(());
        }
    }
    pub fn toggle_alignment(&mut self) {
        self.update(self.request.load(Ordering::Acquire) ^ CENTER);
    }
    pub fn title(&self) -> String {
        let hint = crate::ui_text::text("compare-controls");
        if self.failed {
            return crate::ui_text::text("compare-unavailable").into();
        }
        let mode = crate::ui_text::text(if self.request.load(Ordering::Acquire) & CENTER == 0 {
            "compare-top-left"
        } else {
            "compare-center"
        });
        if !self.diff {
            return format!("{mode} · {hint}");
        }
        let ratio = self.heat.as_ref().map_or("…".into(), |(_, h)| {
            format!("{:.2}%", 100. * h.changed as f64 / h.covered.max(1) as f64)
        });
        format!("{mode} | Δ {}: {ratio} · {hint}", self.level())
    }
    pub unsafe fn paint(&self, dc: HDC, r: RECT) {
        FillRect(dc, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0));
        let Some(f) = &self.frames else { return };
        let fit = (r.right as f64 / f[0].width.max(f[1].width) as f64)
            .min(r.bottom as f64 / f[0].height.max(f[1].height) as f64)
            * self.zoom;
        let ox = (r.right - (f[0].width.max(f[1].width) as f64 * fit) as i32) / 2 + self.pan[0];
        let oy = (r.bottom - (f[0].height.max(f[1].height) as f64 * fit) as i32) / 2 + self.pan[1];
        let size = [f[0].width.max(f[1].width), f[0].height.max(f[1].height)];
        let draw = |w: u32, h: u32, p: &[u8]| {
            let [x, y] = image_diff::offsets(
                size,
                [w, h],
                alignment(self.request.load(Ordering::Acquire)),
            )
            .unwrap();
            let edge = |n: u32| (n as f64 * fit).round() as i32;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: w as _,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            StretchDIBits(
                dc,
                ox + edge(x),
                oy + edge(y),
                edge(x + w) - edge(x),
                edge(y + h) - edge(y),
                0,
                0,
                w as _,
                h as _,
                Some(p.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        };
        let image = |i: usize| draw(f[i].width, f[i].height, &f[i].pixels);
        if let Some(held) = self.blink {
            image(if held { 0 } else { 1 });
            return;
        }
        if self.diff {
            if let Some((_, h)) = &self.heat {
                draw(h.size[0], h.size[1], &h.pixels)
            }
            return;
        }
        let x = (r.right as f64 * self.split) as i32;
        let y = (r.bottom as f64 * self.split) as i32;
        for i in 0..2 {
            let save = SaveDC(dc);
            if save == 0 {
                return;
            }
            let clip = match (self.horizontal, i) {
                (true, 0) => (0, 0, r.right, y),
                (true, _) => (0, y, r.right, r.bottom),
                (false, 0) => (0, 0, x, r.bottom),
                _ => (x, 0, r.right, r.bottom),
            };
            IntersectClipRect(dc, clip.0, clip.1, clip.2, clip.3);
            image(i);
            let _ = RestoreDC(dc, save);
        }
        let line = if self.horizontal {
            RECT {
                top: y,
                bottom: y + 1,
                ..r
            }
        } else {
            RECT {
                left: x,
                right: x + 1,
                ..r
            }
        };
        FillRect(dc, &line, HBRUSH(GetStockObject(WHITE_BRUSH).0));
    }
}
impl Drop for View {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
