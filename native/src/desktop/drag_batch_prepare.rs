//! Background batch PNG staging (1..=32 items), stacked preview composition, and STA OLE delivery.
use super::{drag_prepare, drag_preview, drag_stacked_preview, drag_transport};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::Win32::{
    Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ},
    UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
};

const MAX_BATCH: usize = crate::desktop::open_job::MAX_BATCH;

pub(super) struct Ready {
    batch: crate::clipboard_cache::PreparedBatch,
    pub(super) preview: drag_preview::Preview,
}
impl Ready {
    pub(super) fn publish(
        self,
        cancel: &AtomicBool,
    ) -> std::io::Result<(Vec<PathBuf>, drag_preview::Preview, File)> {
        let (paths, lock) = self.batch.commit_drag(cancel)?;
        Ok((paths, self.preview, lock))
    }

    pub(super) fn commit_with_handles(
        self,
        cancel: &AtomicBool,
    ) -> Result<(Vec<PathBuf>, drag_preview::Preview, File, Vec<File>), String> {
        let (paths, preview, cache_lock) =
            self.publish(cancel).map_err(|error| error.to_string())?;
        let mut handles = Vec::with_capacity(paths.len());
        for path in &paths {
            let file = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
                .open(path)
                .map_err(|error| error.to_string())?;
            handles.push(file);
        }
        Ok((paths, preview, cache_lock, handles))
    }
}

type Output = Result<Option<Ready>, String>;

pub(super) struct Job {
    _permit: crate::edit_worker_budget::Permit<'static>,
    worker: Option<JoinHandle<Output>>,
    cancel: Arc<AtomicBool>,
}
impl Job {
    #[cfg(test)]
    pub(super) fn gated(gate: std::sync::mpsc::Receiver<()>) -> (Self, Arc<AtomicBool>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Self {
            _permit: crate::edit_worker_budget::Permit::acquire_output().unwrap(),
            worker: Some(otter_core::unwind::spawn_typed_unnamed(move || {
                gate.recv_timeout(std::time::Duration::from_secs(5))
                    .map_err(|error| error.to_string())?;
                Ok(None)
            })),
            cancel: cancel.clone(),
        };
        (job, cancel)
    }

    pub(super) fn start(inputs: Vec<drag_prepare::Input>) -> Result<Self, String> {
        validate_inputs(&inputs)?;
        let permit = crate::edit_worker_budget::Permit::acquire_output()
            .ok_or("Native output worker limit reached")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let worker = spawn_typed("otter-drag-batch", move || prepare_batch(inputs, &signal))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            _permit: permit,
            worker: Some(worker),
            cancel,
        })
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub(super) fn is_finished(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
    }

    pub(super) fn take_ready(&mut self) -> Option<Output> {
        if !self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
        {
            return None;
        }
        let result = self
            .worker
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("Native batch drag worker panicked".into()));
        Some(if self.cancel.load(Ordering::Acquire) {
            Ok(None)
        } else {
            result
        })
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn validate_inputs(inputs: &[drag_prepare::Input]) -> Result<(), String> {
    let Some(first) = inputs.first().filter(|_| inputs.len() <= MAX_BATCH) else {
        return Err("Invalid native batch drag count".into());
    };
    for input in inputs {
        drag_prepare::validate(input)?;
        if input.root() != first.root() || input.policy() != first.policy() {
            return Err("Mixed cache policy in native batch drag".into());
        }
    }
    Ok(())
}

fn prepare_batch(inputs: Vec<drag_prepare::Input>, cancel: &AtomicBool) -> Output {
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    let total = inputs.len();
    let root = inputs[0].root().to_path_buf();
    let policy = inputs[0].policy();
    let mark = super::export_job::ExportPreference::load(Some(&root))?.mark;
    let mut staged_items = Vec::with_capacity(total);
    let mut previews = Vec::with_capacity(total.min(3));
    for (index, input) in inputs.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        let Some((stem, png, preview)) =
            drag_prepare::encode_for_batch(input, &mark, index < 3, cancel)?
        else {
            return Ok(None);
        };
        staged_items.push((stem, png));
        if let Some(preview) = preview {
            previews.push(preview);
        }
    }
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    let preview =
        drag_stacked_preview::compose(&previews, total).map_err(|error| error.to_string())?;
    let batch =
        crate::clipboard_cache::stage_batch_with_policy(&root, staged_items, cancel, policy)
            .map_err(|error| error.to_string())?;
    if cancel.load(Ordering::Acquire) {
        Ok(None)
    } else {
        Ok(Some(Ready { batch, preview }))
    }
}

/// Keep all handles and the cache lease through OLE and any requested clipboard publication.
pub(super) unsafe fn run_ole_export(
    ready: Ready,
    cancel: Arc<AtomicBool>,
    after_drag: impl FnOnce(&[PathBuf]) -> Result<(), String>,
) -> Result<(), String> {
    run_ole_export_with_dibv5(ready, None, cancel, after_drag).map(|_| ())
}

pub(super) unsafe fn run_ole_export_with_dibv5(
    ready: Ready,
    dibv5: Option<crate::pixels::Pixels>,
    cancel: Arc<AtomicBool>,
    after_drag: impl FnOnce(&[PathBuf]) -> Result<(), String>,
) -> Result<drag_transport::Outcome, String> {
    let (paths, preview, _cache_lock, _handles) = ready.commit_with_handles(&cancel)?;
    if GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 {
        return Ok(drag_transport::Outcome::Cancelled);
    }
    complete_drag(
        drag_transport::drag_export_snapshots_with_dibv5(
            &paths,
            cancel,
            &preview,
            dibv5.as_deref(),
        ),
        &paths,
        after_drag,
    )
}

fn complete_drag(
    result: windows::core::Result<drag_transport::Outcome>,
    paths: &[PathBuf],
    after_drag: impl FnOnce(&[PathBuf]) -> Result<(), String>,
) -> Result<drag_transport::Outcome, String> {
    let outcome = result.map_err(|error| error.to_string())?;
    // A Shift MOVE may remove the source names even while our read handles
    // remain valid. Ctrl+C normally cancels OLE and may publish the intact set.
    if outcome != drag_transport::Outcome::Moved {
        after_drag(paths)?;
    }
    Ok(outcome)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "drag_batch_tests.rs"]
mod tests;
