//! Off-thread Tutorial Capture. Control geometry can improve a title or marker, never veto a step.
use super::{
    image::Image,
    sop_capture_hud::Notice,
    sop_capture_session::{ClickEvent, WorkerEvent},
};
use otter_core::{sop_document::SopRect, wave3_prefs::StepCaptureScope};
use otter_runtime::{
    capture_hover_session::Session, capture_uia_probe::Request, capture_wgc,
    live_window_target::Target,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetDesktopWindow, GetShellWindow, GetWindowThreadProcessId, IsWindowVisible,
    WindowFromPoint, GA_ROOT,
};
#[path = "sop_capture_preclick.rs"]
pub(super) mod preclick;
use preclick::Shot;

/// The selector returns physical screen coordinates, innermost first. Clip before
/// translating so even malformed or off-screen bounds cannot wrap into the image.
pub(super) fn relative_control(rects: &[[i32; 4]], frame: RECT) -> Option<SopRect> {
    let mut candidates = rects
        .iter()
        .filter_map(|&[l, t, r, b]| {
            let (x, y) = (l.max(frame.left), t.max(frame.top));
            let width = r.min(frame.right).checked_sub(x)?;
            let height = b.min(frame.bottom).checked_sub(y)?;
            (width > 4 && height > 4).then(|| SopRect {
                x: x.abs_diff(frame.left),
                y: y.abs_diff(frame.top),
                width: width as u32,
                height: height as u32,
            })
        })
        .filter(|r| {
            r.width <= 560
                && r.height <= 340
                && r.width * r.height <= 47600
                && (r.width * 5 / 4 < frame.right.abs_diff(frame.left)
                    || r.height * 5 / 4 < frame.bottom.abs_diff(frame.top))
        });
    let leaf = candidates.next()?;
    // Prefer the enclosing button to an icon/label, but never jump to its toolbar.
    if leaf.height <= 28 {
        if let Some(parent) = candidates.find(|p| {
            p.x <= leaf.x
                && p.y <= leaf.y
                && p.right() >= leaf.right()
                && p.bottom() >= leaf.bottom()
                && p.height >= leaf.height + 4
                && p.height <= (leaf.height * 3).max(44)
                && p.width <= (leaf.width + 96).min(320)
                && p.width <= p.height * 8
        }) {
            return Some(parent);
        }
    }
    Some(leaf)
}

#[derive(Clone)]
pub(super) enum Scope {
    Window(Target),
    Region(RECT),
}
// The selector clips to the virtual desktop. Match that projection exactly, not just
// any larger rectangle behind it, then revalidate the whole WGC target and PID.
fn projected(bounds: RECT, screen: RECT) -> RECT {
    RECT {
        left: bounds.left.max(screen.left),
        top: bounds.top.max(screen.top),
        right: bounds.right.min(screen.right),
        bottom: bounds.bottom.min(screen.bottom),
    }
}
impl Scope {
    pub(super) unsafe fn select() -> Result<Option<Self>, ()> {
        let screen = super::capture_region::release::virtual_screen().map_err(|_| ())?;
        let candidates = super::capture_windows::candidates().map_err(|_| ())?;
        let Some((rect, whole)) =
            super::capture_region::select_tutorial_target(candidates.iter().map(|c| c.0).collect())
                .map_err(|_| ())?
        else {
            return Ok(None);
        };
        dimensions(rect).ok_or(())?;
        if !whole {
            return Ok(Some(Self::Region(rect)));
        }
        let &(bounds, raw, pid) = candidates
            .iter()
            .find(|c| projected(c.0, screen) == rect)
            .ok_or(())?;
        dimensions(bounds).ok_or(())?;
        let hwnd = HWND(raw as *mut _);
        if hwnd == GetShellWindow() || hwnd == GetDesktopWindow() {
            return Err(());
        }
        let target = Target::bind(hwnd).map_err(|_| ())?;
        if target.process_id() != pid || target.frame_bounds().map_err(|_| ())? != bounds {
            return Err(());
        }
        Ok(Some(Self::Window(target)))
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
            // frame_bounds revalidates identity and rejects minimized windows. Do not
            // import the video recorder's extra display-affinity preflight here.
            Self::Window(t) if unsafe { IsWindowVisible(t.hwnd()).as_bool() } => {
                t.frame_bounds().ok()
            }
            Self::Window(_) => None,
            Self::Region(r) => Some(*r),
        }
    }
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn tutorial_matches_only_the_visible_projection_of_a_whole_window() {
    let screen = RECT {
        left: -1920,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let window = RECT {
        left: -1928,
        top: -8,
        right: 0,
        bottom: 1088,
    };
    let picked = RECT { right: 0, ..screen };
    assert_eq!(projected(window, screen), picked);
    assert_ne!(projected(screen, screen), picked);
    assert_eq!(projected(picked, screen), picked);
}
fn dimensions(r: RECT) -> Option<(u32, u32)> {
    let w = r.right.checked_sub(r.left)? as u32;
    let h = r.bottom.checked_sub(r.top)? as u32;
    ((1..=8192).contains(&w)
        && (1..=8192).contains(&h)
        && u64::from(w) * u64::from(h) * 4 <= 48 * 1024 * 1024)
        .then_some((w, h))
}
unsafe fn same_target(ev: &ClickEvent, rect: RECT) -> Result<(), Notice> {
    let hwnd = HWND(ev.hwnd as *mut _);
    let mut pid = 0;
    if ev.scope.bounds() != Some(rect)
        || !contains(rect, ev.pt)
        || !ev.scope.accepts(hwnd, ev.pt)
        || GetAncestor(WindowFromPoint(ev.pt), GA_ROOT) != hwnd
        || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0
        || pid != ev.pid
    {
        return Err(Notice::Target);
    }
    Ok(())
}
type ReadFrame = fn(&Scope, RECT, (u32, u32), &AtomicBool) -> Result<Image, Notice>;

fn snap(
    ev: &ClickEvent,
    hints: Option<&mut Session>,
    cancel: &AtomicBool,
    read_frame: ReadFrame,
) -> Result<(Image, RECT), Notice> {
    let rect = ev.scope.bounds().ok_or(Notice::Target)?;
    let size = dimensions(rect).ok_or(Notice::Target)?;
    if cancel.load(Ordering::Acquire) {
        return Err(Notice::Target);
    }
    unsafe {
        same_target(ev, rect)?;
    }
    if let Some(hints) = hints {
        // Even if the child is busy or cold, a late result from the last click must not match.
        hints.invalidate();
        hints.request(
            Request {
                hwnd: ev.hwnd,
                pid: ev.pid,
                point: [ev.pt.x, ev.pt.y],
            },
            Instant::now(),
        );
    }
    let image = read_frame(&ev.scope, rect, size, cancel)?;
    if cancel.load(Ordering::Acquire) || (image.width, image.height) != size {
        return Err(Notice::Target);
    }
    unsafe {
        same_target(ev, rect)?;
    }
    Ok((image, rect))
}

fn read_pixels(
    scope: &Scope,
    rect: RECT,
    (w, h): (u32, u32),
    cancel: &AtomicBool,
) -> Result<Image, Notice> {
    match scope {
        // Never fall back to a desktop copy for a window-bound tutorial.
        Scope::Window(target) => {
            let f = capture_wgc::window_pbgra(target.hwnd(), cancel).map_err(|_| Notice::Target)?;
            Ok(Image {
                width: f.width,
                height: f.height,
                pixels: f.pixels,
            })
        }
        Scope::Region(_) => super::capture::region(rect.left, rect.top, w as i32, h as i32)
            .map_err(|_| Notice::Target),
    }
}

pub(super) fn run(
    rx: mpsc::Receiver<ClickEvent>,
    tx: mpsc::SyncSender<WorkerEvent>,
    cancel: Arc<AtomicBool>,
    dir: PathBuf,
    zh: bool,
) {
    record(rx, tx, cancel, dir, zh, Session::start, read_pixels);
}

pub(super) fn record(
    rx: mpsc::Receiver<ClickEvent>,
    tx: mpsc::SyncSender<WorkerEvent>,
    cancel: Arc<AtomicBool>,
    dir: PathBuf,
    zh: bool,
    start_hints: fn() -> Option<Session>,
    read_frame: ReadFrame,
) {
    let mut count = 0;
    for ev in rx {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        // No OCR or disk writes until a matching up commits the frozen picture.
        if ev.release.recv().is_err() || cancel.load(Ordering::Acquire) {
            continue;
        }
        let mut hints = None;
        let frame = match &ev.shot {
            // The target can legitimately change, move or close as a result of this click.
            // Its identity was checked before forwarding the press, not against the next page.
            Shot::Before(frozen) => frozen
                .as_ref()
                .map(|f| (f.image.clone(), f.rect))
                .map_err(|e| *e),
            Shot::Snap => {
                hints = start_hints();
                snap(&ev, hints.as_mut(), &cancel, read_frame)
            }
        };
        let (image, rect) = match frame {
            Ok(frame) => frame,
            Err(reason) => {
                if tx.try_send(WorkerEvent::Skipped(reason)).is_err() {
                    break;
                }
                continue;
            }
        };
        if count >= otter_core::sop_document::MAX_SOP_STEPS {
            break;
        }
        let frame_ref = format!("step-{:02}.png", count + 1);
        let Ok(encoded) = crate::capture_history::originals::encode_png(&image) else {
            if tx.try_send(WorkerEvent::Skipped(Notice::Save)).is_err() {
                break;
            }
            continue;
        };
        if cancel.load(Ordering::Acquire) {
            break;
        }
        if std::fs::write(dir.join(&frame_ref), &*encoded).is_err() {
            if tx.try_send(WorkerEvent::Skipped(Notice::Save)).is_err() {
                break;
            }
            continue;
        }
        let click_pt = ((ev.pt.x - rect.left) as u32, (ev.pt.y - rect.top) as u32);
        // No wait or retry. Absent, denied or late geometry falls back to the actual click.
        let control_box = match &ev.shot {
            Shot::Before(frozen) => frozen.as_ref().ok().and_then(|f| f.control),
            Shot::Snap => hints
                .as_mut()
                .and_then(Session::poll)
                .and_then(|rects| relative_control(&rects, rect)),
        };
        let control_box = otter_core::sop_document::focus_control(
            (image.width, image.height),
            click_pt,
            control_box,
        );
        let size = (image.width, image.height);
        let control_box =
            otter_core::sop_document::resolve_control(&image.pixels, size, click_pt, control_box);
        if cancel.load(Ordering::Acquire) {
            break;
        }
        // One OCR pass per shot. If we already have full-frame lines, reuse the
        // one under the pointer instead of starting a second recognizer.
        let (title, original_title, masks) = if ev.auto_mask {
            match otter_media::native_ocr::recognize(size.0, size.1, &image.pixels, zh, &cancel) {
                Ok(doc) => {
                    let (x, y) = (f64::from(click_pt.0), f64::from(click_pt.1));
                    let line = doc.lines.iter().find(|l| {
                        x >= l.left - 3.
                            && x <= l.left + l.width + 3.
                            && y >= l.top - 4.
                            && y <= l.top + l.height + 4.
                            && l.width <= 560.
                    });
                    let (title, original) =
                        masked_label(line.map(|l| l.text.as_str()).unwrap_or_default());
                    (
                        title,
                        original,
                        super::sop_review_export::detected_masks(size, &doc, &cancel).ok(),
                    )
                }
                Err(_) => (draft_label(""), None, None),
            }
        } else {
            (
                ocr_draft_title(
                    &image.pixels,
                    image.width,
                    image.height,
                    control_box,
                    zh,
                    &cancel,
                ),
                None,
                Some(Vec::new()),
            )
        };
        if cancel.load(Ordering::Acquire) {
            break;
        }
        count += 1;
        if tx
            .try_send(WorkerEvent::StepAdded {
                title,
                original_title,
                frame_ref,
                frame_size: (image.width, image.height),
                click_pt,
                control_box,
                crop: ev.crop,
                auto_mask: ev.auto_mask,
                masks,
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
        return draft_label(label);
    }
    fallback.to_owned()
}

fn masked_label(label: &str) -> (String, Option<String>) {
    // Truncating an address before detection can leave a recognizable prefix
    // that no longer matches any sensitive pattern. Keep undo bounded too.
    let mut safe = label.to_owned();
    super::sop_review_export::redact_text(&mut safe);
    let title = draft_label(&safe);
    let original = draft_label(label);
    let changed = title != original;
    (title, changed.then_some(original))
}

#[test]
fn sop_draft_masks_full_ocr_line_before_applying_title_limit() {
    let address = "abcdefghijklmnopqrst@example.com";
    let (title, original) = masked_label(address);
    assert_eq!(title, draft_label("•••"));
    assert_eq!(original, Some(draft_label(address)));
    assert_eq!(masked_label("打开设置"), (draft_label("打开设置"), None));
}

fn draft_label(label: &str) -> String {
    let trimmed: String = label.trim().chars().take(28).collect();
    if trimmed.is_empty() {
        return crate::ui_text::text("sop-step-fallback").to_owned();
    }
    crate::ui_text::format1("sop-hud-click", "label", trimmed.as_str())
}
