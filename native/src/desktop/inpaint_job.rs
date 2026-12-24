//! Interactive gesture state and cancellable background worker for Magic Eraser & 4-stage UI Simplify.
use super::{
    canvas::Canvas,
    silent_capture_job::{Jobs, Ticket},
    State,
};
use crate::{
    editor::{inpaint::InpaintLayer, DocumentStamp, Tool},
    tool_profiles::inpaint::{MagicEraserMode, MagicEraserProfile, SimplifyProfile},
    viewport::Point,
};
use otter_core::{
    magic_inpaint::{inpaint_region, InpaintError, MaskShape},
    pixels::Pixels,
    translation_block_layout::PixelRect,
    ui_simplify::{simplify, OcrWordBox},
};
use std::{cell::RefCell, collections::VecDeque, sync::atomic::Ordering};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::{Foundation::*, Graphics::Gdi::InvalidateRect};

pub(super) const TIMER: usize = 0x4F70;

#[derive(Clone, Debug)]
pub(super) struct Draft {
    pub tool: Tool,
    pub brush_mode: bool,
    pub brush_size: f32,
    pub points: Vec<Point>,
}

enum JobKind {
    Magic(MagicEraserProfile, Option<PixelRect>, Vec<[f32; 2]>),
    Simplify(SimplifyProfile, PixelRect, Vec<OcrWordBox>, bool),
}

struct Outcome {
    refill: Option<(MagicEraserMode, usize)>,
    stamp: DocumentStamp,
    tool: Tool,
    points: Vec<Point>,
    result: Result<InpaintLayer, InpaintError>,
}

struct Pending {
    refill: Option<(MagicEraserMode, usize)>,
    kind: JobKind,
    tool: Tool,
    points: Vec<Point>,
}

thread_local! {
    static JOBS: RefCell<Jobs<Outcome>> = const { RefCell::new(Jobs::new()) };
    // The active worker owns the only image. Queued strokes hold geometry only.
    static QUEUE: RefCell<Option<(HWND,VecDeque<Pending>)>> = const {RefCell::new(None)};
}

pub(super) fn busy() -> bool {
    JOBS.with_borrow(|jobs| jobs.is_active())
        || QUEUE.with_borrow(|slot| slot.as_ref().is_some_and(|(_, q)| !q.is_empty()))
}

pub(super) fn begin(canvas: &mut Canvas, screen_pt: Point) -> bool {
    let Some(pt) = canvas.image_point(screen_pt, false) else {
        return false;
    };
    let brush_mode = canvas.tool == Tool::MagicEraser
        && canvas.tool_profiles.magic_eraser.mode == MagicEraserMode::Brush;
    let brush_size = canvas.tool_profiles.magic_eraser.brush_size;
    canvas.inpaint_draft = Some(Draft {
        tool: canvas.tool,
        brush_mode,
        brush_size,
        points: vec![pt],
    });
    true
}

pub(super) fn extend(canvas: &mut Canvas, screen_pt: Point) -> bool {
    let Some(pt) = canvas.image_point(screen_pt, true) else {
        return false;
    };
    let Some(draft) = canvas.inpaint_draft.as_mut() else {
        return false;
    };
    if draft.brush_mode {
        if let Some(last) = draft.points.last() {
            if (pt.x - last.x).hypot(pt.y - last.y) < 1.5 {
                return false;
            }
        }
        if draft.points.len() < 4096 {
            draft.points.push(pt);
        }
    } else if draft.points.len() >= 2 {
        draft.points[1] = pt;
    } else {
        draft.points.push(pt);
    }
    true
}

pub(super) unsafe fn finish(hwnd: HWND, state: &State, screen_pt: Point) -> bool {
    let (draft, size, magic_profile, simplify_profile, ocr_payload) = {
        let mut c = state.canvas.borrow_mut();
        extend(&mut c, screen_pt);
        let Some(draft) = c.inpaint_draft.take() else {
            return false;
        };
        let Some(image) = c.image.as_ref() else {
            return true;
        };
        let ocr = (draft.tool == Tool::Simplify)
            .then(|| super::local_ocr_job::cached_payload_for(state, &c.editor))
            .flatten();
        (
            draft,
            (image.width, image.height),
            c.tool_profiles.magic_eraser,
            c.tool_profiles.simplify,
            ocr,
        )
    };
    if draft.points.is_empty() {
        return true;
    }
    let rect_from = |pts: &[Point]| -> Option<PixelRect> {
        if pts.len() < 2 {
            return None;
        }
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        let (w, h) = ((a.x - b.x).abs(), (a.y - b.y).abs());
        if w < 2.0 || h < 2.0 {
            return None;
        }
        PixelRect::clipped(
            [f64::from(x), f64::from(y), f64::from(w), f64::from(h)],
            size,
        )
    };
    let (kind, stroke_points) = match draft.tool {
        Tool::MagicEraser => {
            if draft.brush_mode {
                let pts: Vec<[f32; 2]> = draft.points.iter().map(|p| [p.x, p.y]).collect();
                (
                    JobKind::Magic(magic_profile, None, pts),
                    draft.points.clone(),
                )
            } else {
                let Some(rect) = rect_from(&draft.points) else {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return true;
                };
                (
                    JobKind::Magic(magic_profile, Some(rect), Vec::new()),
                    vec![
                        Point {
                            x: rect.x as f32,
                            y: rect.y as f32,
                        },
                        Point {
                            x: rect.right() as f32,
                            y: rect.bottom() as f32,
                        },
                    ],
                )
            }
        }
        Tool::Simplify => {
            let Some(rect) = rect_from(&draft.points) else {
                let _ = InvalidateRect(Some(hwnd), None, false);
                return true;
            };
            let ocr_words = ocr_payload
                .as_ref()
                .map(|p| extract_ocr_words(p, size))
                .unwrap_or_default();
            let need_ocr = ocr_payload.is_none();
            (
                JobKind::Simplify(simplify_profile, rect, ocr_words, need_ocr),
                vec![
                    Point {
                        x: rect.x as f32,
                        y: rect.y as f32,
                    },
                    Point {
                        x: rect.right() as f32,
                        y: rect.bottom() as f32,
                    },
                ],
            )
        }
        _ => return true,
    };
    let pending = Pending {
        // Snapshot intent on release, not when a queued job eventually starts.
        refill: (draft.tool == Tool::MagicEraser && magic_profile.auto_refill)
            .then(|| (magic_profile.mode, GetForegroundWindow().0 as usize)),
        kind,
        tool: draft.tool,
        points: stroke_points,
    };
    let accepted = QUEUE.with_borrow_mut(|q| {
        let (owner, waiting) = q.get_or_insert_with(|| (hwnd, VecDeque::new()));
        if *owner != hwnd || waiting.len() >= 8 {
            return false;
        }
        waiting.push_back(pending);
        true
    });
    if !accepted {
        warn(hwnd);
    } else {
        dispatch(hwnd, state);
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    true
}

unsafe fn warn(hwnd: HWND) {
    use super::silent_capture_toast::{self, Action, Tone};
    let _ = silent_capture_toast::show(
        hwnd,
        None,
        Tone::Warning,
        crate::ui_text::text("toast-inpaint-failed"),
        "",
        Action::None,
        Some(2400),
    );
}

unsafe fn dispatch(hwnd: HWND, state: &State) {
    if JOBS.with_borrow(|jobs| jobs.is_active()) {
        return;
    }
    let next = QUEUE.with_borrow_mut(|slot| slot.as_mut().and_then(|(_, q)| q.pop_front()));
    let Some(Pending {
        refill,
        kind,
        tool,
        points: stroke_points,
    }) = next
    else {
        QUEUE.take();
        return;
    };
    let (source_pixels, size, stamp) = {
        let c = state.canvas.borrow();
        let Some(image) = &c.image else {
            QUEUE.take();
            return;
        };
        (
            image.pixels.clone(),
            (image.width, image.height),
            c.editor.document_stamp(),
        )
    };
    let prefer_zh = crate::ui_text::current_language()
        == crate::display_language::DisplayLanguage::SimplifiedChinese;
    let ticket = Ticket::get();
    let started = JOBS.with_borrow_mut(|jobs| {
        jobs.start(hwnd, ticket, TIMER, "otter-inpaint", move |stop| {
            let result = match kind {
                JobKind::Magic(prof, rect, pts) => {
                    let shape = match (prof.mode, rect) {
                        (MagicEraserMode::Rect, Some(r)) => MaskShape::Rect(r),
                        _ => MaskShape::Brush {
                            points: pts.clone(),
                            radius: prof.brush_size * 0.5,
                        },
                    };
                    inpaint_region(&source_pixels, size, &shape, prof.engine, || {
                        stop.cancel.load(Ordering::Acquire)
                    })
                    .map(|patch| {
                        InpaintLayer::from_magic(
                            prof.mode,
                            prof.engine,
                            prof.brush_size,
                            rect,
                            pts,
                            patch,
                        )
                    })
                }
                JobKind::Simplify(prof, rect, mut words, need_ocr) => {
                    if need_ocr && !stop.cancel.load(Ordering::Acquire) {
                        if let Ok(doc) = otter_media::native_ocr::recognize(
                            size.0,
                            size.1,
                            &source_pixels,
                            prefer_zh,
                            &stop.cancel,
                        ) {
                            words = doc_to_words(&doc, size);
                        }
                    }
                    run_simplify(&source_pixels, size, rect, prof, &words, || {
                        stop.cancel.load(Ordering::Acquire)
                    })
                }
            };
            Ok(Outcome {
                refill,
                stamp,
                tool,
                points: stroke_points,
                result,
            })
        })
    });
    if let Err(error) = started {
        QUEUE.take();
        eprintln!("native-inpaint-start: {error}");
        warn(hwnd);
    }
}

fn run_simplify(
    pixels: &Pixels,
    size: (u32, u32),
    rect: PixelRect,
    prof: SimplifyProfile,
    words: &[OcrWordBox],
    cancelled: impl Fn() -> bool,
) -> Result<InpaintLayer, InpaintError> {
    let res = simplify(
        pixels,
        size,
        rect,
        prof.scope,
        prof.palette,
        prof.granularity,
        words,
        cancelled,
    )?;
    Ok(InpaintLayer::from_simplify(
        prof.scope,
        prof.palette,
        prof.granularity,
        rect,
        res.placeholders,
        res.patches,
    ))
}

fn extract_ocr_words(payload: &serde_json::Value, size: (u32, u32)) -> Vec<OcrWordBox> {
    let Some(blocks) = payload.get("textBlocks").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for b in blocks {
        let before = out.len();
        if let Some(words) = b.get("words").and_then(|v| v.as_array()) {
            for word in words {
                let [Some(x), Some(y), Some(w), Some(h)] =
                    ["l", "t", "w", "h"].map(|k| word.get(k).and_then(|v| v.as_f64()))
                else {
                    continue;
                };
                if let Some(rect) = PixelRect::clipped([x, y, w, h], size) {
                    out.push(OcrWordBox {
                        rect,
                        text_height: h.round().max(4.0) as u32,
                    });
                }
            }
        }
        if out.len() != before {
            continue;
        }
        let (Some(x), Some(y), Some(w), Some(h)) = (
            b.get("left").and_then(|v| v.as_f64()),
            b.get("top").and_then(|v| v.as_f64()),
            b.get("width").and_then(|v| v.as_f64()),
            b.get("height").and_then(|v| v.as_f64()),
        ) else {
            continue;
        };
        if let Some(rect) = PixelRect::clipped([x, y, w, h], size) {
            out.push(OcrWordBox {
                rect,
                text_height: h.round().max(4.0) as u32,
            });
        }
    }
    out
}

fn doc_to_words(
    doc: &otter_core::native_ocr_text::OcrDocument,
    size: (u32, u32),
) -> Vec<OcrWordBox> {
    let mut out = Vec::new();
    for line in &doc.lines {
        if line.words.is_empty() {
            if let Some(rect) = PixelRect::clipped(
                [
                    f64::from(line.left),
                    f64::from(line.top),
                    f64::from(line.width),
                    f64::from(line.height),
                ],
                size,
            ) {
                out.push(OcrWordBox {
                    rect,
                    text_height: line.height.round().max(4.0) as u32,
                });
            }
        } else {
            for word in &line.words {
                if let Some(rect) = PixelRect::clipped(
                    [
                        f64::from(word.left),
                        f64::from(word.top),
                        f64::from(word.width),
                        f64::from(word.height),
                    ],
                    size,
                ) {
                    out.push(OcrWordBox {
                        rect,
                        text_height: word.height.round().max(4.0) as u32,
                    });
                }
            }
        }
    }
    out
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    let Some((_ticket, result)) = JOBS.with_borrow_mut(|jobs| jobs.take_result(hwnd, TIMER)) else {
        if !JOBS.with_borrow(|j| j.is_active()) {
            QUEUE.take();
        }
        return;
    };
    if !state.lifetime.owns(hwnd) {
        QUEUE.take();
        return;
    }
    let outcome = match result {
        Ok(value) => value,
        Err(error) => {
            eprintln!("native-inpaint-worker: {error}");
            warn(hwnd);
            dispatch(hwnd, state);
            return;
        }
    };
    let committed = {
        let mut c = state.canvas.borrow_mut();
        if !outcome.stamp.matches(&c.editor) {
            QUEUE.take();
            return;
        }
        match outcome.result {
            Ok(layer) => match c.editor.commit_inpaint(outcome.tool, outcome.points, layer) {
                Ok(changed) => changed,
                Err(error) => {
                    eprintln!("native-inpaint-commit: {error:?}");
                    false
                }
            },
            Err(InpaintError::Cancelled) => false,
            Err(error) => {
                eprintln!("native-inpaint: {error:?}");
                false
            }
        }
    };
    if committed {
        // Only the last successful gesture may open a draft. Do not steal
        // focus back if the user has switched windows while the worker ran.
        if let Some((mode, foreground)) = outcome.refill {
            if !busy() && GetForegroundWindow().0 as usize == foreground {
                super::text_input::after_erase(hwnd, state, mode);
            }
        }
        if !state.lifetime.owns(hwnd) {
            return;
        }
        let _ = super::hit_region::update(hwnd, state);
        let _ = InvalidateRect(Some(hwnd), None, false);
        super::tool_panel::refresh(hwnd);
    } else {
        warn(hwnd);
    }
    dispatch(hwnd, state);
}

pub(super) unsafe fn retire(owner: Option<HWND>) {
    QUEUE.with_borrow_mut(|q| {
        if q.as_ref()
            .is_some_and(|(h, _)| owner.is_none_or(|o| o == *h))
        {
            *q = None;
        }
    });
    JOBS.with_borrow_mut(|jobs| jobs.retire(owner, TIMER));
}

pub(super) fn shutdown() {
    unsafe { retire(None) };
    for worker in JOBS.with_borrow_mut(Jobs::drain) {
        let _ = worker.join();
    }
}
