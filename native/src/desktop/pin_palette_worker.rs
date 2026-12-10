//! One bounded worker per active dock; coalesce hover requests instead of queuing image buffers.
use super::{
    image::Image,
    pin_palette_card,
    pin_palette_source::{self as source, Source},
    pin_palette_spotlight,
};
use crate::pixels::Pixels;
use otter_core::palette_oklab::Palette;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use windows::{
    core::{Error, Result},
    Win32::Foundation::{E_ABORT, E_FAIL},
};

pub(super) struct Ready {
    pub palette: Palette,
    pub card: Result<Image>,
}

#[derive(Default)]
struct Mail {
    selected: Option<usize>,
    requested: Option<usize>,
    ready: Option<Result<Option<Ready>>>,
    mask: Option<(usize, Result<Image>)>,
}
#[derive(Default)]
struct Shared {
    mail: Mutex<Mail>,
    wake: Condvar,
    stop: AtomicBool,
}

pub(super) struct Worker(Arc<Shared>);
impl Worker {
    pub(super) fn start(source: Source) -> Result<Self> {
        let permit = crate::edit_worker_budget::Permit::acquire_output()
            .ok_or_else(|| Error::new(E_ABORT, "Palette worker capacity exhausted"))?;
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("otter-pin-palette".into())
            .spawn(move || {
                let _permit = permit;
                let result = prepare(source, &worker.stop, |ready| {
                    worker.mail.lock().unwrap().ready = Some(Ok(Some(ready)));
                    worker.wake.notify_all();
                });
                match result {
                    Ok(Prepared::Palette(Some(labels))) => produce_masks(&worker, labels),
                    Ok(Prepared::Palette(None)) => {}
                    Ok(Prepared::Empty) => worker.mail.lock().unwrap().ready = Some(Ok(None)),
                    Err(error) => worker.mail.lock().unwrap().ready = Some(Err(error)),
                }
                worker.wake.notify_all();
            })
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        Ok(Self(shared))
    }

    pub(super) fn request(&self, index: Option<usize>) {
        let mut mail = self.0.mail.lock().unwrap();
        mail.selected = index;
        mail.requested = index;
        mail.mask = None;
        self.0.wake.notify_one();
    }

    pub(super) fn take_ready(&self) -> Option<Result<Option<Ready>>> {
        self.0.mail.lock().unwrap().ready.take()
    }

    pub(super) fn take_mask(&self) -> Option<(usize, Result<Image>)> {
        self.0.mail.lock().unwrap().mask.take()
    }

    #[cfg(test)]
    pub(super) fn wait_for_ready(&self) {
        let (_mail, status) = self
            .0
            .wake
            .wait_timeout_while(
                self.0.mail.lock().unwrap(),
                std::time::Duration::from_secs(8),
                |mail| mail.ready.is_none(),
            )
            .unwrap();
        assert!(!status.timed_out(), "palette worker did not deliver");
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Close wakes an idle worker; a worker inside a noninterruptible COM call
        // retains its permit until it actually retires, and never holds an HWND.
        let _mail = self.0.mail.lock().unwrap();
        self.0.stop.store(true, Ordering::Release);
        self.0.wake.notify_one();
    }
}

struct Labels(Pixels, u32, u32);
enum Prepared {
    Empty,
    Palette(Option<Labels>),
}
fn prepare(source: Source, stop: &AtomicBool, deliver: impl FnOnce(Ready)) -> Result<Prepared> {
    let flattened = source.compose(stop)?;
    drop(source); // Never retain original image/annotations while the dock is idle.
    let Some(palette) = source::extract(&flattened)? else {
        return Ok(Prepared::Empty);
    };
    source::cancelled(stop)?;
    let card = pin_palette_card::render(&flattened, &palette);
    deliver(Ready {
        palette: palette.clone(),
        card,
    });
    // Classification of a noisy full-resolution photo may take longer than clustering.
    // The dock can already be used while this precomputed spotlight map is being built.
    match source::labels(&flattened, &palette, stop) {
        Ok(labels) => Ok(Prepared::Palette(Some(Labels(
            labels,
            flattened.width,
            flattened.height,
        )))),
        Err(error) => {
            if !stop.load(Ordering::Acquire) {
                eprintln!("native-pin-palette-spotlight: {error}");
            }
            // The color/card result is already available. Mask failure must not
            // overwrite it, including when a large image cannot lease labels.
            Ok(Prepared::Palette(None))
        }
    }
}

fn produce_masks(shared: &Shared, Labels(labels, width, height): Labels) {
    loop {
        let wanted = {
            let mut mail = shared.mail.lock().unwrap();
            while !shared.stop.load(Ordering::Acquire) && mail.requested.is_none() {
                mail = shared.wake.wait(mail).unwrap();
            }
            if shared.stop.load(Ordering::Acquire) {
                return;
            }
            mail.requested.take().expect("pending swatch")
        };
        let mask = pin_palette_spotlight::build(&labels, width, height, wanted, &shared.stop);
        let mut mail = shared.mail.lock().unwrap();
        if mail.selected == Some(wanted) && !shared.stop.load(Ordering::Acquire) {
            mail.mask = Some((wanted, mask));
            mail.requested = None;
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_palette_redaction_tests.rs"]
mod tests;
