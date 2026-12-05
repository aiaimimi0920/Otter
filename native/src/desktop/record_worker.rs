//! Own both recording clocks and resources on one cancellable worker.
use super::*;
// Keep the exact transform with the window raster until frame admission.
// The encoder consumes pixels only; the fixed-region source is unchanged.
enum Candidate {
    Window(window_capture::FittedFrame),
    Region(crate::pixels::Pixels),
}

// Direct MP4 asks the filesystem for its current size. Sample in wall time,
// not the stoppable presentation clock, and never catch up missed UI samples.
fn sample_staged(next: &mut u64, now: u64, target: &AtomicU64, read: impl FnOnce() -> u64) {
    if now >= *next {
        target.store(read(), Ordering::Relaxed);
        *next = now.saturating_add(u64::from(HUD_REFRESH_MS));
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
        if mode == audio::Source::Microphone || direct && fps != 60 {
            return Err("unsupported recording configuration".into());
        }
        let mut sound = audio::Input::open(mode, direct)
            .map_err(|e| format!("{}: {e}", ui_text::text("record-audio-error")))?;
        let quota = otter_runtime::record_webp::MAX_RECORD_BYTES;
        let limit_ms = u64::from(otter_runtime::record_webp::MAX_DURATION_MS);
        let mut s = if direct && mode == audio::Source::Loopback {
            Session::loopback_mp4(&std::env::temp_dir(), size, quota, 0, cancel)
        } else if direct {
            Session::direct_mp4(&std::env::temp_dir(), size, quota, 0, cancel)
        } else {
            Session::start(&std::env::temp_dir(), size, fps, limit_ms, quota, 0, cancel)
        }
        .map_err(|e| e.to_string())?;
        let epoch = sound
            .as_ref()
            .map(|_| audio::now())
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(0);
        let start = Instant::now();
        let clock = || start.elapsed().as_millis() as u64;
        let timer = otter_runtime::record_session::wait_timer::WaitTimer::new();
        let mut audio_paused = false;
        let mut next_size_sample = 0;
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
                    let time = time.max(epoch);
                    let ms = time.saturating_sub(epoch) / 10000;
                    audio_paused = edge != Edge::Resume;
                    s = s.pause(ms, audio_paused).map_err(|e| e.to_string())?;
                    a.update(time, &mut s, !audio_paused, cancel)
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
            sample_staged(&mut next_size_sample, now, &flags.staged, || {
                s.staged_bytes()
            });
            // Bound idle wakeups. Capture time counts toward the next slot.
            timer
                .wait(Duration::from_millis(s.next_wake_ms()).saturating_sub(tick_start.elapsed()));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_size_reads_at_hud_rate_even_while_paused_and_never_catches_up() {
        let mut next = 0;
        let bytes = AtomicU64::new(0);
        let mut reads = 0;
        // The worker still handles all 120 ticks, including one second of pause.
        for frame in 0..120 {
            sample_staged(&mut next, frame * 1000 / 60, &bytes, || {
                reads += 1;
                if frame < 60 {
                    frame + 1
                } else {
                    60
                }
            });
        }
        assert_eq!((reads, bytes.load(Ordering::Relaxed)), (20, 60));
        for _ in 0..10 {
            sample_staged(&mut next, 10_000, &bytes, || {
                reads += 1;
                999
            });
        }
        assert_eq!((reads, bytes.load(Ordering::Relaxed)), (21, 999));
    }
}
