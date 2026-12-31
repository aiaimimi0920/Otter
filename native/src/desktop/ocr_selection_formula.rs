//! Explicit formula copy and pin scan share the existing single-command owner.
//! The UI holds only a proof and selected text until the one-shot resource permit.
use super::*;
use crate::{
    desktop as d,
    extension_visual::{structured, OCR_STRUCTURED},
    surface_clip::Rect,
    viewport::Viewport,
};
use d::silent_capture_toast::{show, Action, Tone};
use extension_command_route::{FORMULA_SCAN, FORMULA_SELECTION};
use otter_core::structured_ocr_mathml::{latex_text, word_html, Segment};
use std::cell::Cell;
#[path = "ocr_selection_formula_local.rs"]
mod local;
pub(in crate::desktop) use local::math_hint;
#[path = "ocr_selection_formula_work.rs"]
mod work;
pub(in crate::desktop) use work::{Delivery, Upload};
const ATTACHMENT: &str = "neuro.official/ocr-structured.result";
type Wire<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum CopyTarget {
    Word,
    Latex,
}
impl CopyTarget {
    // Word for the web's Insert > Equation pane parses the plain flavor as
    // math already. Dollar delimiters become literal glyphs there. Never
    // strip markers from prose, multiple equations or the LaTeX command.
    fn render(self, segments: &[Segment], local: bool) -> (String, Option<String>, &'static str) {
        if self == Self::Word {
            let html = Some(word_html(segments));
            if let [Segment::Formula { latex, .. }] = segments {
                let key = if local {
                    "toast-formula-local-equation"
                } else {
                    "toast-formula-equation"
                };
                return (latex.clone(), html, key);
            }
            let key = if local {
                "toast-formula-local-word"
            } else {
                "toast-formula-word"
            };
            return (latex_text(segments), html, key);
        }
        let key = if local {
            "toast-formula-local-latex"
        } else {
            "toast-formula-latex"
        };
        (latex_text(segments), None, key)
    }
}
struct Selection {
    target: CopyTarget,
    sequence: u32,
    text: String,
    viewport: Viewport,
    boxes: Vec<Rect>,
    parts: Vec<(String, Rect, bool)>,
}
#[derive(Clone)]
enum Mode {
    Copy(Arc<Selection>),
    Scan(u64),
}
pub(super) struct Task {
    evidence: d::pin_palette_source::Evidence,
    mode: Mode,
    finished: Cell<bool>,
}
fn offered(state: &State, id: &str) -> bool {
    if !state.authorization.borrow().connected || busy(state) || !command_available(state, id) {
        return false;
    }
    Context::capture(state).with(|ctx| {
        state
            .extensions
            .borrow()
            .snapshot
            .as_ref()
            .is_some_and(|catalog| {
                catalog.command(id, ctx).is_some_and(|c| {
                    c.plugin() == OCR_STRUCTURED
                        && c.payload().is_some_and(|p| !p.contains_key("inputContext"))
                        && c.permissions().is_some_and(|p| {
                            p.len() == 2
                                && p.contains(&"hook.unit.image.read")
                                && p.contains(&"hook.unit.attachments.write")
                        })
                        && [structured::STRUCTURED_FORMULA, structured::FORMULA]
                            .iter()
                            .any(|ty| catalog.declares(c.scope(), "dataTypes", ty))
                })
            })
    })
}
pub(in crate::desktop) fn available(state: &State) -> bool {
    offered(state, FORMULA_SELECTION)
}

unsafe fn notice(hwnd: HWND, key: &str, count: usize, warning: bool) {
    let equation = matches!(
        key,
        "toast-formula-local-equation" | "toast-formula-equation"
    );
    let title = if matches!(
        key,
        "toast-ocr-copied" | "toast-formula-word" | "toast-formula-latex" | "toast-formula-scan"
    ) {
        crate::ui_text::format1(key, "count", count as u32)
    } else {
        crate::ui_text::text(key).to_owned()
    };
    let _ = show(
        hwnd,
        None,
        if warning {
            Tone::Warning
        } else {
            Tone::Success
        },
        title,
        if equation {
            crate::ui_text::text("toast-formula-web-hint")
        } else {
            ""
        },
        Action::None,
        Some(if equation { 4500 } else { 1500 }),
    );
}
unsafe fn publish(
    hwnd: HWND,
    state: &State,
    sequence: u32,
    plain: &str,
    html: Option<&str>,
    key: &str,
    count: usize,
    valid: impl Fn() -> bool,
) {
    let result = d::clipboard::copy_formula(hwnd, sequence, plain, html, || {
        state.lifetime.owns(hwnd) && !state.session_end.paused() && valid()
    });
    if state.lifetime.owns(hwnd) {
        match result {
            Ok(true) => notice(hwnd, key, count, key == "toast-formula-fallback"),
            Ok(false) => notice(hwnd, "toast-formula-changed", 0, true),
            Err(_) => notice(hwnd, "toast-ocr-copy-failed", 0, true),
        }
    }
}
// A scanned inline formula may coincide with an existing OCR line. In that
// case the projection deliberately avoids duplicate selectable nodes, even
// when the system OCR read only ordinary letters or punctuation there.
pub(in crate::desktop) fn scanned_formula(state: &State, boxes: &[Rect]) -> bool {
    work::scanned(state, boxes).is_some()
}
pub(in crate::desktop) unsafe fn request(
    hwnd: HWND,
    state: &State,
    target: CopyTarget,
    text: String,
    boxes: Vec<Rect>,
) -> Result<()> {
    if !state.lifetime.owns(hwnd) {
        return Ok(());
    }
    let sequence = d::clipboard::formula_sequence();
    let views = d::extension_input::views(state);
    extension_document::observe(state);
    let scanned = scanned_formula(state, &boxes);
    if !math_hint(&text) && !views.as_ref().is_some_and(|v| v.ocr_formula_selected()) && !scanned {
        let stamp = state.canvas.borrow().editor.document_stamp();
        publish(
            hwnd,
            state,
            sequence,
            &text,
            None,
            "toast-ocr-copied",
            text.chars().count(),
            || stamp.matches(&state.canvas.borrow().editor),
        );
        return Ok(());
    }
    let parts = views
        .and_then(|v| {
            (text.len() <= 65536 && (scanned || available(state)))
                .then(|| v.ocr_fragments().ok())
                .flatten()
        })
        .unwrap_or_default();
    begin_copy(hwnd, state, target, text, boxes, parts, sequence)
}
pub(super) unsafe fn begin_copy(
    hwnd: HWND,
    state: &State,
    target: CopyTarget,
    text: String,
    boxes: Vec<Rect>,
    parts: Vec<(String, Rect, bool)>,
    sequence: u32,
) -> Result<()> {
    let viewport = state.canvas.borrow().viewport;
    let selection = Arc::new(Selection {
        target,
        text,
        viewport,
        sequence,
        boxes,
        parts,
    });
    let valid = !selection.boxes.is_empty()
        && selection.boxes.len() <= 256
        && !selection.parts.is_empty()
        && selection.parts.len() <= 16384
        && selection
            .parts
            .iter()
            .flat_map(|(t, _, _)| t.bytes())
            .eq(selection.text.bytes());
    start(hwnd, state, Mode::Copy(selection), valid && sequence != 0)
}
pub(in crate::desktop) unsafe fn scan(hwnd: HWND, state: &State) -> Result<()> {
    extension_document::observe(state);
    let prior = state
        .extension_document
        .borrow()
        .store
        .items()
        .iter()
        .find(|i| i.attachment.id() == ATTACHMENT)
        .map_or(0, |i| i.attachment.revision());
    start(hwnd, state, Mode::Scan(prior), true)
}
unsafe fn pending(hwnd: HWND, state: &State, value: bool) {
    state.canvas.borrow_mut().formula_pending = value;
    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
}
unsafe fn start(hwnd: HWND, state: &State, mode: Mode, valid: bool) -> Result<()> {
    if !state.lifetime.owns(hwnd) || !d::display_snapshot::static_pin_ready(state) {
        return Ok(());
    }
    let Some((_, evidence)) = d::pin_palette_source::Source::capture_document(state) else {
        notice(hwnd, "display-output-edit-pending", 0, true);
        return Ok(());
    };
    let cmd = match mode {
        Mode::Copy(_) => FORMULA_SELECTION,
        Mode::Scan(_) => FORMULA_SCAN,
    };
    // A validated, already scanned box or an explicit TeX expression is more
    // useful than a second recognition pass over the same picture.
    if let Mode::Copy(s) = &mode {
        let cached = valid.then(|| work::cached(state, s)).flatten();
        if let Some(parts) = cached {
            copy_segments(hwnd, state, s, &evidence, parts, false);
            return Ok(());
        }
        if local::explicit(&s.text) {
            if let Some(parts) = local::convert(&s.text) {
                copy_segments(hwnd, state, s, &evidence, parts, true);
                return Ok(());
            }
        }
    }
    if valid && offered(state, cmd) {
        let task = Box::new(Task {
            mode: mode.clone(),
            evidence: evidence.clone(),
            finished: Cell::new(false),
        });
        if enqueue(hwnd, state, cmd, serde_json::json!({}), Some(task)).is_ok()
            && state
                .extension_commands
                .borrow()
                .requested
                .as_ref()
                .is_some_and(|i| i.formula.is_some())
        {
            pending(hwnd, state, true);
            return Ok(());
        }
    }
    fallback(hwnd, state, &mode, &evidence);
    Ok(())
}
unsafe fn copy_segments(
    hwnd: HWND,
    state: &State,
    selection: &Selection,
    evidence: &d::pin_palette_source::Evidence,
    segments: Vec<Segment>,
    local: bool,
) {
    let (plain, html, key) = selection.target.render(&segments, local);
    let count = segments
        .iter()
        .filter(|s| matches!(s, Segment::Formula { .. }))
        .count();
    publish(
        hwnd,
        state,
        selection.sequence,
        &plain,
        html.as_deref(),
        key,
        count,
        || evidence.current(state),
    );
}
unsafe fn fallback(
    hwnd: HWND,
    state: &State,
    mode: &Mode,
    evidence: &d::pin_palette_source::Evidence,
) {
    match mode {
        Mode::Copy(s) => {
            if let Some(parts) = local::convert(&s.text) {
                copy_segments(hwnd, state, s, evidence, parts, true);
            } else {
                publish(
                    hwnd,
                    state,
                    s.sequence,
                    &s.text,
                    None,
                    "toast-formula-fallback",
                    0,
                    || evidence.current(state),
                );
            }
        }
        Mode::Scan(_) => notice(hwnd, "toast-formula-scan-failed", 0, true),
    }
}
impl Task {
    pub(super) fn current(&self, state: &State) -> bool {
        state.authorization.borrow().connected
            && !state.session_end.paused()
            && self.evidence.current(state)
            && match &self.mode {
                Mode::Copy(s) => s.sequence == d::clipboard::formula_sequence(),
                Mode::Scan(_) => true,
            }
    }
    pub(super) unsafe fn settle(&self, doc: Option<&DocumentWindow>) {
        let Some(doc) = doc else { return };
        let (hwnd, state) = (doc.window.0, &doc.state);
        if state.lifetime.owns(hwnd) {
            pending(hwnd, state, false);
            if !self.finished.get() && !state.session_end.paused() {
                fallback(hwnd, state, &self.mode, &self.evidence)
            }
        }
    }
    pub(super) unsafe fn handle(
        &self,
        hwnd: HWND,
        state: &State,
        request: &Request,
        intent: &Intent,
    ) -> Wire<Reply> {
        if !state.lifetime.owns(hwnd) || self.finished.get() {
            return Err(Error::Cancelled);
        }
        match request {
            Request::Resources {
                image: true,
                attachments: false,
            } => {
                let (source, _) = d::pin_palette_source::Source::capture_document(state)
                    .ok_or(Error::Unavailable)?;
                Ok(Reply::Formula(Box::new(Upload {
                    source,
                    revision: intent.revision,
                    mode: self.mode.clone(),
                })))
            }
            Request::Apply {
                command,
                outcome,
                formula: Some(result),
            } if command == &intent.command
                && intent.context.with(|ctx| {
                    intent.catalog.command(command, ctx).is_some_and(|c| {
                        c.scope() == outcome.scope() && c.plugin() == outcome.plugin()
                    })
                }) =>
            {
                match (&self.mode, result.as_ref()) {
                    (
                        Mode::Copy(s),
                        Delivery::Copy {
                            plain,
                            html,
                            count,
                            key,
                        },
                    ) => {
                        self.finished.set(true);
                        publish(
                            hwnd,
                            state,
                            s.sequence,
                            plain,
                            html.as_deref(),
                            key,
                            *count,
                            || self.evidence.current(state),
                        );
                    }
                    (Mode::Scan(_), Delivery::Scan(count)) => {
                        // Only an explicit full-image scan can install a document attachment.
                        state
                            .extension_document
                            .borrow_mut()
                            .store
                            .upsert(
                                &intent.catalog,
                                outcome.scope(),
                                intent.revision,
                                intent.revision,
                                outcome.effects()[0].payload().clone(),
                            )
                            .map_err(|_| Error::Wire)?;
                        d::extension_overlay::sync(hwnd, state).map_err(|_| Error::Unavailable)?;
                        self.finished.set(true);
                        notice(hwnd, "toast-formula-scan", *count, false);
                    }
                    _ => return Err(Error::Wire),
                }
                Ok(Reply::Applied(Context::capture(state)))
            }
            _ => Err(Error::Denied),
        }
    }
}
