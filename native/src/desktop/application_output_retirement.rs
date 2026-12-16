//! Closed windows revoke clipboard and drag publication, but admitted file
//! exports still own their write and report errors without targeting a dead HWND.
use crate::desktop::{copy_job, drag_prepare, export_job, State};

#[derive(Default)]
pub(super) struct Retired {
    jobs: Vec<Job>,
    pub archive: crate::desktop::export_image_autosave::Shared,
}

enum Job {
    AiPath(crate::desktop::ai_clipboard_handoff::Job),
    Copy(copy_job::Job),
    Drag(drag_prepare::Job),
    BatchDrag(crate::desktop::drag_batch_prepare::Job),
    Export(export_job::ExportJob),
    Print(crate::desktop::pin_print_work::WorkerSlot),
    Mcp(crate::desktop::loom_mcp_pointer_prompt::WorkerSlot),
    SpatialImage(crate::desktop::pin_ai_spatial::exec::WorkerSlot),
}

impl Job {
    fn finished(&self) -> bool {
        match self {
            Self::AiPath(job) => job.is_finished(),
            Self::Copy(job) => job.is_finished(),
            Self::Drag(job) => job.is_finished(),
            Self::BatchDrag(job) => job.is_finished(),
            Self::Export(job) => job.is_finished(),
            Self::Print(slot) => {
                slot.reap();
                slot.is_idle()
            }
            Self::Mcp(slot) => {
                slot.reap();
                slot.is_idle()
            }
            Self::SpatialImage(slot) => {
                slot.reap();
                slot.is_idle()
            }
        }
    }

    fn complete(self) {
        if let Self::Export(job) = self {
            if let Err(error) = job.complete() {
                eprintln!("native-retired-export: {error}");
            }
        }
    }
}

impl Retired {
    pub(super) fn retire_batch_drag(&mut self, job: crate::desktop::drag_batch_prepare::Job) {
        job.cancel();
        self.jobs.push(Job::BatchDrag(job));
    }

    pub(super) fn take_from(&mut self, state: &State) {
        // Retain only the slots, never the closing pin's State or HWND.
        // Modal drop has cancelled the jobs; a driver/network call may still
        // be returning, so joining is reserved for reaping or final shutdown.
        if !state.pin_print_worker.is_idle() {
            self.jobs.push(Job::Print(state.pin_print_worker.clone()));
        }
        state.loom_mcp_worker.cancel();
        if !state.loom_mcp_worker.is_idle() {
            self.jobs.push(Job::Mcp(state.loom_mcp_worker.clone()));
        }
        {
            let mut spatial = state.pin_ai_spatial.borrow_mut();
            spatial.running = None;
            if !spatial.worker.is_idle() {
                self.jobs.push(Job::SpatialImage(spatial.worker.clone()));
            }
        }
        if let Some(job) = state.ai_path.take().job {
            job.cancel();
            self.jobs.push(Job::AiPath(job));
        }
        if let Some(copy) = state.copy_job.take() {
            copy.cancel();
            self.jobs.push(Job::Copy(copy));
        }
        if let Some(drag) = state.drag.retire_preparation() {
            self.jobs.push(Job::Drag(drag));
        }
        if let Some(batch) = state.drag.retire_batch_preparation() {
            self.jobs.push(Job::BatchDrag(batch));
        }
        if let Some(export) = state.export.take() {
            self.jobs.push(Job::Export(export));
        }
    }

    pub(super) fn reap(&mut self) {
        self.archive.borrow_mut().pump(false);
        let mut index = 0;
        while index < self.jobs.len() {
            if self.jobs[index].finished() {
                self.jobs.swap_remove(index).complete();
            } else {
                index += 1;
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.jobs.is_empty() && self.archive.try_borrow().is_ok_and(|owner| !owner.busy())
    }

    pub(super) fn shutdown(&mut self) {
        for job in self.jobs.drain(..) {
            job.complete();
        }
        let mut owner = self.archive.borrow_mut();
        owner.pump(true);
        if let Some(error) = owner.error.take() {
            eprintln!("native-archive-retired: {error}");
        }
    }
}
