//! About-tab download snapshots and the shared D2D/GDI progress band geometry.
use super::{
    preferences_layout::{format_bytes, UpdateUi},
    preferences_paint_tabs_text::rect,
    preferences_theme::px,
};
use crate::app_updater::DownloadBytes;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Download {
    pub(super) version: String,
    bytes: DownloadBytes,
    started: Instant,
}

impl From<&str> for Download {
    fn from(version: &str) -> Self {
        Self {
            version: version.into(),
            bytes: DownloadBytes::default(),
            started: Instant::now(),
        }
    }
}

impl Download {
    pub(super) fn refresh(&mut self, next: DownloadBytes) -> bool {
        let changed = self.bytes != next;
        self.bytes = next;
        // A transfer with a known size does not need frames while stalled.
        changed || next.total.is_none()
    }

    pub(super) fn label(&self) -> String {
        let DownloadBytes { received, total } = self.bytes;
        let Some(total) = total else {
            return if received < 1024 {
                format!("{received} B")
            } else {
                format!("{} ({received} B)", format_bytes(received as u64))
            };
        };
        // Never round an incomplete transfer up to 100%.
        let percent = ((received as f64 * 100.0 / total as f64).round() as u32)
            .min(if received == total { 100 } else { 99 });
        let amounts = if total < 1024 {
            format!("{received} / {total} B")
        } else {
            let (scale, unit) = if total < 1024 * 1024 {
                (1024.0, "KB")
            } else {
                (1048576.0, "MB")
            };
            let n = received as f64 / scale;
            let d = total as f64 / scale;
            if received > 0 && n < 0.05 {
                format!("{} / {d:.1} {unit}", format_bytes(received as u64))
            } else {
                format!("{n:.1} / {d:.1} {unit}")
            }
        };
        format!("{amounts} ({percent}%)")
    }

    fn span(&self, width: i32, elapsed: Duration) -> (i32, i32) {
        if let Some(total) = self.bytes.total {
            let n = self.bytes.received;
            let end = (width as f64 * n as f64 / total as f64).round() as i32;
            return (0, end.min(if n < total { width - 1 } else { width }));
        }
        // A moving segment, not a percentage. Use wall time rather than timer
        // counts so a delayed frame or a tab switch cannot slow down the wave.
        let segment = (width / 4).max(1);
        let phase = elapsed.as_secs_f64() * std::f64::consts::TAU / 2.0;
        let left = ((width - segment) as f64 * (0.5 - phase.cos() * 0.5)).round() as i32;
        (left, left + segment)
    }
}

pub(super) struct Band {
    pub(super) title: RECT,
    pub(super) track: RECT,
    pub(super) label: RECT,
    pub(super) status: RECT,
}

impl Band {
    pub(super) fn new(row: RECT, left: i32, right: i32, dpi: u32) -> Self {
        let centered = |x0, x1, height| {
            let top = row.top + (row.bottom - row.top - height) / 2;
            rect(x0, top, x1, top + height)
        };
        let gap = px(dpi, 10);
        let title = rect(left, row.top, left + px(dpi, 148), row.bottom);
        let status = centered(right - px(dpi, 112), right, px(dpi, 30));
        let label = rect(
            status.left - gap - px(dpi, 186),
            row.top,
            status.left - gap,
            row.bottom,
        );
        let track = centered(title.right + gap, label.left - gap, px(dpi, 6));
        Self {
            title,
            track,
            label,
            status,
        }
    }

    pub(super) fn fill(&self, update: &UpdateUi) -> Option<RECT> {
        let width = self.track.right - self.track.left;
        if width <= 0 {
            return None;
        }
        let (start, end) = match update {
            UpdateUi::Downloading(d) => d.span(width, d.started.elapsed()),
            UpdateUi::ReadyToRestart(_) => (0, width),
            _ => return None,
        };
        (end > start).then_some(RECT {
            left: self.track.left + start,
            right: self.track.left + end,
            ..self.track
        })
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_update_tests.rs"]
mod tests;
