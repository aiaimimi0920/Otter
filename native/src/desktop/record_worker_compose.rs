//! Recording worker frame composition pipeline:
//! 1) Desktop/window base frame, 2) Webcam PiP, 3) World-coord ripples & keycap dodge.
use super::*;
use crate::pixels::Pixels;
use otter_core::{
    record_burnin_model::BurninSnapshot,
    record_burnin_render::composite_with_pip,
    record_follow_cursor::{pack_origin, unpack_origin, FollowCamera},
    record_webcam_pip::{composite_webcam_pip, pip_rect_on_canvas, PipAnchor, PipEdit, PipStyle},
};

pub(super) enum Candidate {
    Window(window_capture::FittedFrame),
    Region(Pixels),
}

pub(super) fn sample_staged(
    next: &mut u64,
    now: u64,
    target: &AtomicU64,
    read: impl FnOnce() -> u64,
) {
    if now >= *next {
        target.store(read(), Ordering::Relaxed);
        *next = now.saturating_add(u64::from(HUD_REFRESH_MS));
    }
}

pub(in crate::desktop::record_entry) struct FrameCompositor {
    clean: Option<Pixels>,
    dirty: bool,
    last_cam_seq: u64,
    last_style: Option<PipStyle>,
    deferred_style: Option<PipStyle>,
    last_vu: u16,
    anchor: PipAnchor,
}

impl Default for FrameCompositor {
    fn default() -> Self {
        Self {
            clean: None,
            dirty: false,
            last_cam_seq: 0,
            last_style: None,
            deferred_style: None,
            last_vu: 0,
            anchor: PipAnchor::default(),
        }
    }
}

impl FrameCompositor {
    pub(super) fn reset(&mut self) {
        self.clean = None;
        self.dirty = false;
        self.last_cam_seq = 0;
        self.last_style = None;
        self.deferred_style = None;
        self.last_vu = 0;
    }

    // Editable video keeps the camera in its own track. Burned-in keycaps must
    // still avoid its recorded position, including during corner transitions.
    pub(super) fn defer_camera(&mut self, style: Option<PipStyle>) -> (f32, f32) {
        if let Some(s) = style {
            if self.deferred_style.is_none() {
                self.anchor = PipAnchor::new(s.corner);
            }
            self.anchor.step(s.corner);
        }
        self.deferred_style = style;
        self.anchor.uv()
    }

    pub(in crate::desktop::record_entry) fn admit_all(
        &mut self,
        px: Pixels,
        size: [u32; 2],
        dpi: f32,
        snap: &BurninSnapshot,
        webcam: Option<(&[u8], u32, u64, PipStyle, u16)>,
    ) -> Option<Pixels> {
        let fresh = !self
            .clean
            .as_ref()
            .is_some_and(|last| last.same_storage(&px));
        if let Some((cam_bgra, cam_side, seq, style, vu)) = webcam {
            if self.last_style.is_none() {
                self.anchor = PipAnchor::new(style.corner);
            }
            let moving = self.anchor.step(style.corner);
            let vu = vu.clamp(180, 480);
            let cam_changed = seq != self.last_cam_seq
                || self.last_style != Some(style)
                || self.last_vu != vu
                || moving;
            if !fresh && !self.dirty && snap.is_empty() && !cam_changed {
                return None;
            }
            let lease = crate::pixels::reserve(px.len())?;
            let mut rendered = px.to_vec();
            composite_webcam_pip(
                &mut rendered,
                size[0],
                size[1],
                dpi,
                cam_bgra,
                cam_side,
                style,
                self.anchor.uv(),
                vu,
            );
            let bounds = pip_rect_on_canvas(size[0], size[1], dpi, style, self.anchor.uv());
            composite_with_pip(
                &mut rendered,
                size[0],
                size[1],
                dpi,
                snap,
                Some((style.corner, bounds)),
            );
            self.clean = Some(px);
            self.dirty = !snap.is_empty();
            self.last_cam_seq = seq;
            self.last_style = Some(style);
            self.last_vu = vu;
            return Some(Pixels::from_reserved(rendered, lease));
        }

        if self.last_style.take().is_some() {
            self.last_cam_seq = 0;
            self.last_vu = 0;
            self.dirty = true;
        }
        if snap.is_empty() {
            if !fresh && !self.dirty {
                return None;
            }
            self.clean = Some(px.clone());
            self.dirty = false;
            return Some(px);
        }
        let lease = crate::pixels::reserve(px.len())?;
        let mut rendered = px.to_vec();
        let obstacle = self.deferred_style.map(|style| {
            let pip = PipEdit::default().placement(size, size, style, self.anchor.uv(), 1.);
            (style.corner, pip.rect)
        });
        composite_with_pip(&mut rendered, size[0], size[1], dpi, snap, obstacle);
        self.clean = Some(px);
        self.dirty = true;
        Some(Pixels::from_reserved(rendered, lease))
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct Stationary(FrameCompositor);

#[cfg(test)]
impl Stationary {
    pub(super) fn admit(
        &mut self,
        px: Pixels,
        size: [u32; 2],
        dpi: f32,
        snap: &BurninSnapshot,
    ) -> Option<Pixels> {
        self.0.admit_all(px, size, dpi, snap, None)
    }
}

pub(in crate::desktop::record_entry) fn current_webcam(
    flags: &Controls,
) -> Option<(
    Arc<otter_media::record_webcam_convert::WebcamFrame>,
    u64,
    PipStyle,
    u16,
)> {
    if !flags.webcam_frame.is_active() {
        return None;
    }
    let (seq, frame) = flags.webcam_frame.latest();
    let frame = frame?;
    let style = flags.pip_style.lock().map(|s| *s).unwrap_or_default();
    let vu = if flags.effective_audio_sources().microphone {
        flags.live_mix.vu()
    } else {
        0
    };
    Some((frame, seq, style, vu))
}

pub(super) fn step_follow_origin(
    cam: &Mutex<FollowCamera>,
    last_step: &Mutex<Instant>,
    flags: &Controls,
    rect: RECT,
) -> [i32; 2] {
    let dt = last_step
        .lock()
        .map(|mut t| {
            let now = Instant::now();
            let d = now.saturating_duration_since(*t).as_secs_f32();
            *t = now;
            d
        })
        .unwrap_or(1.0 / 60.0);
    let cursor = unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt)
            .ok()
            .filter(|_| !flags.burnin.is_excluded_point(pt))
            .map(|()| (pt.x as f32, pt.y as f32))
    };
    let origin = cam
        .lock()
        .map(|mut c| {
            c.locked = flags.follow_locked.load(Ordering::Acquire);
            c.step(cursor, dt)
        })
        .unwrap_or([rect.left, rect.top]);
    flags
        .live_origin
        .store(pack_origin(origin[0], origin[1]), Ordering::Release);
    flags.burnin.set_rect(RECT {
        left: origin[0],
        top: origin[1],
        right: origin[0] + (rect.right - rect.left),
        bottom: origin[1] + (rect.bottom - rect.top),
    });
    origin
}

pub(super) fn admit_candidate_mode(
    compositor: &mut FrameCompositor,
    candidate: Candidate,
    flags: &Controls,
    size: [u32; 2],
    dpi: f32,
    defer_webcam: bool,
    telemetry_ms: Option<u32>,
) -> Option<Pixels> {
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let (px, snap) = match candidate {
        Candidate::Window(frame) => {
            let mut snap = flags.burnin.snapshot_at(now, [0, 0], dpi);
            burnin_hook::BurninBus::fit_snapshot(&mut snap, frame.mapping());
            if let Some(active_ms) = telemetry_ms {
                flags.burnin.flush_telemetry(
                    active_ms,
                    snap.last_cursor,
                    [0, 0],
                    Some(frame.mapping()),
                );
            }
            (frame.into_pixels(), snap)
        }
        Candidate::Region(px) => {
            let origin = unpack_origin(flags.live_origin.load(Ordering::Acquire));
            let snap = flags.burnin.snapshot_at(now, origin, dpi);
            if let Some(active_ms) = telemetry_ms {
                // snapshot_at already subtracted the signed monitor origin.
                flags
                    .burnin
                    .flush_telemetry(active_ms, snap.last_cursor, origin, None);
            }
            (px, snap)
        }
    };
    if defer_webcam {
        return compositor.admit_all(px, size, dpi, &snap, None);
    }
    let camera = current_webcam(flags);
    let webcam = camera
        .as_ref()
        .map(|(frame, seq, style, vu)| (frame.bgra(), frame.side(), *seq, *style, *vu));
    compositor.admit_all(px, size, dpi, &snap, webcam)
}
