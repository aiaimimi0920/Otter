//! Tutorial file drops and linked pins. Only the UI thread owns the association;
//! workers receive immutable snapshots and return private, versioned preview assets.
use super::*;
use crate::desktop::{
    application::Application,
    display_snapshot::Stamp,
    pin_palette_source::Source,
    popup_frozen_worker::{Job, Slot},
    Apartment, State,
};
use crate::workspace_id::UnitId;
use otter_core::sop_document::MAX_SOP_STEPS;
use std::{
    fs,
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::System::Com::CoCreateGuid;

struct Asset {
    path: PathBuf,
    name: String,
    size: (u32, u32),
    // Retain editable data for the lifetime of this version in undo/redo.
    original: Option<Box<Source>>,
}
impl Drop for Asset {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(&self.path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("sop-version-cleanup: {:?}", e.kind());
            }
        }
    }
}

fn stage(dir: &Path, image: Image, stop: &AtomicBool) -> Result<Asset> {
    if image.width.max(image.height) > 8192 || image.pixels.len() > 48 << 20 {
        return Err(E_INVALIDARG.into());
    }
    let bytes = crate::capture_history::originals::encode_png(&image).map_err(|_| E_FAIL)?;
    if stop.load(Ordering::Acquire) {
        return Err(E_ABORT.into());
    }
    let name = format!("version-{:?}.png", unsafe { CoCreateGuid()? });
    let path = dir.join(&name);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(|_| E_FAIL)?;
    let asset = Asset {
        path,
        name,
        size: (image.width, image.height),
        original: None,
    };
    let result = file.write_all(&bytes);
    drop(file);
    result.map_err(|_| E_FAIL)?;
    Ok(asset)
}

#[derive(Clone)]
struct Target {
    id: u64,
    name: String,
}
impl Target {
    fn matches(&self, step: &SopStep) -> bool {
        self.id == step.id && self.name == step.frame_ref
    }
}
struct Link {
    unit: UnitId,
    target: Target,
    stamp: Stamp,
    latest: Option<Box<Source>>,
    closed: bool,
    // Last committed source-space crop. A second annotation must not shift masks again.
    bounds: [f32; 4],
    base: std::sync::Weak<crate::pixels::Storage>,
}

enum Output {
    Imported(Vec<(String, Asset)>),
    Loaded(Target, Image),
    Synced(UnitId, Asset),
}
#[derive(Default)]
pub(super) struct Transfers {
    assets: Vec<Asset>,
    links: Vec<Link>,
    job: Option<Job<Result<Output>>>,
    opening: Option<(Target, Option<Image>)>,
    importing: bool,
}
impl Transfers {
    pub(super) fn pending(&self) -> bool {
        self.job.is_some()
            || self.opening.is_some()
            || self.links.iter().any(|l| l.latest.is_some())
    }
}

pub(super) unsafe fn drop_files(hwnd: HWND, wp: WPARAM) {
    let paths = crate::desktop::file_drop::take_paths(wp);
    update(|s| {
        s.status = Some("sop-review-import-failed");
        let Ok(paths) = paths else {
            return;
        };
        if s.busy() || s.transfer.pending() || s.doc.steps.len() + paths.len() > MAX_SOP_STEPS {
            return;
        }
        let dir = s.temp_dir.clone();
        let job = Slot::default().start_output("otter-sop-import", move |stop| {
            let _apt = Apartment::new()?;
            let mut imported = Vec::with_capacity(paths.len());
            for path in paths {
                if stop.load(Ordering::Acquire) {
                    return Err(E_ABORT.into());
                }
                let title: String = path
                    .file_stem()
                    .ok_or(E_INVALIDARG)?
                    .to_string_lossy()
                    .chars()
                    .take(128)
                    .collect();
                let image = Image::open_with_cancel(&path, &crate::blur::cancel_check(stop))?;
                imported.push((title, stage(&dir, image, stop)?));
            }
            Ok(Output::Imported(imported))
        });
        if let Ok(job) = job {
            s.transfer.importing = true;
            s.transfer.job = Some(job);
            s.status = Some("sop-review-importing");
        }
    });
    jobs::refresh(hwnd);
}

pub(super) unsafe fn start_link(hwnd: HWND) {
    update(|s| {
        let Some(step) = s.step() else {
            return;
        };
        let target = Target {
            id: step.id,
            name: step.frame_ref.clone(),
        };
        if s.transfer
            .links
            .iter()
            .any(|l| l.target.matches(step) && !l.closed)
            || s.transfer
                .assets
                .iter()
                .any(|a| a.name == step.frame_ref && a.original.is_some())
        {
            s.transfer.opening = Some((target, None));
        } else {
            let (step, dir) = (step.clone(), s.temp_dir.clone());
            let job = Slot::default().start_output("otter-sop-open", move |_| {
                Ok(Output::Loaded(
                    target,
                    export::load_step(&dir, &step).ok_or(E_FAIL)?,
                ))
            });
            s.transfer.job = job.ok();
            if s.transfer.job.is_none() {
                s.status = Some("sop-review-sync-failed");
                return;
            }
        }
        s.status = Some("sop-review-syncing");
    });
    jobs::refresh(hwnd);
}

fn attach(state: &State, target: Target, bounds: [f32; 4]) {
    let c = state.canvas.borrow();
    let link = Link {
        unit: state.unit_id.clone(),
        target,
        stamp: Stamp::geometry(&c),
        base: c
            .editor
            .layers()
            .map(|l| l.base.downgrade())
            .or_else(|| c.image.as_ref().map(|img| img.pixels.downgrade()))
            .unwrap_or_default(),
        latest: None,
        closed: false,
        bounds,
    };
    update(|s| {
        s.transfer.links.retain(|l| l.target.id != link.target.id);
        s.transfer.links.push(link);
    });
}

pub(in crate::desktop) unsafe fn open_pending(app: &mut Application, visible: bool) {
    let Some((hwnd, (target, image))) =
        update(|s| s.transfer.opening.take().map(|p| (s.hwnd, p))).flatten()
    else {
        return;
    };
    let result = (|| -> Result<()> {
        if read(|s| s.doc.steps.iter().any(|step| target.matches(step))) != Some(true) {
            return Err(E_ABORT.into());
        }
        if let Some(unit) = read(|s| {
            s.transfer
                .links
                .iter()
                .find(|l| l.target.name == target.name && !l.closed)
                .map(|l| l.unit.clone())
        })
        .flatten()
        {
            if let Some(pin) = app
                .documents
                .iter()
                .find(|d| d.state.unit_id == unit && d.is_alive())
            {
                let _ = SetForegroundWindow(pin.window.0);
                return Ok(());
            }
        }
        let (doc, bounds) = if let Some(image) = image {
            let bounds = [0., 0., image.width as f32, image.height as f32];
            (
                export::Pin {
                    image,
                    masks: vec![],
                }
                .prepare()?,
                bounds,
            )
        } else {
            read(|s| {
                let source = s
                    .transfer
                    .assets
                    .iter()
                    .find(|a| a.name == target.name)?
                    .original
                    .as_ref()?;
                Some((source.tutorial_pin().ok()?, source.bounds))
            })
            .flatten()
            .ok_or(E_FAIL)?
        };
        let idx = app.documents.len();
        app.add_prepared(vec![doc], visible)?;
        attach(&app.documents.get(idx).ok_or(E_FAIL)?.state, target, bounds);
        Ok(())
    })();
    update(|s| {
        s.status = Some(if result.is_ok() {
            "sop-review-link-ready"
        } else {
            "sop-review-sync-failed"
        })
    });
    jobs::refresh(hwnd);
}

impl Link {
    fn preserves_masks(&self, step: &SopStep, source: &Source, size: (u32, u32)) -> bool {
        if step.masks.is_empty() {
            return true;
        }
        // Crop bounds alone cannot prove a mirror, rotation or layer replacement
        // kept private pixels in place. Only accept a lossless pixel translation.
        if !source.tutorial_base().matches_weak(&self.base) {
            return false;
        }
        let [x, y, w, h] = source.bounds;
        let [ox, oy, ow, oh] = self.bounds;
        let (dx, dy) = (ox - x, oy - y);
        (ow, oh) == (step.frame_size.0 as f32, step.frame_size.1 as f32)
            && (w, h) == (size.0 as f32, size.1 as f32)
            && dx.fract() == 0.
            && dy.fract() == 0.
            && step.masks.iter().all(|r| {
                r.x as f32 + dx >= 0.
                    && r.y as f32 + dy >= 0.
                    && r.right() as f32 + dx <= w
                    && r.bottom() as f32 + dy <= h
            })
    }

    fn observe(&mut self, state: &State, closed: bool) -> bool {
        self.closed = closed;
        if self.stamp.matches(&state.canvas.borrow(), None) {
            return false;
        }
        let Some(source) = Source::tutorial_capture(state) else {
            return false;
        };
        self.stamp = Stamp::geometry(&state.canvas.borrow());
        self.latest = Some(Box::new(source));
        true
    }
}

/// Observe before dead windows are removed. A last committed change travels
/// with the snapshot even if Esc destroys the window before the worker runs.
pub(in crate::desktop) unsafe fn observe(app: &Application) {
    let changed = update(|s| {
        let mut changed = false;
        for link in &mut s.transfer.links {
            if link.closed {
                continue;
            }
            if !s.doc.steps.iter().any(|step| link.target.matches(step)) {
                link.closed = true;
                link.latest = None;
                continue;
            }
            if let Some(d) = app.documents.iter().find(|d| d.state.unit_id == link.unit) {
                changed |= link.observe(&d.state, !d.is_alive());
            } else {
                link.closed = true;
            }
        }
        if !s.transfer.pending() {
            s.transfer.links.retain(|l| !l.closed);
        }
        changed.then_some(s.hwnd)
    })
    .flatten();
    if let Some(hwnd) = changed {
        jobs::refresh(hwnd);
    }
}

fn apply(s: &mut ReviewState, output: Output) -> bool {
    match output {
        Output::Loaded(target, image) => s.transfer.opening = Some((target, Some(image))),
        Output::Imported(frames) => {
            let first = s.doc.steps.len();
            if first + frames.len() > MAX_SOP_STEPS {
                s.status = Some("sop-review-import-failed");
                return false;
            }
            s.push_undo((s.doc.clone(), s.selected));
            for (title, asset) in frames {
                let (w, h) = asset.size;
                s.doc.push(
                    title,
                    "",
                    asset.name.clone(),
                    asset.size,
                    (w / 2, h / 2),
                    None,
                    StepCropMode::Full,
                );
                s.doc.steps.last_mut().unwrap().marked = false;
                s.transfer.assets.push(asset);
            }
            s.select(first);
            return true;
        }
        Output::Synced(unit, asset) => {
            let Some(i) = s.transfer.links.iter().position(|l| l.unit == unit) else {
                return false;
            };
            let Some(idx) = s
                .doc
                .steps
                .iter()
                .position(|st| s.transfer.links[i].target.matches(st))
            else {
                return false;
            };
            let source = asset.original.as_ref().unwrap();
            if !s.transfer.links[i].preserves_masks(&s.doc.steps[idx], source, asset.size) {
                s.status = Some("sop-review-sync-failed");
                return false;
            }
            s.push_undo((s.doc.clone(), s.selected));
            let step = &mut s.doc.steps[idx];
            let link = &mut s.transfer.links[i];
            let bounds = source.bounds;
            link.base = source.tutorial_base().downgrade();
            transform(step, link.bounds, bounds, asset.size);
            link.bounds = bounds;
            step.frame_ref = asset.name.clone();
            link.target.name = asset.name.clone();
            s.transfer.assets.push(asset);
            s.status = Some("sop-review-synced");
        }
    }
    false
}

pub(super) unsafe fn poll(hwnd: HWND) {
    let switched = update(|s| {
        if s.busy() || s.press.is_some() {
            return false;
        }
        let mut switched = false;
        if let Some(done) = s.transfer.job.as_mut().and_then(Job::poll) {
            s.transfer.job = None;
            let importing = std::mem::take(&mut s.transfer.importing);
            match done {
                Ok(Ok(output)) => switched = apply(s, output),
                _ => {
                    s.status = Some(if importing {
                        "sop-review-import-failed"
                    } else {
                        "sop-review-sync-failed"
                    })
                }
            }
            s.transfer.assets.retain(|a| {
                s.doc.steps.iter().any(|st| st.frame_ref == a.name) || s.history.references(&a.name)
            });
        }
        if s.transfer.job.is_none() {
            if let Some(link) = s.transfer.links.iter_mut().find(|l| l.latest.is_some()) {
                let source = link.latest.take().unwrap();
                let unit = link.unit.clone();
                let dir = s.temp_dir.clone();
                s.transfer.job = Slot::default()
                    .start_output("otter-sop-sync", move |stop| {
                        let image = source.compose(stop)?;
                        let mut asset = stage(&dir, image, stop)?;
                        asset.original = Some(source);
                        Ok(Output::Synced(unit, asset))
                    })
                    .ok();
                s.status = Some(if s.transfer.job.is_some() {
                    "sop-review-syncing"
                } else {
                    "sop-review-sync-failed"
                });
            }
        }
        switched
    });
    if switched == Some(true) {
        let _ = SetFocus(Some(hwnd));
        fields::sync(false);
    }
}

fn transform(step: &mut SopStep, old: [f32; 4], new: [f32; 4], size: (u32, u32)) {
    let (w, h) = size;
    let map = |v: u32, i: usize, from: u32, to: u32| {
        ((old[i] - new[i] + v as f32 * old[i + 2] / from as f32) * to as f32 / new[i + 2]).round()
            as i64
    };
    let x = |v| map(v, 0, step.frame_size.0, w);
    let y = |v| map(v, 1, step.frame_size.1, h);
    let clip = |r: SopRect| {
        let left = x(r.x).clamp(0, w as i64) as u32;
        let top = y(r.y).clamp(0, h as i64) as u32;
        let right = x(r.right()).clamp(0, w as i64) as u32;
        let bottom = y(r.bottom()).clamp(0, h as i64) as u32;
        (right > left && bottom > top).then(|| SopRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    };
    let (cx, cy) = (x(step.click_pt.0), y(step.click_pt.1));
    if cx < 0 || cy < 0 || cx >= w as i64 || cy >= h as i64 {
        step.marked = false;
        step.crop_mode = StepCropMode::Full;
    }
    step.click_pt = (
        cx.clamp(0, w as i64 - 1) as u32,
        cy.clamp(0, h as i64 - 1) as u32,
    );
    step.control_box = step.control_box.and_then(clip);
    step.masks = step.masks.iter().copied().filter_map(clip).collect();
    step.frame_size = size;
}
