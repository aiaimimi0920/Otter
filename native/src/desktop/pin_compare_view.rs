//! Presentation only: flatten the admitted source and formal Art result.
//! The comparison HWND never executes an image-processing algorithm.
use super::*;
use crate::image_stitch::Flat;
use otter_core::image_diff::{self, Alignment};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use windows::Win32::{Graphics::Imaging::*, System::Com::*};
pub(super) struct View {
    pub frames: Option<Arc<[Flat; 2]>>,
    centered: bool,
    pub blink: Option<bool>,
    pub horizontal: bool,
    pub split: f64,
    pub zoom: f64,
    pub pan: [i32; 2],
    pub drag: Option<(bool, [i32; 2])>,
    pub failed: bool,
    events: Option<mpsc::Receiver<Result<Arc<[Flat; 2]>>>>,
    stop: Arc<AtomicBool>,
}
impl View {
    pub(super) fn new(
        sources: [stitch::Source; 2],
        node: Option<&'static crate::desktop::art_bundled::Definition>,
    ) -> Result<Self> {
        let (tx, events) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        std::thread::Builder::new()
            .name("otter-display-compare".into())
            .spawn(move || {
                let run = || -> Result<Arc<[Flat; 2]>> {
                    let _apt = crate::desktop::Apartment::new()?;
                    let wic: IWICImagingFactory = unsafe {
                        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?
                    };
                    let [a, b] = sources;
                    let a = a.flatten(&cancel, &wic)?;
                    let b = b.flatten(&cancel, &wic)?;
                    let result = match node {
                        Some(node) => node.dispatch([("before", &a), ("after", &b)], &cancel)?,
                        None => b,
                    };
                    Ok(Arc::new([a, result]))
                };
                let _ = tx.send(run());
            })
            .map_err(|_| Error::from(E_OUTOFMEMORY))?;
        let mut view = Self::empty();
        view.events = Some(events);
        view.stop = stop;
        Ok(view)
    }
    pub(super) fn from_images(images: [crate::desktop::image::Image; 2]) -> Self {
        let mut view = Self::empty();
        view.frames = Some(Arc::new(images.map(|image| Flat {
            width: image.width,
            height: image.height,
            pixels: image.pixels,
        })));
        view
    }
    fn empty() -> Self {
        Self {
            frames: None,
            centered: false,
            blink: None,
            horizontal: false,
            split: 0.5,
            zoom: 1.,
            pan: [0; 2],
            drag: None,
            failed: false,
            events: None,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let Some(events) = &self.events else {
            return false;
        };
        while let Ok(event) = events.try_recv() {
            match event {
                Ok(f) => self.frames = Some(f),
                Err(_) => self.failed = true,
            }
            changed = true;
        }
        changed
    }
    pub fn toggle_alignment(&mut self) {
        self.centered = !self.centered;
    }
    pub fn title(&self) -> String {
        let hint = crate::ui_text::text("compare-controls");
        if self.failed {
            return crate::ui_text::text("compare-unavailable").into();
        }
        let mode = crate::ui_text::text(if !self.centered {
            "compare-top-left"
        } else {
            "compare-center"
        });
        format!("{mode} · {hint}")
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
                if self.centered {
                    Alignment::Center
                } else {
                    Alignment::TopLeft
                },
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
