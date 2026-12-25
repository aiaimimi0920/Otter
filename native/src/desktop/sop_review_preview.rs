//! A single cancellable decoder serves the current SOP step, then the visible list rows.
use crate::desktop::{
    image::Image,
    popup_frozen_worker::{Job, Slot},
    sop_review_export::{render_frame, Pin},
    Apartment,
};
use otter_core::{
    raster_flip::resized_axes_atomic,
    sop_document::{SopDocument, SopStep},
};
use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::Result,
    Win32::Foundation::{E_ABORT, E_FAIL},
};

#[derive(Clone)]
struct Key {
    index: usize,
    step: SopStep,
}

impl Key {
    fn new(index: usize, step: &SopStep) -> Self {
        // The raster has a serial badge but no captions. Keep text edits off this path.
        let step = SopStep {
            title: String::new(),
            original_title: None,
            note: String::new(),
            frame_ref: step.frame_ref.clone(),
            masks: step.masks.clone(),
            ..*step
        };
        Self { index, step }
    }

    fn matches(&self, doc: &SopDocument) -> bool {
        let old = &self.step;
        doc.steps.get(self.index).is_some_and(|s| {
            s.id == old.id
                && s.frame_ref == old.frame_ref
                && s.frame_size == old.frame_size
                && s.crop_mode == old.crop_mode
                && s.click_pt == old.click_pt
                && s.control_box == old.control_box
                && s.marked == old.marked
                && s.masks == old.masks
                && s.serial == old.serial
        })
    }
}

#[derive(Default)]
struct Decoded {
    pin: Option<Pin>,
    preview: Option<Image>,
    thumbnail: Option<Image>,
}

struct Pending {
    key: Key,
    full: bool,
    worker: Job<Result<Decoded>>,
}

struct Cached {
    key: Key,
    // Cache failures as well: don't spin on a missing or corrupt frame on each timer tick.
    image: Option<Image>,
}

#[derive(Default)]
pub(super) struct Previews {
    // Drop order matters. Retire the job into its slot first; only dropping the owner joins it.
    pending: Option<Pending>,
    slot: Slot<Result<Decoded>>,
    dir: PathBuf,
    selected: Option<Cached>,
    pub(super) pin: Option<Pin>,
    rows: HashMap<u64, Cached>,
}

impl Previews {
    pub(super) fn invalidate(&mut self) {
        self.pending = None;
        self.selected = None;
        self.pin = None;
        self.rows.clear();
    }

    pub(super) fn current(&self) -> Option<&Image> {
        self.selected.as_ref()?.image.as_ref()
    }

    pub(super) fn failed(&self) -> bool {
        self.selected.as_ref().is_some_and(|s| s.image.is_none())
    }

    pub(super) fn thumbnail(&self, id: u64) -> Option<&Image> {
        self.rows.get(&id)?.image.as_ref()
    }

    fn store(&mut self, key: Key, full: bool, decoded: Decoded) {
        if full {
            self.pin = decoded.pin;
            self.selected = Some(Cached {
                key: key.clone(),
                image: decoded.preview,
            });
        }
        self.rows.insert(
            key.step.id,
            Cached {
                key,
                image: decoded.thumbnail,
            },
        );
    }

    /// True while a timer is needed to collect work or reap the previous request.
    pub(super) fn update(
        &mut self,
        dir: &Path,
        doc: &SopDocument,
        selected: usize,
        visible: Range<usize>,
    ) -> bool {
        if self.dir != dir {
            self.invalidate();
            self.dir = dir.to_owned();
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|s| s.key.index != selected || !s.key.matches(doc))
        {
            self.selected = None;
            self.pin = None;
        }
        self.rows.retain(|_, row| row.key.matches(doc));

        if let Some(mut task) = self.pending.take() {
            let wanted = if task.full {
                task.key.index == selected
            } else {
                self.selected.is_some() && visible.contains(&task.key.index)
            };
            // Reject superseded requests even if their worker already finished.
            if wanted && task.key.matches(doc) {
                let Some(done) = task.worker.poll() else {
                    self.pending = Some(task);
                    return true;
                };
                self.store(
                    task.key,
                    task.full,
                    done.ok().and_then(Result::ok).unwrap_or_default(),
                );
            }
        }
        self.slot.reap();
        if !self.slot.is_idle() {
            return true;
        }

        let full = self.selected.is_none();
        let index = if full {
            selected
        } else {
            let Some(row) = (visible.start..visible.end.min(doc.steps.len()))
                .find(|&i| !self.rows.contains_key(&doc.steps[i].id))
            else {
                return false;
            };
            row
        };
        let Some(step) = doc.steps.get(index) else {
            return false;
        };
        let key = Key::new(index, step);
        let request = key.clone();
        let dir = dir.to_owned();
        match self.slot.start_output("otter-sop-preview", move |stop| {
            decode(&dir, &request, full, stop)
        }) {
            Ok(worker) => self.pending = Some(Pending { key, full, worker }),
            Err(_) => self.store(key, full, Decoded::default()),
        }
        true
    }
}

fn decode(dir: &Path, key: &Key, full: bool, stop: &AtomicBool) -> Result<Decoded> {
    if stop.load(Ordering::Acquire) {
        return Err(E_ABORT.into());
    }
    let _apt = Apartment::new()?;
    let mut pin = None;
    let image = render_frame(
        dir,
        &key.step,
        key.index + 1,
        None,
        stop,
        full.then_some(&mut pin),
    )
    .ok_or(E_FAIL)?;
    let (width, height) = (image.width, image.height);
    if stop.load(Ordering::Acquire) {
        return Err(E_ABORT.into());
    }
    // Sample only the exported crop, never the original desktop outside it. At most 64
    // compact row images are retained, and a row-only request never returns a full raster.
    let longest = width.max(height).max(128);
    let size = (
        (width * 128 / longest).max(1),
        (height * 128 / longest).max(1),
    );
    let thumbnail = resized_axes_atomic(&image.pixels, (width, height), size, false, false, stop)
        .ok()
        .map(|pixels| Image {
            width: size.0,
            height: size.1,
            pixels,
        });
    Ok(Decoded {
        pin,
        preview: full.then_some(image),
        thumbnail,
    })
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;
    use otter_core::wave3_prefs::StepCropMode;
    use std::{
        io::Write,
        os::windows::fs::OpenOptionsExt,
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE, System::Com::CoCreateGuid,
    };

    #[test]
    fn selected_first_then_visible_rows_reject_stale_crops_and_cache_failures() {
        let dir = crate::test_temp_root();
        let guid = unsafe { CoCreateGuid().unwrap() };
        let frame = format!("sop-preview-{guid:?}.png");
        let mut file = std::fs::File::options()
            .create_new(true)
            .write(true)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(dir.join(&frame))
            .unwrap();
        let mut row = [0, 0, 255, 255].repeat(160);
        row.extend([200, 0, 0, 255].repeat(640));
        let png = crate::desktop::sop_review_export::encode_png_bytes(800, 400, &row.repeat(400))
            .unwrap();
        file.write_all(&png).unwrap();
        let mut doc = SopDocument::new("steps");
        for name in [frame, format!("missing-{guid:?}.png")] {
            doc.push(
                "",
                "",
                name,
                (800, 400),
                (780, 200),
                None,
                StepCropMode::Focus,
            )
            .unwrap();
        }
        let mut previews = Previews::default();
        let settle = |p: &mut Previews, doc: &SopDocument, i| {
            let end = Instant::now() + Duration::from_secs(5);
            while p.update(&dir, doc, i, 0..1) {
                assert!(Instant::now() < end);
                std::thread::yield_now();
            }
        };
        assert!(previews.update(&dir, &doc, 1, 0..1));
        let task = previews.pending.as_ref().unwrap();
        assert!(task.full && task.key.index == 1);
        settle(&mut previews, &doc, 1);
        assert!(previews.failed() && previews.current().is_none());
        assert!(!previews.update(&dir, &doc, 1, 0..2));
        let thumb = previews.thumbnail(doc.steps[0].id).unwrap();
        assert!(thumb.width <= 128 && thumb.height <= 128);
        assert_eq!(&thumb.pixels[..4], &[200, 0, 0, 255]);

        settle(&mut previews, &doc, 0);
        let focus = previews.current().unwrap().clone();
        assert!(!previews.failed() && focus.width < 800);
        assert_eq!(&focus.pixels[..4], &[200, 0, 0, 255]);
        doc.steps[0].note.push('!');
        assert!(!previews.update(&dir, &doc, 0, 0..1));
        assert!(previews
            .current()
            .unwrap()
            .pixels
            .same_storage(&focus.pixels));
        doc.steps[0].crop_mode = StepCropMode::Full;
        assert!(previews.update(&dir, &doc, 0, 0..1));
        assert!(previews.current().is_none() && previews.thumbnail(doc.steps[0].id).is_none());
        settle(&mut previews, &doc, 0);
        assert_eq!(previews.current().unwrap().width, 800);
        assert_eq!(
            &previews.thumbnail(doc.steps[0].id).unwrap().pixels[..4],
            &[0, 0, 255, 255]
        );
        doc.steps[0].click_pt = (200, 200);
        assert!(previews.update(&dir, &doc, 0, 0..1));
        assert!(previews.current().is_none() && previews.thumbnail(doc.steps[0].id).is_none());

        // Reordering keeps the selected index but replaces its frame and badge identity.
        let superseded = previews.pending.as_ref().unwrap().worker.cancel.clone();
        assert!(doc.move_step(0, 1));
        settle(&mut previews, &doc, 0);
        assert!(superseded.load(Ordering::Acquire));
        assert!(previews.failed() && previews.thumbnail(doc.steps[1].id).is_none());
    }

    #[test]
    fn invalidation_retires_without_waiting_or_admitting_another_worker_until_close() {
        let mut doc = SopDocument::new("steps");
        let id = doc
            .push("", "", "step.png", (1, 1), (0, 0), None, StepCropMode::Full)
            .unwrap();
        let mut previews = Previews::default();
        let key = Key::new(0, &doc.steps[0]);
        let image = Image {
            width: 1,
            height: 1,
            pixels: vec![0; 4].into(),
        };
        previews.store(
            key.clone(),
            true,
            Decoded {
                pin: None,
                preview: Some(image.clone()),
                thumbnail: Some(image),
            },
        );
        let (gate, release, observed) = crate::edit_worker_budget::test_gate::Gate::pair();
        let worker = previews
            .slot
            .start_output("test-sop-preview", move |stop| {
                gate.wait(stop);
                Ok(Decoded::default())
            })
            .unwrap();
        previews.pending = Some(Pending {
            key,
            full: false,
            worker,
        });
        previews.invalidate();
        assert!(
            previews.current().is_none() && previews.thumbnail(id).is_none() && !previews.failed()
        );
        assert!(previews.update(Path::new(""), &doc, 0, 0..1));
        assert!(previews.pending.is_none());
        release.send(()).unwrap();
        drop(previews);
        assert!(observed.try_recv().unwrap());
    }
}
