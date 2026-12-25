//! Single-owner background sessions with at most one in-flight command; UI cannot accumulate captures, and Drop closes channels/joins.
use super::*;
#[path = "long_capture_active.rs"]
pub mod active;
#[path = "long_capture_detect.rs"]
pub mod detect;
#[path = "long_capture_source.rs"]
pub mod source;
use crate::channel as mpsc;
pub use source::CaptureSource;
use std::{
    sync::{atomic::Ordering, Arc},
    thread::JoinHandle,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchError {
    Busy,
    Stopped,
    Unavailable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub axis: Option<Axis>,
    pub direction: Option<Direction>,
    pub spatial_position: Option<(i64, i64)>,
    pub frame_count: usize,
    pub confirmed_edges: Option<(u32, u32)>,
    pub panoramic: Option<PanoramicStatus>,
}
impl Snapshot {
    pub fn unconfirmed_edges(self) -> bool {
        self.frame_count == 2 && self.spatial_position.is_none() && self.confirmed_edges.is_none()
    }
}
/// The host publishes only after consuming this worker's still-current reply.
pub type Publish = Box<dyn FnOnce() -> Result<(), String> + Send>;
type Export =
    Box<dyn FnOnce(&PanoramicSession, &Arc<AtomicBool>) -> Result<Publish, String> + Send>;
pub enum Completion {
    Prepared(Result<Publish, String>),
    SpatialAppend(Result<SpatialAppend, Error>),
    SpatialCompose(Result<SpatialComposite, Error>),
    SpatialPreview(Result<SpatialComposite, Error>),
    PanoramicPreview(Result<PanoramicMinimap, Error>),
    Append(Result<Append, Error>),
    Compose(Result<Composite, Error>),
    Preview(Result<Composite, Error>),
    WorkerStopped,
    CaptureFailed(String),
}
pub struct Reply {
    pub can_scroll: bool,
    pub can_move: bool,
    pub snapshot: Snapshot,
    pub completion: Completion,
}
enum Command {
    Export(Export),
    MoveCapture((i32, i32)),
    AppendAt(Frame, (i64, i64)),
    Append(Frame),
    Compose,
    ComposeFirst,
    Capture,
    Preview(Option<panoramic_compose::PreviewZoom>),
    ScrollCapture(bool),
    Navigate(Axis, Option<bool>),
    SetPanoramicMode(crate::wave3_prefs::LongCaptureMode),
    SetStickyFilter(bool),
    SetCropMode(crate::wave3_prefs::PanoramicCropMode),
    SetPanoramicPrefs(crate::wave3_prefs::LongCapturePrefs),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Current,
    ScrollForward,
    ScrollBackward,
}
type Capture = Box<dyn CaptureSource>;
pub struct SessionJob {
    sender: Option<mpsc::SyncSender<Command>>,
    receiver: Option<mpsc::Receiver<Reply>>,
    worker: Option<JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
    pending: bool,
    snapshot: Snapshot,
    has_capture: bool,
    has_scroll: bool,
    has_move: bool,
}
impl SessionJob {
    /// Session parameters were admitted on the calling thread; transfer ownership only, without input-pixel copies.
    pub fn start(session: Session) -> std::io::Result<Self> {
        Self::start_inner(session, None)
    }
    /// User-driven recording begins with unknown axes; capture sources gain no wheel-sending capability.
    pub fn start_detecting(
        first: Frame,
        source: impl CaptureSource + 'static,
    ) -> std::io::Result<Self> {
        Self::start_detecting_for(first, source, OutputTarget::Capture)
    }
    pub fn start_detecting_for(
        first: Frame,
        source: impl CaptureSource + 'static,
        output: OutputTarget,
    ) -> std::io::Result<Self> {
        let session = detect::Detect::new(first)
            .with_output(output)
            .map_err(|error| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{error:?}"))
            })?;
        Self::start_active(active::Active::Detecting(session), Some(Box::new(source)))
    }
    pub fn start_panoramic_for(
        first: Frame,
        source: impl CaptureSource + 'static,
        prefs: crate::wave3_prefs::LongCapturePrefs,
        output: OutputTarget,
    ) -> std::io::Result<Self> {
        let session = PanoramicSession::new(first, prefs, output).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{error:?}"))
        })?;
        Self::start_active(active::Active::Panoramic(session), Some(Box::new(source)))
    }
    pub fn set_panoramic_mode(
        &mut self,
        mode: crate::wave3_prefs::LongCaptureMode,
    ) -> Result<(), DispatchError> {
        self.dispatch(Command::SetPanoramicMode(mode))
    }
    pub fn set_sticky_filter(&mut self, enabled: bool) -> Result<(), DispatchError> {
        self.dispatch(Command::SetStickyFilter(enabled))
    }
    pub fn set_panoramic_prefs(
        &mut self,
        prefs: crate::wave3_prefs::LongCapturePrefs,
    ) -> Result<(), DispatchError> {
        self.dispatch(Command::SetPanoramicPrefs(prefs))
    }
    pub fn set_crop_mode(
        &mut self,
        mode: crate::wave3_prefs::PanoramicCropMode,
    ) -> Result<(), DispatchError> {
        self.dispatch(Command::SetCropMode(mode))
    }
    /// Capture sources run only on explicit worker commands; closures must not read mutable UI state.
    pub fn start_with_capture(
        session: Session,
        mut capture: impl FnMut(&AtomicBool) -> Result<Frame, String> + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_inner(
            session,
            Some(Box::new(source::CallbackSource {
                callback: Box::new(move |_, cancel| capture(cancel)),
                scroll: false,
            })),
        )
    }
    pub fn start_with_actions(
        session: Session,
        capture: impl FnMut(CaptureMode, &AtomicBool) -> Result<Frame, String> + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_inner(
            session,
            Some(Box::new(source::CallbackSource {
                callback: Box::new(capture),
                scroll: true,
            })),
        )
    }
    pub fn start_with_source(
        session: Session,
        source: impl CaptureSource + 'static,
    ) -> std::io::Result<Self> {
        Self::start_inner(session, Some(Box::new(source)))
    }
    fn start_inner(session: Session, capture: Option<Capture>) -> std::io::Result<Self> {
        Self::start_active(active::Active::Linear(session), capture)
    }
    fn start_active(session: active::Active, capture: Option<Capture>) -> std::io::Result<Self> {
        let has_capture = capture.is_some();
        let has_scroll = capture.as_ref().is_some_and(|source| source.can_scroll());
        let has_move = capture.as_ref().is_some_and(|source| source.can_move());
        let snapshot = session.snapshot();
        let (sender, commands) = mpsc::sync_channel(1);
        let (results, receiver) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let worker = crate::unwind::spawn_named("otter-long-capture", move || {
            run(session, commands, results, signal, capture)
        })?;
        Ok(Self {
            sender: Some(sender),
            receiver: Some(receiver),
            worker: Some(worker),
            cancel,
            pending: false,
            snapshot,
            has_capture,
            has_scroll,
            has_move,
        })
    }
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot
    }
    pub fn can_scroll(&self) -> bool {
        self.has_scroll
    }
    pub fn can_move(&self) -> bool {
        self.has_move
    }
    pub fn move_capture(&mut self, dx: i32, dy: i32) -> Result<(), DispatchError> {
        if !self.has_move {
            return Err(DispatchError::Unavailable);
        }
        self.dispatch(Command::MoveCapture((dx, dy)))
    }
    pub fn scroll_capture(&mut self, forward: bool) -> Result<(), DispatchError> {
        if !self.has_scroll {
            return Err(DispatchError::Unavailable);
        }
        self.dispatch(Command::ScrollCapture(forward))
    }
    pub fn navigate(&mut self, axis: Axis, forward: bool) -> Result<(), DispatchError> {
        self.navigation_step(axis, Some(forward))
    }
    /// Observe a delayed first paint on the requested axis without re-sending input.
    pub fn observe_navigation(&mut self, axis: Axis) -> Result<(), DispatchError> {
        self.navigation_step(axis, None)
    }
    fn navigation_step(&mut self, axis: Axis, wheel: Option<bool>) -> Result<(), DispatchError> {
        if self.snapshot.panoramic.is_none() {
            return Err(DispatchError::Unavailable);
        }
        self.dispatch(Command::Navigate(axis, wheel))
    }
    pub fn is_finished(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
    }
    pub fn is_pending(&self) -> bool {
        self.pending
    }
    pub fn append(&mut self, frame: Frame) -> Result<(), DispatchError> {
        self.dispatch(Command::Append(frame))
    }
    /// Capture sources already obtained frame; movement stays relative to the last accepted frame, and failure never advances caller references.
    pub fn append_at(&mut self, frame: Frame, movement: (i64, i64)) -> Result<(), DispatchError> {
        self.dispatch(Command::AppendAt(frame, movement))
    }
    pub fn compose(&mut self) -> Result<(), DispatchError> {
        self.dispatch(Command::Compose)
    }
    pub fn export_panorama(
        &mut self,
        prepare: impl FnOnce(&PanoramicSession, &Arc<AtomicBool>) -> Result<Publish, String>
            + Send
            + 'static,
    ) -> Result<(), DispatchError> {
        if self.snapshot.panoramic.is_none() {
            return Err(DispatchError::Unavailable);
        }
        self.dispatch(Command::Export(Box::new(prepare)))
    }
    /// Only after explicit user acceptance: an unconfirmed second frame cannot
    /// be stitched, and the original frame is the sole verified image.
    pub fn compose_first(&mut self) -> Result<(), DispatchError> {
        if !self.snapshot.unconfirmed_edges() {
            return Err(DispatchError::Unavailable);
        }
        self.dispatch(Command::ComposeFirst)
    }
    pub fn preview(&mut self) -> Result<(), DispatchError> {
        self.preview_zoom(None)
    }
    pub fn preview_zoom(
        &mut self,
        zoom: Option<panoramic_compose::PreviewZoom>,
    ) -> Result<(), DispatchError> {
        self.dispatch(Command::Preview(zoom))
    }
    pub fn capture(&mut self) -> Result<(), DispatchError> {
        if !self.has_capture {
            return Err(DispatchError::Unavailable);
        }
        self.dispatch(Command::Capture)
    }
    fn dispatch(&mut self, command: Command) -> Result<(), DispatchError> {
        if self.cancel.load(Ordering::Acquire) || self.sender.is_none() {
            return Err(DispatchError::Stopped);
        }
        if self.pending {
            return Err(DispatchError::Busy);
        }
        match self.sender.as_ref().unwrap().try_send(command) {
            Ok(()) => {
                self.pending = true;
                Ok(())
            }
            Err(mpsc::TrySendError::Full(_)) => Err(DispatchError::Busy),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(DispatchError::Stopped),
        }
    }
    /// Nonblocking consumption of the sole reply. Cancellation closes result channels so late images cannot republish.
    pub fn take_ready(&mut self) -> Option<Reply> {
        if !self.pending || self.cancel.load(Ordering::Acquire) {
            return None;
        }
        let result = self.receiver.as_ref()?.try_recv();
        let reply = match result {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Reply {
                can_scroll: false,
                can_move: false,
                snapshot: self.snapshot,
                completion: Completion::WorkerStopped,
            },
        };
        self.pending = false;
        self.snapshot = reply.snapshot;
        self.has_scroll = reply.can_scroll;
        self.has_move = reply.can_move;
        Some(reply)
    }
    /// Do not wait for workers here; final Drop waits. All in-flight/queued results immediately lose publication channels.
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.sender.take();
        self.receiver.take();
        self.pending = false;
    }
}
impl Drop for SessionJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn snapshot(session: &Session) -> Snapshot {
    Snapshot {
        axis: Some(session.axis()),
        direction: session
            .motion()
            .and_then(|delta| Direction::from_offset(session.axis(), delta)),
        spatial_position: None,
        frame_count: session.frame_count(),
        confirmed_edges: session.confirmed_edges(),
        panoramic: None,
    }
}
fn run(
    mut session: active::Active,
    commands: mpsc::Receiver<Command>,
    results: mpsc::SyncSender<Reply>,
    cancel: Arc<AtomicBool>,
    mut capture: Option<Capture>,
) {
    let mut zoom = None;
    while let Ok(command) = commands.recv() {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let completion = match command {
            Command::MoveCapture(movement) => match capture.as_mut() {
                Some(source) if source.can_move() => {
                    let result = match source.prepare_move(movement, &cancel) {
                        Ok(frame) => session.append_move(
                            frame,
                            (i64::from(movement.0), i64::from(movement.1)),
                            &cancel,
                        ),
                        Err(error) => Completion::CaptureFailed(error),
                    };
                    let accepted = !cancel.load(Ordering::Acquire)
                        && matches!(
                            result,
                            Completion::Append(Ok(Append::Added { .. } | Append::Duplicate))
                                | Completion::SpatialAppend(Ok(
                                    SpatialAppend::Added { .. } | SpatialAppend::Duplicate
                                ))
                        );
                    source.finish_move(accepted);
                    result
                }
                _ => Completion::CaptureFailed("Viewfinder source unavailable".into()),
            },
            Command::AppendAt(frame, movement) => session.append_at(frame, movement, &cancel),
            Command::Append(frame) => session.append(frame, &cancel),
            Command::Compose => session.compose(&cancel),
            Command::Export(prepare) => match &session {
                active::Active::Panoramic(p) => Completion::Prepared(prepare(p, &cancel)),
                _ => Completion::Prepared(Err("Panoramic session unavailable".into())),
            },
            Command::ComposeFirst => match &mut session {
                active::Active::Detecting(detect) => {
                    Completion::Compose(detect.compose_first(&cancel))
                }
                _ => Completion::Compose(Err(Error::UnconfirmedEdges)),
            },
            Command::Preview(request) => {
                zoom = request;
                session.preview_zoom(zoom, &cancel)
            }
            Command::SetPanoramicPrefs(prefs) => {
                if let active::Active::Panoramic(p) = &mut session {
                    p.set_mode(prefs.last_mode);
                    p.set_sticky_enabled(prefs.sticky_filter);
                    p.set_crop_mode(prefs.crop_mode);
                }
                session.preview_zoom(zoom, &cancel)
            }
            Command::SetPanoramicMode(mode) => {
                if let active::Active::Panoramic(p) = &mut session {
                    p.set_mode(mode);
                }
                session.preview_zoom(zoom, &cancel)
            }
            Command::SetStickyFilter(enabled) => {
                if let active::Active::Panoramic(p) = &mut session {
                    p.set_sticky_enabled(enabled);
                }
                session.preview_zoom(zoom, &cancel)
            }
            Command::SetCropMode(mode) => {
                if let active::Active::Panoramic(p) = &mut session {
                    p.set_crop_mode(mode);
                }
                session.preview_zoom(zoom, &cancel)
            }
            Command::Navigate(axis, wheel) => {
                if let Err(error) = session.admit_next() {
                    Completion::SpatialAppend(Err(error))
                } else if let (Some(source), active::Active::Panoramic(p)) =
                    (capture.as_mut(), &mut session)
                {
                    let sample = match wheel {
                        Some(forward) => source.navigate(axis, forward, &cancel),
                        None => source.capture(CaptureMode::Current, &cancel),
                    };
                    match sample {
                        Ok(frame) => Completion::SpatialAppend(p.append_on_axis(
                            frame,
                            (0, 0),
                            Some(axis),
                            &cancel,
                        )),
                        Err(error) => Completion::CaptureFailed(error),
                    }
                } else {
                    Completion::CaptureFailed("Scroll source unavailable".into())
                }
            }
            Command::ScrollCapture(forward) => {
                if let Err(error) = session.admit_next() {
                    Completion::Append(Err(error))
                } else {
                    match capture.as_mut() {
                        Some(source) if source.can_scroll() => match source.capture(
                            if forward {
                                CaptureMode::ScrollForward
                            } else {
                                CaptureMode::ScrollBackward
                            },
                            &cancel,
                        ) {
                            Ok(frame) => session.append(frame, &cancel),
                            Err(error) => Completion::CaptureFailed(error),
                        },
                        _ => Completion::CaptureFailed("Scroll source unavailable".into()),
                    }
                }
            }
            Command::Capture => match capture.as_mut() {
                Some(source) => match source.capture(CaptureMode::Current, &cancel) {
                    Ok(frame) => session.append(frame, &cancel),
                    Err(error) => Completion::CaptureFailed(error),
                },
                None => Completion::CaptureFailed("Capture source unavailable".into()),
            },
        };
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let reply = Reply {
            can_scroll: capture.as_ref().is_some_and(|source| source.can_scroll()),
            can_move: capture.as_ref().is_some_and(|source| source.can_move()),
            snapshot: session.snapshot(),
            completion,
        };
        // Single-in-flight protocols keep result slots empty; nonblocking sends still prevent exit deadlocks from abnormal calls.
        if results.try_send(reply).is_err() {
            break;
        }
    }
}

#[cfg(test)]
#[path = "long_capture_detect_job_tests.rs"]
mod detecting_tests;
#[cfg(test)]
#[path = "long_capture_job_tests.rs"]
mod tests;
