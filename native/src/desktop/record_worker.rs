//! Own both recording clocks and resources on one cancellable worker.
//! Coordinates follow-cursor camera, WGC capture, webcam PiP, and burn-in compositing.
use super::*;
use otter_core::record_follow_cursor::{pack_origin, FollowCamera};

#[path = "record_worker_compose.rs"]
pub(super) mod compose;
#[cfg(test)]
use crate::pixels::Pixels;
use compose::{sample_staged, step_follow_origin, Candidate, FrameCompositor};
#[cfg(test)]
use {compose::Stationary, otter_core::record_burnin_model::BurninSnapshot};
type FrameReader = Box<dyn FnMut(&AtomicBool) -> io::Result<Candidate>>;
type OpenReader = Box<dyn Fn() -> io::Result<FrameReader>>;

fn make_reader_factory(
    rect: RECT,
    w: u32,
    h: u32,
    window: Option<WindowTarget>,
    flags: &Arc<Controls>,
) -> std::result::Result<OpenReader, String> {
    let bus = flags.burnin.clone();
    match window {
        Some(target) => Ok(Box::new(move || {
            let mut source = window_capture::Window::open(target.clone())?;
            let (tracked, bus) = (target.clone(), bus.clone());
            Ok(Box::new(move |stop: &AtomicBool| {
                if let Ok(live_rc) = window_capture::bounds(&tracked) {
                    bus.set_rect(live_rc);
                }
                source
                    .frame([w as u16, h as u16], stop)
                    .map(Candidate::Window)
            }) as FrameReader)
        })),
        None => {
            let region = Target::resolve(rect).map_err(|e| format!("{e:?}"))?;
            let mb = region.monitor_bounds();
            let follow = flags.follow_enabled.load(Ordering::Acquire);
            let cam = Arc::new(Mutex::new(FollowCamera::new(
                [rect.left, rect.top],
                [w, h],
                [mb.left, mb.top, mb.right, mb.bottom],
            )));
            let last_step = Arc::new(Mutex::new(Instant::now()));
            let flags_ref = flags.clone();
            Ok(Box::new(move || {
                let mut source = window_capture::Region::open(region.clone())?;
                let (cam, last_step, flags_ref) =
                    (cam.clone(), last_step.clone(), flags_ref.clone());
                Ok(Box::new(move |stop: &AtomicBool| {
                    if !follow {
                        return source.frame(stop).map(Candidate::Region);
                    }
                    let origin = step_follow_origin(&cam, &last_step, &flags_ref, rect);
                    source.frame_at(Some(origin), stop).map(Candidate::Region)
                }) as FrameReader)
            }))
        }
    }
}

pub(super) fn worker(
    rect: RECT,
    window: Option<WindowTarget>,
    fps: u32,
    flags: Arc<Controls>,
) -> io::Result<CaptureJob<Recording>> {
    CaptureJob::spawn(move |cancel| {
        let _burn = flags.burn.lifetime();
        let _proof = flags.proof.guard();
        let (w, h) =
            otter_runtime::capture_target::dimensions(rect).map_err(|e| format!("{e:?}"))?;
        let size = [
            w.try_into().map_err(|_| "width")?,
            h.try_into().map_err(|_| "height")?,
        ];
        flags
            .live_origin
            .store(pack_origin(rect.left, rect.top), Ordering::Release);
        let open = make_reader_factory(rect, w, h, window, &flags)?;
        if cancel.load(Ordering::Acquire) {
            return Err("recording cancelled".into());
        }
        use otter_runtime::record_session::audio;
        let mut source = source_lifetime::Source::default();
        let sources = flags.effective_audio_sources();
        let direct = flags.direct_mp4.load(Ordering::Acquire);
        let mut sound = audio::Input::open_sources(sources, direct, flags.live_mix.clone())
            .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
        use otter_runtime::record_webp::{MAX_DURATION_MS, MAX_RECORD_BYTES as quota};
        let mut s = if direct {
            Session::direct_mp4_with_fps(
                &std::env::temp_dir(),
                size,
                fps,
                quota,
                0,
                cancel,
                sources.any(),
            )
        } else {
            Session::start(
                &std::env::temp_dir(),
                size,
                fps,
                u64::from(MAX_DURATION_MS),
                quota,
                0,
                cancel,
            )
        }
        .map_err(|e| e.to_string())?;
        let epoch = sound
            .as_ref()
            .map(|_| audio::now())
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(0);
        let (start, dpi_scale, timer) = (
            Instant::now(),
            flags.dpi_scale(),
            otter_runtime::record_session::wait_timer::WaitTimer::new(),
        );
        let mut last_gen = flags.pause.generation();
        let (mut audio_paused, mut next_size_sample) = (false, 0);
        let mut compositor = FrameCompositor::default();
        loop {
            let generation = flags.pause.generation();
            if generation != last_gen {
                last_gen = generation;
                compositor.reset();
            }
            source.retire(generation);
            let tick_start = Instant::now();
            let mut ended = false;
            let stamp = if let Some(a) = &mut sound {
                let (stamp, edges) = {
                    let mut q = flags
                        .edges
                        .lock()
                        .map_err(|_| "record control unavailable")?;
                    (audio::now().map_err(e_str)?, std::mem::take(&mut *q))
                };
                for (time, edge) in edges {
                    let ms = time.max(epoch).saturating_sub(epoch) / 10_000;
                    audio_paused = edge != Edge::Resume;
                    s = s.pause(ms, audio_paused).map_err(|e| e.to_string())?;
                    a.update(time.max(epoch), &mut s, !audio_paused, cancel)
                        .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
                    if edge == Edge::Stop {
                        ended = true;
                        break;
                    }
                }
                stamp
            } else {
                0
            };
            let now = if sound.is_some() {
                stamp
                    .checked_sub(epoch)
                    .ok_or("recording clock regressed")?
                    / 10_000
            } else {
                start.elapsed().as_millis() as u64
            };
            let paused = if sound.is_some() {
                audio_paused
            } else {
                flags.pause.load(Ordering::Acquire)
            };
            s = s.pause(now, paused).map_err(|e| e.to_string())?;
            let done = (if sound.is_some() {
                ended
            } else {
                flags.finish.load(Ordering::Acquire)
            }) || s.at_limit();
            if let Some(a) = &mut sound {
                a.update(stamp, &mut s, !paused && !done, cancel)
                    .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
            }
            if done {
                flags.burn.end();
                drop(_proof);
                let track = sound
                    .map(|a| a.finish(&mut s))
                    .transpose()
                    .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?
                    .flatten();
                return s
                    .finish(now)
                    .map(|r| r.with_audio(track))
                    .map_err(|e| e.to_string());
            }
            let ticket = flags.proof.ticket();
            let previous = s.admitted_frames();
            s = s
                .tick_if(now, || {
                    let valid = || {
                        flags.pause.generation() == generation
                            && !flags.finish.load(Ordering::Acquire)
                            && !cancel.load(Ordering::Acquire)
                    };
                    let Some(polled) =
                        source.poll(generation, valid, &open, |read| read(cancel))?
                    else {
                        return Ok(None);
                    };
                    if sound.is_some()
                        && !flags
                            .edges
                            .lock()
                            .map_err(|_| io::Error::other("record control unavailable"))?
                            .is_empty()
                    {
                        return Ok(None);
                    }
                    Ok(
                        compose::admit_candidate(
                            &mut compositor,
                            polled,
                            &flags,
                            [w, h],
                            dpi_scale,
                        )
                        .filter(|_| valid()),
                    )
                })
                .map_err(|e| e.to_string())?;
            if s.admitted_frames() != previous {
                flags.proof.admitted(ticket);
            }
            if s.admitted_frames() > 0 {
                if let Some(a) = &mut sound {
                    a.first_frame(s.elapsed_ms());
                }
            }
            flags.elapsed.store(s.elapsed_ms(), Ordering::Release);
            sample_staged(&mut next_size_sample, now, &flags.staged, || {
                s.staged_bytes()
            });
            timer
                .wait(Duration::from_millis(s.next_wake_ms()).saturating_sub(tick_start.elapsed()));
        }
    })
}

fn e_str(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
#[path = "record_stationary_burnin_tests.rs"]
mod record_stationary_burnin_tests;
