//! Whole-output admission, not a capture entry point. The platform adapter
//! must install the watch BEFORE enumerating choices, signal disruptions and
//! drop it on observation loss. A later identical enumeration cannot rearm it.
use super::{checked, confirmation_boundary, Error, Stamp, Track};
use crate::tile_outputs::TileOutput;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
#[path = "live_wgc_monitor_observer.rs"]
mod observer;
#[path = "live_wgc_monitor_reader.rs"]
pub(super) mod reader;
#[path = "live_wgc_monitor_route.rs"]
mod route;

#[derive(Clone, PartialEq)]
struct Output {
    id: String,
    bounds: RECT,
    dpi: [u32; 2],
}
impl Output {
    // The catalog must be complete and unambiguous. Tile enumeration alone
    // cannot attest that (it may omit anonymous outputs), nor supply the DPI.
    fn observed(tile: &TileOutput, dpi: [u32; 2]) -> Option<Self> {
        let hash = tile.output_id.strip_prefix("monitor-")?;
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) || dpi.contains(&0) {
            return None;
        }
        let bounds = RECT {
            left: tile.x,
            top: tile.y,
            right: tile.x.checked_add(i32::try_from(tile.width).ok()?)?,
            bottom: tile.y.checked_add(i32::try_from(tile.height).ok()?)?,
        };
        crate::capture_target::dimensions(bounds).ok()?;
        Some(Self {
            id: tile.output_id.clone(),
            bounds,
            dpi,
        })
    }
}
struct Watch(Arc<AtomicBool>);
struct BeforeChoice(Arc<AtomicBool>);
struct Choice(BeforeChoice, Output);
impl Watch {
    fn begin() -> (Self, BeforeChoice) {
        let valid = Arc::new(AtomicBool::new(true));
        (Self(valid.clone()), BeforeChoice(valid))
    }
    fn invalidate(&self) {
        self.0.store(false, Ordering::Release);
    }
    fn message(&self, msg: u32) {
        if matches!(
            msg,
            WM_DEVICECHANGE
                | WM_DISPLAYCHANGE
                | WM_DPICHANGED
                | WM_SETTINGCHANGE
                | WM_POWERBROADCAST
                | WM_NCDESTROY
        ) {
            self.invalidate();
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.invalidate();
    }
}
impl BeforeChoice {
    fn choose(self, output: Option<Output>) -> Option<Choice> {
        let output = output?;
        self.0
            .load(Ordering::Acquire)
            .then_some(Choice(self, output))
    }
}
impl Choice {
    fn confirm(self, current: Option<&Output>) -> Option<Confirmed> {
        self.confirm_at(current, confirmation_boundary().ok()?)
    }
    fn confirm_at(self, current: Option<&Output>, after: i64) -> Option<Confirmed> {
        let Self(before, output) = self;
        if current != Some(&output) || after < 0 || !before.0.load(Ordering::Acquire) {
            return None;
        }
        Some(Confirmed {
            track: Track::new(output.bounds, after),
            valid: before.0,
            output,
        })
    }
}
struct Confirmed {
    track: Track,
    valid: Arc<AtomicBool>,
    output: Output,
}
struct Tile<T> {
    pixels: T,
    stamp: Stamp,
    valid: Arc<AtomicBool>,
}
impl Confirmed {
    // `observe` must resolve the actual WGC item's physical target, not infer
    // identity from texture dimensions. The monitor reader owns that lookup.
    fn copy<T>(
        &mut self,
        time: Option<i64>,
        mut observe: impl FnMut() -> Option<Output>,
        copy: impl FnOnce() -> Result<T, Error>,
    ) -> Result<Tile<T>, Error> {
        let result = (|| {
            let time = time
                .filter(|t| *t > self.track.last)
                .ok_or(Error::TargetChanged)?;
            let (pixels, stamp) = checked(
                &mut self.track,
                Some(time),
                &mut || {
                    self.valid.load(Ordering::Acquire)
                        && observe().as_ref() == Some(&self.output)
                        && self.valid.load(Ordering::Acquire)
                },
                copy,
            )?;
            Ok(Tile {
                pixels,
                stamp: stamp.ok_or(Error::TargetChanged)?,
                valid: self.valid.clone(),
            })
        })();
        if result.is_err() {
            self.valid.store(false, Ordering::Release);
        }
        result
    }
    fn local_pixels<'a, T>(&self, tile: &'a Tile<T>) -> Option<&'a T> {
        (Arc::ptr_eq(&tile.valid, &self.valid)
            && Arc::ptr_eq(&tile.stamp.generation, &self.track.generation)
            && tile.stamp.captured_100ns() == self.track.last
            && self.valid.load(Ordering::Acquire))
        .then_some(&tile.pixels)
    }
}

#[cfg(test)]
#[path = "live_wgc_monitor_gate_tests.rs"]
mod tests;
