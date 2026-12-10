//! Per-pin frame ownership and cancellable replay. No decoder or waiting thread at idle.
use super::pin_anim_player::{COMPLETE, TIMER};
use otter_core::anim_playback_model::Controller;
use otter_media::anim_sequence::{Frame, Sequence};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

pub(super) type Window = Vec<(usize, Frame)>;

pub(super) struct Session {
    pub sequence: Arc<Sequence>,
    pub control: Controller,
    pub hover: bool,
    pub scrub: bool,
    pub badge: Instant,
    pub last: Frame,
    pub timer: Option<Instant>,
    pub frame_due: Option<Instant>,
    pub window: Window,
    pub worker: Option<Replay>,
    pub wanted: Option<(usize, bool)>,
}

impl Session {
    pub(super) fn new(sequence: Sequence) -> Self {
        let control = Controller::new(sequence.len());
        let last = sequence.first();
        Self {
            sequence: Arc::new(sequence),
            control,
            hover: false,
            scrub: false,
            badge: Instant::now() + Duration::from_millis(1200),
            last,
            timer: None,
            frame_due: None,
            window: Vec::new(),
            worker: None,
            wanted: None,
        }
    }

    pub fn hud(&self) -> bool {
        self.hover || !self.control.playing || self.scrub
    }

    #[cfg(test)]
    pub fn timer_armed(&self) -> bool {
        self.timer.is_some()
    }

    pub fn requested(&self) -> Controller {
        let mut control = self.control;
        if let Some((index, _)) = self.wanted {
            control.index = index;
        }
        control
    }

    pub unsafe fn stop_timer(&mut self, hwnd: HWND) {
        self.frame_due = None;
        self.disarm(hwnd);
    }

    pub unsafe fn disarm(&mut self, hwnd: HWND) {
        if self.timer.take().is_some() {
            let _ = KillTimer(Some(hwnd), TIMER);
        }
    }

    pub fn cancel_seek(&mut self) {
        self.wanted = None;
        if let Some(worker) = &self.worker {
            worker.cancel();
        }
    }
}

pub(super) struct Replay {
    pub id: usize,
    pub index: usize,
    cancel: Arc<AtomicBool>,
    output: mpsc::Receiver<Result<Window, String>>,
}
fn next_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Replay {
    #[cfg(test)]
    pub fn completed(index: usize, cancelled: bool, result: Result<Window, String>) -> Self {
        let (send, output) = mpsc::sync_channel(1);
        assert!(send.send(result).is_ok());
        Self {
            id: next_id(),
            index,
            cancel: Arc::new(AtomicBool::new(cancelled)),
            output,
        }
    }
    pub fn start(
        hwnd: HWND,
        sequence: Arc<Sequence>,
        index: usize,
        backwards: bool,
    ) -> Result<Self, String> {
        let permit = crate::edit_worker_budget::Permit::acquire_output()
            .ok_or("Animation replay worker limit reached")?;
        let (send, output) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let raw = hwnd.0 as isize;
        let id = next_id();
        thread::Builder::new()
            .name("otter-pin-animation".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    sequence.replay(index, backwards, &|| stop.load(Ordering::Acquire))
                })
                .map_err(|_| "Animation replay worker panicked".to_owned())
                .and_then(|result| result.map_err(|error| error.to_string()));
                if send.send(result).is_ok() {
                    let _ = unsafe {
                        PostMessageW(Some(HWND(raw as *mut _)), COMPLETE, WPARAM(id), LPARAM(0))
                    };
                }
                drop(permit);
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            id,
            index,
            cancel,
            output,
        })
    }

    pub fn take(&self) -> Option<(bool, Result<Window, String>)> {
        let result = match self.output.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Animation replay channel closed".into()))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }?;
        Some((self.cancel.load(Ordering::Acquire), result))
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        self.cancel();
    }
}
