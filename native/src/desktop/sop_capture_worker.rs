//! Off-thread window capture, PNG temp persistence, privacy evaluation, and WinRT OCR
//! title-drafting helpers for Tutorial Capture (`教程截图`).
use crate::capture_uia_probe::SopProbeOutcome;
use otter_core::sop_document::SopRect;
use std::sync::atomic::AtomicBool;
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PrivacyVerdict {
    Allow(Option<SopRect>),
    Deny,
}

/// Pure privacy-gate evaluator shared by the live worker and deterministic unit tests.
pub(super) fn evaluate_privacy(
    display_affinity: u32,
    probe: &SopProbeOutcome,
    frame_origin: (i32, i32),
    frame_size: (u32, u32),
) -> PrivacyVerdict {
    if display_affinity != WDA_NONE.0 {
        return PrivacyVerdict::Deny;
    }
    match probe {
        SopProbeOutcome::Denied => PrivacyVerdict::Deny,
        SopProbeOutcome::Allowed(rects) => {
            let best = rects.first().and_then(|&[l, t, r, b]| {
                let x0 = l.saturating_sub(frame_origin.0).max(0) as u32;
                let y0 = t.saturating_sub(frame_origin.1).max(0) as u32;
                let x1 = r
                    .saturating_sub(frame_origin.0)
                    .max(0)
                    .min(frame_size.0 as i32) as u32;
                let y1 = b
                    .saturating_sub(frame_origin.1)
                    .max(0)
                    .min(frame_size.1 as i32) as u32;
                (x1 > x0 + 4 && y1 > y0 + 4).then(|| SopRect {
                    x: x0,
                    y: y0,
                    width: x1 - x0,
                    height: y1 - y0,
                })
            });
            PrivacyVerdict::Allow(best)
        }
    }
}

use super::{
    image::Image,
    sop_capture_session::{ClickEvent, WorkerEvent},
};
use crate::capture_uia_probe::{Request, Worker, BUDGET};
use otter_core::wave3_prefs::StepCaptureScope;
use otter_runtime::{capture_wgc, live_window_target::Target};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, mpsc, Arc},
    time::Instant,
};

#[derive(Clone)]
pub(super) enum Scope {
    Window(Target),
    Region(RECT),
}
impl Scope {
    pub(super) unsafe fn select() -> Option<Self> {
        let candidates = super::capture_windows::candidates().ok()?;
        let (rect, whole) =
            super::capture_region::select_record_target(candidates.iter().map(|c| c.0).collect())
                .ok()??;
        dimensions(rect)?;
        if !whole {
            return Some(Self::Region(rect));
        }
        let &(_, raw, pid) = candidates.iter().find(|c| c.0 == rect)?;
        let hwnd = HWND(raw as *mut _);
        if hwnd == GetShellWindow() || hwnd == GetDesktopWindow() {
            return None;
        }
        let target = Target::bind(hwnd).ok()?;
        (target.process_id() == pid && target.frame_bounds().ok()? == rect)
            .then_some(Self::Window(target))
    }
    pub(super) fn kind(&self) -> StepCaptureScope {
        match self {
            Self::Window(_) => StepCaptureScope::Window,
            Self::Region(_) => StepCaptureScope::Region,
        }
    }
    pub(super) fn accepts(&self, hwnd: HWND, p: POINT) -> bool {
        match self {
            Self::Window(t) => t.hwnd() == hwnd,
            Self::Region(r) => contains(*r, p),
        }
    }
    pub(super) fn center(&self) -> Option<POINT> {
        let r = self.bounds()?;
        Some(POINT {
            x: r.left.midpoint(r.right),
            y: r.top.midpoint(r.bottom),
        })
    }
    fn bounds(&self) -> Option<RECT> {
        match self {
            Self::Window(t) => capture_wgc::recording::bounds(t).ok(),
            Self::Region(r) => Some(*r),
        }
    }
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn dimensions(r: RECT) -> Option<(u32, u32)> {
    let w = r.right.checked_sub(r.left)? as u32;
    let h = r.bottom.checked_sub(r.top)? as u32;
    ((1..=8192).contains(&w)
        && (1..=8192).contains(&h)
        && u64::from(w) * u64::from(h) * 4 <= 48 * 1024 * 1024)
        .then_some((w, h))
}
unsafe fn same_target(ev: &ClickEvent, rect: RECT) -> bool {
    let hwnd = HWND(ev.hwnd as *mut _);
    let mut pid = 0;
    let mut affinity = 0;
    ev.scope.bounds() == Some(rect)
        && contains(rect, ev.pt)
        && ev.scope.accepts(hwnd, ev.pt)
        && GetAncestor(WindowFromPoint(ev.pt), GA_ROOT) == hwnd
        && GetWindowThreadProcessId(hwnd, Some(&mut pid)) != 0
        && pid == ev.pid
        && GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok()
        && affinity == WDA_NONE.0
}
// A broken or timed-out pipe may contain a late response. Retire it before the next request.
fn capture(
    ev: &ClickEvent,
    probe: &mut Option<Worker>,
    cancel: &AtomicBool,
) -> Option<(Image, RECT, Option<SopRect>)> {
    let stopped = || cancel.load(Ordering::Acquire);
    let rect = ev.scope.bounds()?;
    let (w, h) = dimensions(rect)?;
    if stopped() || !unsafe { same_target(ev, rect) } {
        return None;
    }
    if probe.is_none() {
        *probe = Some(Worker::start_sop(&stopped).ok()?);
    }
    let request = Request {
        hwnd: ev.hwnd,
        pid: ev.pid,
        point: [ev.pt.x, ev.pt.y],
    };
    let outcome = match probe
        .as_mut()?
        .sample_sop(request, Instant::now() + BUDGET, &stopped)
    {
        Ok(outcome) => outcome,
        Err(_) => {
            probe.take();
            return None;
        }
    };
    let PrivacyVerdict::Allow(control) =
        evaluate_privacy(WDA_NONE.0, &outcome, (rect.left, rect.top), (w, h))
    else {
        return None;
    };
    if stopped() || !unsafe { same_target(ev, rect) } {
        return None;
    }
    let image = match &ev.scope {
        // Never fall back to a desktop copy for a window-bound tutorial.
        Scope::Window(target) => {
            let f = capture_wgc::window_pbgra(target.hwnd(), cancel).ok()?;
            Image {
                width: f.width,
                height: f.height,
                pixels: f.pixels,
            }
        }
        Scope::Region(_) => super::capture::region(rect.left, rect.top, w as i32, h as i32).ok()?,
    };
    if stopped() || (image.width, image.height) != (w, h) || !unsafe { same_target(ev, rect) } {
        return None;
    }
    Some((image, rect, control))
}

pub(super) fn run(
    rx: mpsc::Receiver<ClickEvent>,
    tx: mpsc::Sender<WorkerEvent>,
    cancel: Arc<AtomicBool>,
    dir: PathBuf,
    zh: bool,
) {
    let mut probe = Worker::start_sop(&|| cancel.load(Ordering::Acquire)).ok();
    let mut count = 0;
    for ev in rx {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        if count >= otter_core::sop_document::MAX_SOP_STEPS {
            continue;
        }
        let frame = capture(&ev, &mut probe, &cancel);
        // Capture may start on button down. No OCR or disk writes until a matching up commits it.
        if ev.release.recv().is_err() || cancel.load(Ordering::Acquire) {
            continue;
        }
        let Some((image, rect, control_box)) = frame else {
            let _ = tx.send(WorkerEvent::PrivacyBlocked);
            continue;
        };
        let frame_ref = format!("step-{:02}.png", count + 1);
        let Ok(encoded) = crate::capture_history::originals::encode_png(&image) else {
            let _ = tx.send(WorkerEvent::PrivacyBlocked);
            continue;
        };
        if std::fs::write(dir.join(&frame_ref), &*encoded).is_err() {
            let _ = tx.send(WorkerEvent::PrivacyBlocked);
            continue;
        }
        let title = ocr_draft_title(
            &image.pixels,
            image.width,
            image.height,
            control_box,
            zh,
            &cancel,
        );
        let click_pt = ((ev.pt.x - rect.left) as u32, (ev.pt.y - rect.top) as u32);
        count += 1;
        if tx
            .send(WorkerEvent::StepAdded {
                title,
                frame_ref,
                frame_size: (image.width, image.height),
                click_pt,
                control_box,
                crop: ev.crop,
            })
            .is_err()
        {
            break;
        }
    }
}
pub(super) fn ocr_draft_title(
    bgra: &[u8],
    w: u32,
    h: u32,
    control_box: Option<SopRect>,
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> String {
    let fallback = crate::ui_text::text("sop-step-fallback");
    let Some(r) = control_box else {
        return fallback.to_owned();
    };
    let cw = r.width.min(w.saturating_sub(r.x));
    let ch = r.height.min(h.saturating_sub(r.y));
    if cw < 8 || ch < 8 || cw > 1024 || ch > 256 {
        return fallback.to_owned();
    }
    let mut crop = vec![0u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        let src = ((r.y + y) * w + r.x) as usize * 4;
        let dst = (y * cw) as usize * 4;
        crop[dst..dst + cw as usize * 4].copy_from_slice(&bgra[src..src + cw as usize * 4]);
    }
    if let Ok(doc) = otter_media::native_ocr::recognize(cw, ch, &crop, prefer_zh, cancel) {
        let label = doc.full_text.lines().next().unwrap_or("").trim();
        let trimmed: String = label.chars().take(28).collect();
        if !trimmed.is_empty() {
            return if prefer_zh {
                format!("点击「{trimmed}」")
            } else {
                format!("Click \"{trimmed}\"")
            };
        }
    }
    fallback.to_owned()
}
