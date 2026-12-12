//! Capture provenance only. It does not authorize disclosure, attest redaction,
//! or describe a whiteboard revision. No constructor accepts a delivered texture.
use super::{snapshot_checked, Error, Session, Texture};
use crate::{capture_target::Target, live_frames::Source};
use std::sync::Arc;
use windows::Win32::{Foundation::RECT, System::Performance::*};

// Prepare-only monitor adapter. No capture-start operation or frame export.
#[allow(dead_code)]
#[path = "live_wgc_monitor_gate.rs"]
mod monitor_gate;
pub use monitor_gate::reader::Picker as MonitorPicker;

pub struct Selection {
    target: Target,
    track: Track,
}
impl Selection {
    pub(super) fn validate(&self) -> Result<(), Error> {
        self.target.validate().map_err(|_| Error::TargetChanged)
    }

    /// Called after the local region presentation binding succeeds, before WGC starts.
    pub fn confirm(screen: RECT) -> Result<Self, Error> {
        let target = Target::resolve(screen).map_err(|_| Error::TargetChanged)?;
        let after = confirmation_boundary()?;
        Ok(Self {
            target,
            track: Track::new(screen, after),
        })
    }
}
pub fn confirmation_boundary() -> Result<i64, Error> {
    let (mut count, mut frequency) = (0, 0);
    unsafe {
        QueryPerformanceFrequency(&mut frequency)?;
        QueryPerformanceCounter(&mut count)?;
    }
    qpc_boundary(count, frequency).ok_or(Error::Unsupported)
}
// WGC SystemRelativeTime is in QPC-derived 100ns units. Round confirmation
// up and require strictly later, never admit the ambiguous boundary tick.
fn qpc_boundary(count: i64, frequency: i64) -> Option<i64> {
    if count < 0 || frequency <= 0 {
        return None;
    }
    ((i128::from(count) * 10_000_000 + i128::from(frequency - 1)) / i128::from(frequency))
        .try_into()
        .ok()
}
struct Generation {
    screen: RECT,
}
#[derive(Clone)]
pub struct Stamp {
    generation: Arc<Generation>,
    captured: i64,
}
/// Development fixtures only; never enter WGC or use the system clock.
#[cfg(feature = "test-support")]
pub struct SyntheticRegion(Track);
#[cfg(feature = "test-support")]
impl SyntheticRegion {
    pub fn new(screen: RECT) -> Self {
        Self(Track::new(screen, 0))
    }
    pub fn sample(&mut self, mut texture: Texture, time: i64) -> Texture {
        texture.region_stamp = self.0.stamp(Some(time));
        texture
    }
}
impl Stamp {
    pub fn screen(&self) -> RECT {
        self.generation.screen
    }
    pub fn captured_100ns(&self) -> i64 {
        self.captured
    }
    pub fn same_selection(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.generation, &other.generation)
    }
}
struct Track {
    generation: Arc<Generation>,
    last: i64,
}
impl Track {
    fn new(screen: RECT, after: i64) -> Self {
        Self {
            generation: Arc::new(Generation { screen }),
            last: after,
        }
    }
    fn stamp(&mut self, captured: Option<i64>) -> Option<Stamp> {
        let captured = captured.filter(|v| *v > self.last)?;
        self.last = captured;
        Some(Stamp {
            generation: self.generation.clone(),
            captured,
        })
    }
}
impl Session {
    pub fn confirmed_region(
        selection: Selection,
        frames: Arc<Source<Texture>>,
    ) -> Result<Self, Error> {
        let target = &selection.target;
        selection.validate()?;
        let mut session = Self::monitor_region(target.monitor(), target.region(), frames)?;
        session.selection = Some(selection);
        Ok(session)
    }
}
// Single writer, only at acquisition. Buffer recycling never recycles a stamp.
// Ordinary local preview can keep an unstamped frame; it is not evidence.
pub(super) fn snapshot<T>(
    selection: Option<&mut Selection>,
    timestamp: impl FnOnce() -> Option<i64>,
    validate: &mut dyn FnMut() -> bool,
    copy: impl FnOnce() -> Result<T, Error>,
) -> Result<(T, Option<Stamp>), Error> {
    let Some(selection) = selection else {
        return Ok((snapshot_checked(validate, copy)?, None));
    };
    checked(
        &mut selection.track,
        timestamp(),
        &mut || validate() && selection.target.validate().is_ok(),
        copy,
    )
}
fn checked<T>(
    track: &mut Track,
    time: Option<i64>,
    valid: &mut dyn FnMut() -> bool,
    copy: impl FnOnce() -> Result<T, Error>,
) -> Result<(T, Option<Stamp>), Error> {
    let pixels = snapshot_checked(valid, copy)?;
    Ok((pixels, track.stamp(time)))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_new_region_copies_carry_their_selection_and_capture_time() {
        let screen = RECT {
            left: -9,
            top: 5,
            right: -7,
            bottom: 6,
        };
        assert_eq!(qpc_boundary(1, 3), Some(3_333_334));
        let mut track = Track::new(screen, 11);
        let mut inbox = Vec::new();
        for (time, pixel, accepted) in [
            (None, 1, false),
            (Some(10), 2, false),
            (Some(11), 3, false),
            (Some(12), 4, true),
            (Some(12), 5, false),
            (Some(11), 6, false),
            (Some(14), 7, true),
        ] {
            let (tile, proof) = checked(&mut track, time, &mut || true, || Ok([pixel; 2])).unwrap();
            assert_eq!(proof.is_some(), accepted);
            if let Some(proof) = proof {
                inbox.push((tile, proof));
            }
        }
        assert_eq!((inbox[0].0, inbox[1].0), ([4; 2], [7; 2]));
        let a = &inbox[0].1;
        assert_eq!((a.screen(), a.captured_100ns()), (screen, 12));
        assert!(a.same_selection(&inbox[1].1));
        let mut next = Track::new(screen, 15);
        let mut checks = [true, false].into_iter();
        assert!(matches!(
            checked(&mut next, Some(16), &mut || checks.next().unwrap(), || Ok(
                [8; 2]
            )),
            Err(Error::TargetChanged)
        ));
        let (_, b) = checked(&mut next, Some(17), &mut || true, || Ok([9; 2])).unwrap();
        assert!(!a.same_selection(&b.unwrap()));
        let (_, none) = snapshot(
            None,
            || panic!("not a confirmed region"),
            &mut || true,
            || Ok([0; 2]),
        )
        .unwrap();
        assert!(none.is_none());
    }
}
