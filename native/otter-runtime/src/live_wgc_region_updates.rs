//! Coalesce positively identified out-of-region monitor updates before GPU extraction.
//! WGC has no lossless sequence counter. Hints may delay a copy, never replace its pixels.
use super::{latest_frame, lifetime, pending, same_size, Error, Session, SizeInt32};
use crate::capture_readback::Region;
use std::time::{Duration, Instant};
use windows::Graphics::{
    Capture::{Direct3D11CaptureFrame, GraphicsCaptureDirtyRegionMode as Mode},
    RectInt32,
};

const MAX_RECTS: usize = 64;
const MAX_GAP_100NS: i64 = 400_000;
const MAX_HOLD: Duration = Duration::from_millis(100);

pub(super) struct Policy {
    region: Region,
    previous: Option<(u64, i64)>,
}

impl Policy {
    // Called only for monitor items. Never enable ReportAndRender: its surface can be partial.
    pub(super) fn monitor(session: &Session) -> Option<Self> {
        let region = session.region?;
        Self::for_mode(
            region,
            session.resources.session.as_ref()?.DirtyRegionMode().ok(),
        )
    }

    fn for_mode(region: Region, mode: Option<Mode>) -> Option<Self> {
        (mode == Some(Mode::ReportOnly)).then_some(Self {
            region,
            previous: None,
        })
    }

    fn defer(
        &mut self,
        single: bool,
        arrivals: u64,
        captured: Option<i64>,
        outside: impl FnOnce(Region) -> bool,
    ) -> bool {
        let Some(time) = captured.filter(|t| *t > 0) else {
            self.previous = None;
            return false;
        };
        let previous = self.previous.replace((arrivals, time));
        single
            && previous.is_some_and(|(count, last)| {
                count.checked_add(1) == Some(arrivals)
                    && (1..=MAX_GAP_100NS).contains(&(time - last))
            })
            && outside(self.region)
    }
}

// Missing/empty/malformed hints are not proof that the region is unchanged.
fn outside(frame: &Direct3D11CaptureFrame, region: Region, size: SizeInt32) -> bool {
    if frame.DirtyRegionMode().ok() != Some(Mode::ReportOnly) {
        return false;
    }
    let Ok(rects) = frame.DirtyRegions() else {
        return false;
    };
    read_rects(region, size, rects.Size().ok(), |buffer| {
        rects.GetMany(0, buffer).ok()
    })
}

fn read_rects(
    region: Region,
    size: SizeInt32,
    count: Option<u32>,
    read: impl FnOnce(&mut [RectInt32]) -> Option<u32>,
) -> bool {
    let Some(count) = count.filter(|n| (1..=MAX_RECTS as u32).contains(n)) else {
        return false;
    };
    let mut buffer = [RectInt32::default(); MAX_RECTS];
    let rects = &mut buffer[..count as usize];
    if read(rects) != Some(count) {
        return false;
    }
    // The local crop was bounds-checked at pool creation; validate every external rectangle.
    rects.iter().all(|r| {
        let (Some(right), Some(bottom)) = (r.X.checked_add(r.Width), r.Y.checked_add(r.Height))
        else {
            return false;
        };
        r.X >= 0
            && r.Y >= 0
            && r.Width > 0
            && r.Height > 0
            && right <= size.Width
            && bottom <= size.Height
            && (right as u32 <= region.left
                || bottom as u32 <= region.top
                || r.X as u32 >= region.left + region.width
                || r.Y as u32 >= region.top + region.height)
    })
}

impl Session {
    pub(super) fn acquire_latest(
        &mut self,
        validate: &mut dyn FnMut() -> bool,
    ) -> Result<lifetime::Frame, Error> {
        let pool = self.resources.pool.as_ref().ok_or(Error::Cancelled)?;
        collect(
            Instant::now,
            |deadline| {
                if !self.frames.has_consumers() {
                    return Err(Error::NoConsumers);
                }
                match deadline {
                    Some(until) => self.signal.wait_until(&self.receiver, until),
                    None => self.signal.wait(&self.receiver),
                }
            },
            || Ok(pending(pool.TryGetNextFrame())?.map(lifetime::Frame)),
            |frame, single| {
                let Some(policy) = &mut self.region_updates else {
                    return Ok(false);
                };
                self.signal.check()?;
                let defer = policy.defer(
                    single,
                    self.signal.arrivals(),
                    frame.0.SystemRelativeTime().ok().map(|t| t.Duration),
                    |region| outside(&frame.0, region, self.size),
                );
                if defer {
                    if !validate() {
                        return Err(Error::TargetChanged);
                    }
                    if let Some(selection) = &self.selection {
                        selection.validate()?;
                    }
                    if !same_size(self.size, frame.0.ContentSize()?) {
                        return Err(Error::Resized);
                    }
                }
                Ok(defer)
            },
        )
    }
}

// At most one of the two pool slots is retained across waits. The deadline never
// slides; even if WGC stops notifying, the latest real guard goes through the
// ordinary validation/copy/stamp path. Errors drop it before session shutdown.
fn collect<T>(
    now: impl Fn() -> Instant,
    mut wait: impl FnMut(Option<Instant>) -> Result<(), Error>,
    mut read: impl FnMut() -> Result<Option<T>, Error>,
    mut defer: impl FnMut(&T, bool) -> Result<bool, Error>,
) -> Result<T, Error> {
    let mut held = None;
    let mut deadline = None;
    loop {
        wait(deadline)?;
        let expired = deadline.is_some_and(|until| now() >= until);
        let Some((frame, single)) = latest_frame(&mut held, &mut read)? else {
            if expired {
                return Ok(held.expect("deadline requires a retained frame"));
            }
            continue;
        };
        if !defer(&frame, single && !expired)? {
            return Ok(frame);
        }
        held = Some(frame);
        deadline.get_or_insert_with(|| now() + MAX_HOLD);
    }
}

#[cfg(test)]
#[path = "live_wgc_region_updates_tests.rs"]
mod tests;
