//! A protected sheet samples the existing region stream; it never starts a source.
//! One in-flight readback, no pending input FIFO. Only a redacted thumbnail can
//! reach the UI. Retiring a request disconnects its private return channel.
use super::{
    output::{self, Work},
    *,
};
use crate::{desktop::image::Image, live_frames::Observer, live_texture::Texture};
use otter_core::channel::{self as mpsc, Receiver, SyncSender, TryRecvError};
use std::{
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(in crate::desktop::whiteboard_overlay) const TICK: usize = 0x230d;
pub(in crate::desktop::whiteboard_overlay) const PERIOD: u32 = 100;
struct Job(Work, Arc<AtomicBool>, SyncSender<Option<Image>>);
struct Pending {
    rule: Rc<Rule>,
    stop: Arc<AtomicBool>,
    result: Receiver<Option<Image>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
// A retiring driver call must never block the dialog or allow unbounded
// replacement workers. A subsequent sheet retries admission on its next tick.
static ACTIVE: AtomicBool = AtomicBool::new(false);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}
fn worker() -> Option<SyncSender<Job>> {
    ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()?;
    let permit = Permit;
    let (tx, rx) = mpsc::sync_channel::<Job>(1);
    otter_core::unwind::spawn_named("region-board-preview", move || {
        let _permit = permit;
        while let Ok(Job(work, stop, reply)) = rx.recv() {
            let image = work.render(&stop).and_then(|image| thumbnail(&image));
            if !stop.load(Ordering::Acquire) {
                let _ = reply.try_send(image);
            }
        }
    })
    .ok()?;
    Some(tx)
}
fn thumbnail(image: &Image) -> Option<Image> {
    let divisor = image.width.max(image.height).max(128);
    let w = (image.width * 128 / divisor).max(1);
    let h = (image.height * 128 / divisor).max(1);
    let n = (w * h * 4) as usize;
    let lease = crate::pixels::reserve(n)?;
    let mut bytes = Vec::with_capacity(n);
    for y in 0..h {
        for x in 0..w {
            let i = (((y * image.height / h) * image.width + x * image.width / w) * 4) as usize;
            bytes.extend_from_slice(&image.pixels[i..i + 4]);
        }
    }
    Some(Image {
        width: w,
        height: h,
        pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
    })
}
#[derive(Default)]
pub(in crate::desktop::whiteboard_overlay) struct Stream {
    pub(in crate::desktop::whiteboard_overlay) source: Option<Observer<Texture>>,
    worker: Option<SyncSender<Job>>,
    pending: Option<Pending>,
    last: Option<Stamp>,
    next: u64,
    preview: Option<Image>,
    dirty: Cell<bool>,
}
impl Stream {
    #[cfg(test)]
    pub(super) fn preview(&self) -> Option<&Image> {
        self.preview.as_ref()
    }
    pub(super) fn clear(&mut self) {
        self.pending.take();
        if self.preview.take().is_some() {
            self.dirty.set(true);
        }
        self.last = None;
    }
    // False means this specific source is gone or no longer the approved
    // physical selection. Never follow it to a new region of the same size.
    pub(in crate::desktop::whiteboard_overlay) fn tick(&mut self, board: &Board, now: u64) -> bool {
        let panel = board.region.as_ref().unwrap();
        let frame = self.source.as_ref().and_then(Observer::latest);
        let Some((frame, stamp)) = frame
            .and_then(|f| Some((f.clone(), f.resource.region_capture()?.clone())))
            .filter(|(_, s)| panel.selection.same_selection(s))
        else {
            self.clear();
            return false;
        };
        let Some(rule) = panel
            .rule
            .borrow()
            .clone()
            .filter(|r| output::current(board, r))
        else {
            self.clear();
            return true;
        };
        if let Some(p) = &self.pending {
            if !Rc::ptr_eq(&p.rule, &rule) {
                self.clear();
            } else {
                match p.result.try_recv() {
                    Ok(image) => self.preview = image,
                    Err(TryRecvError::Empty) => return true,
                    Err(TryRecvError::Disconnected) => self.preview = None,
                }
                self.pending.take();
                self.dirty.set(true);
            }
        }
        if now < self.next
            || self
                .last
                .as_ref()
                .is_some_and(|s| s.captured_100ns() == stamp.captured_100ns())
        {
            return true;
        }
        self.next = now.saturating_add(PERIOD.into());
        let Some(work) = Work::prepare(board, frame, self.last.as_ref()) else {
            if self.preview.take().is_some() {
                self.dirty.set(true);
            }
            return true;
        };
        if self.worker.is_none() {
            self.worker = worker();
        }
        let (reply, result) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        if self
            .worker
            .as_ref()
            .is_some_and(|w| w.try_send(Job(work, stop.clone(), reply)).is_ok())
        {
            self.pending = Some(Pending { rule, stop, result });
            self.last = Some(stamp);
        }
        true
    }
    pub(in crate::desktop::whiteboard_overlay) fn changed(&self) -> bool {
        self.dirty.get()
    }
    pub(in crate::desktop::whiteboard_overlay) unsafe fn draw(
        &self,
        t: &ID2D1RenderTarget,
        selection: &Stamp,
    ) -> Result<()> {
        self.dirty.set(false);
        let Some(i) = &self.preview else {
            return Ok(());
        };
        if !self
            .source
            .as_ref()
            .and_then(Observer::latest)
            .is_some_and(|f| {
                f.resource
                    .region_capture()
                    .is_some_and(|s| selection.same_selection(s))
            })
        {
            return Ok(());
        }
        let bitmap = t.CreateBitmap(
            D2D_SIZE_U {
                width: i.width,
                height: i.height,
            },
            Some(i.pixels.as_ptr().cast()),
            i.width * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )?;
        // Keep clear of the two bottom toolbars even on the minimum 128px sheet.
        let scale = (56.0 / i.height as f32).min(1.0);
        let rect = D2D_RECT_F {
            left: 4.,
            top: 4.,
            right: 4. + i.width as f32 * scale,
            bottom: 4. + i.height as f32 * scale,
        };
        t.DrawBitmap(
            &bitmap,
            Some(&rect),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );
        Ok(())
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "whiteboard_region_stream_tests.rs"]
mod tests;
