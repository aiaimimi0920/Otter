//! Closed windows give up only their workers, never the HWND or State.
use super::*;
use crate::{blur_job, desktop, erase_job, flip_job, resize_job};
use std::time::{Duration, Instant};
#[path = "application_output_retirement.rs"]
mod output;

#[derive(Default)]
pub(super) struct Retired {
    raster: Vec<Jobs>,
    output: output::Retired,
    opens: Vec<desktop::open_job::OpenWorker>,
}

struct Jobs {
    blur: blur_job::Job,
    spotlight_blur: blur_job::Job,
    erase: erase_job::Job,
    flip: flip_job::Job,
    resize: resize_job::Job,
    rasterize: Option<desktop::rasterize_input::Job>,
    crop: Option<desktop::crop_apply::Job>,
    translation: desktop::translation_bake_job::Owner,
}

impl Application {
    pub(super) unsafe fn pump_outputs(&self) {
        if !self.modals.blocked() {
            desktop::loom_mcp_pointer_prompt::pump(&self.documents, || {
                self.chrome.selected_units().unwrap_or_default()
            })
        }
        self.frozen_library.borrow().workers.reap();
        for doc in &self.documents {
            doc.state.pin_print_worker.reap();
            doc.state.loom_mcp_worker.reap();
            doc.state.pin_ai_spatial.borrow().worker.reap();
        }
    }
    pub(in crate::desktop) fn bind_archive_profile(&self, root: Option<&std::path::Path>) {
        self.retired_edits.archive().borrow_mut().bind_profile(root);
    }
    pub(super) fn reap_retired_edits(&mut self) {
        let waiting = (self.exit_requested.get() || self.checkpoint_exit_waiting())
            && !self.retired_edits.outputs_settled();
        self.retired_edits.reap();
        if waiting && self.retired_edits.outputs_settled() {
            // Exit is checked before retirement in the pump. The last worker
            // also removes its deadline; explicitly wake the next exit turn.
            self.execution_wake.callback()();
        }
    }
}

impl Jobs {
    fn busy(&mut self) -> bool {
        self.blur.is_busy()
            || self.spotlight_blur.is_busy()
            || self.erase.is_busy()
            || self.flip.is_busy()
            || self.resize.is_busy()
            || self.rasterize.is_some()
            || self.crop.is_some()
            || !self.translation.reap_retired()
    }

    fn reap(&mut self) {
        // A cancelled blur or erase can return None even after joining.
        // Capacity is released by actual owner state, not by a result.
        let _ = self.blur.poll();
        let _ = self.spotlight_blur.poll();
        let _ = self.erase.poll();
        let _ = self.flip.poll();
        let _ = self.resize.poll();
        if self.rasterize.as_ref().is_some_and(|job| job.is_finished()) {
            self.rasterize = None;
        }
        if self.crop.as_ref().is_some_and(|job| job.is_finished()) {
            self.crop = None;
        }
    }
}

impl Retired {
    pub(super) fn retire_batch_drag(&mut self, job: desktop::drag_batch_prepare::Job) {
        self.output.retire_batch_drag(job);
    }

    pub(super) fn with_archive(archive: desktop::export_image_autosave::Shared) -> Self {
        let mut result = Self::default();
        result.output.archive = archive;
        result
    }
    pub(super) fn archive(&self) -> &desktop::export_image_autosave::Shared {
        &self.output.archive
    }
    pub(super) fn outputs_settled(&self) -> bool {
        self.output.is_empty()
    }
    pub(super) fn take_from(&mut self, state: &State) {
        self.output.take_from(state);
        if let Some(worker) = desktop::open_job::retire(state) {
            if !worker.is_finished() {
                self.opens.push(worker);
            }
        }
        let mut jobs = Jobs {
            blur: state.blur_job.take(),
            spotlight_blur: state.spotlight_blur_job.take(),
            erase: state.erase_job.take(),
            flip: state.flip_job.take(),
            resize: state.resize_job.take(),
            rasterize: state.rasterize_job.take(),
            crop: state.crop_job.take(),
            translation: std::mem::take(&mut state.extension_overlay.borrow_mut().bake),
        };
        jobs.blur.cancel(); // Also drops the pending replacement.
        jobs.spotlight_blur.cancel();
        jobs.erase.cancel();
        jobs.flip.cancel();
        jobs.resize.cancel();
        jobs.translation.revoke();
        if let Some(job) = &jobs.rasterize {
            job.cancel();
        }
        if let Some(job) = &jobs.crop {
            job.cancel();
        }
        jobs.reap();
        if jobs.busy() {
            // Each nonempty entry owns at least one shared edit worker permit.
            self.raster.push(jobs);
        }
    }

    pub(super) fn reap(&mut self) {
        let had_retired =
            !self.raster.is_empty() || !self.output.is_empty() || !self.opens.is_empty();
        self.output.reap();
        self.opens.retain(|worker| !worker.is_finished());
        self.raster.retain_mut(|jobs| {
            jobs.reap();
            jobs.busy()
        });
        if had_retired {
            save_snapshot::images::prune_dead_cache();
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        // The destroyed HWND's timer can no longer signal completion.
        (!self.raster.is_empty() || !self.output.is_empty() || !self.opens.is_empty())
            .then(|| Instant::now() + Duration::from_millis(15))
    }

    pub(super) fn shutdown(&mut self) {
        self.output.shutdown();
        self.opens.clear();
        self.raster.clear(); // Only final process shutdown may wait for the workers.
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "application_edit_retirement_tests.rs"]
mod tests;
