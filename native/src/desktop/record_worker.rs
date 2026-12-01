//! Own both recording clocks and resources on one cancellable worker.
use super::*;
// Keep the exact transform with the window raster until frame admission.
// The encoder consumes pixels only; the fixed-region source is unchanged.
enum Candidate {
    Window(window_capture::FittedFrame),
    Region(crate::pixels::Pixels),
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
        type Reader = Box<dyn FnMut(&AtomicBool) -> io::Result<Candidate>>;
        let open: Box<dyn Fn() -> io::Result<Reader>> = match window {
            Some(target) => Box::new(move || {
                let mut source = window_capture::Window::open(target.clone())?;
                Ok(Box::new(move |stop: &AtomicBool| {
                    source.frame(size, stop).map(Candidate::Window)
                }) as Reader)
            }),
            None => {
                let region = Target::resolve(rect).map_err(|e| format!("{e:?}"))?;
                Box::new(move || {
                    let mut source = window_capture::Region::open(region.clone())?;
                    Ok(
                        Box::new(move |stop: &AtomicBool| source.frame(stop).map(Candidate::Region))
                            as Reader,
                    )
                })
            }
        };
        let mut source = source_lifetime::Source::default();
        use otter_runtime::record_session::audio;
        let mode = *flags
            .audio
            .lock()
            .map_err(|_| "audio control unavailable")?;
        if cancel.load(Ordering::Acquire) {
            return Err("recording cancelled".into());
        }
        let direct = flags.direct_mp4.load(Ordering::Acquire);
        if direct && (fps != 60 || mode != audio::Source::Silent) {
            return Err("direct MP4 requires silent 60 fps".into());
        }
        let mut sound = audio::open(mode)
            .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
        let epoch = sound
            .as_ref()
            .map(|_| audio::now())
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(0);
        let start = Instant::now();
        let clock = || start.elapsed().as_millis() as u64;
        let mut s = if direct {
            Session::direct_mp4(&std::env::temp_dir(), size, 256 << 20, 0, cancel)
        } else {
            Session::start(
                &std::env::temp_dir(),
                size,
                fps,
                if sound.is_some() {
                    60_000
                } else {
                    u64::from(otter_runtime::record_webp::MAX_DURATION_MS)
                },
                256 << 20,
                0,
                cancel,
            )
        }
        .map_err(|e| e.to_string())?;
        let timer = otter_runtime::record_session::wait_timer::WaitTimer::new();
        let mut audio_paused = false;
        loop {
            let generation = flags.pause.generation();
            source.retire(generation);
            let tick_start = Instant::now();
            let mut ended = false;
            let stamp = if let Some(a) = &mut sound {
                let (stamp, edges) = {
                    let mut q = flags
                        .edges
                        .lock()
                        .map_err(|_| "record control unavailable")?;
                    (
                        audio::now().map_err(|e| e.to_string())?,
                        std::mem::take(&mut *q),
                    )
                };
                for (time, edge) in edges {
                    if edge == Edge::Resume {
                        audio_paused = false;
                        continue;
                    }
                    let ms = time.saturating_sub(epoch) / 10000;
                    s = s.pause(ms, true).map_err(|e| e.to_string())?;
                    a.update(time, s.elapsed_ms(), false, cancel)
                        .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
                    audio_paused = true;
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
                    / 10000
            } else {
                clock()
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
                a.update(stamp, s.elapsed_ms(), !paused && !done, cancel)
                    .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
            }
            if done {
                flags.burn.end();
                drop(_proof);
                let track = sound
                    .map(|a| a.finish(s.presentation_end()))
                    .transpose()
                    .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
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
                    let Some(p) = source.poll(generation, valid, &open, |read| read(cancel))?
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
                        Ok(None)
                    } else {
                        Ok(Some(match p {
                            Candidate::Window(frame) => frame.into_pixels(),
                            Candidate::Region(pixels) => pixels,
                        }))
                    }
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
            flags.staged.store(s.staged_bytes(), Ordering::Relaxed);
            // Bound idle wakeups. Capture time counts toward the next slot.
            timer
                .wait(Duration::from_millis(s.next_wake_ms()).saturating_sub(tick_start.elapsed()));
        }
    })
}
