//! The single pipe worker performs decoding, OCR, encoding and staging. Only the UI
//! may acquire desktop pixels, admit a pin or commit outputs against live policy.
use super::{
    application::Application, capture, capture_history_ui::Shared, image::Image,
    open_image::PreparedDocument,
};
use otter_core::cli_protocol::{
    CaptureMode, CaptureReq, CliRequest, CliResponse, HistoryReq, PinReq, EXIT_ERROR,
};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
    System::DataExchange::GetClipboardSequenceNumber,
    UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect},
};
#[path = "otter_cli_output.rs"]
mod output;
pub(super) enum Action {
    Capture(CaptureReq),
    Deliver(CaptureReq, Box<output::Prepared>),
    Pin(PinReq, Image),
    History(HistoryReq),
}
pub(super) enum Answer {
    Captured(Image, POINT, u32),
    Done(CliResponse),
}
fn error(code: &str, reason: impl ToString) -> CliResponse {
    CliResponse::err(EXIT_ERROR, code, reason.to_string())
}
fn open_image(raw: &str, stop: &AtomicBool) -> Result<Image, CliResponse> {
    let path = Path::new(raw);
    let fail = |e| error("E_OPEN_FAILED", e);
    let _dirs = crate::install_file_leases::directories(
        path.parent()
            .ok_or_else(|| error("E_OPEN_FAILED", "Missing parent"))?,
        |_, _| Ok(()),
    )
    .map_err(fail)?;
    let _file = crate::install_file_leases::binary(path).map_err(fail)?;
    let _apt = super::Apartment::new().map_err(|e| error("E_OPEN_FAILED", e))?;
    Image::open_with_cancel(path, &|| stop.load(Ordering::Acquire))
        .map_err(|e| error("E_OPEN_FAILED", e))
}
pub(super) fn worker(
    req: CliRequest,
    stop: &AtomicBool,
    mut ui: impl FnMut(Action) -> Result<Answer, CliResponse>,
) -> CliResponse {
    let execute = || -> Result<CliResponse, CliResponse> {
        let action = match req {
            CliRequest::History(r) => Action::History(r),
            CliRequest::Ocr(r) => return output::ocr_file(&open_image(&r.image_path, stop)?, stop),
            CliRequest::Pin(r) => {
                let image = open_image(&r.image_path, stop)?;
                Action::Pin(r, image)
            }
            CliRequest::Capture(r) => match ui(Action::Capture(r.clone()))? {
                Answer::Done(result) => return Ok(result),
                Answer::Captured(image, origin, sequence) => {
                    let prepared = output::prepare(&r, image, origin, sequence, stop)?;
                    Action::Deliver(r, Box::new(prepared))
                }
            },
        };
        match ui(action)? {
            Answer::Done(result) => Ok(result),
            _ => Err(error("E_IPC_FAILED", "Unexpected capture reply")),
        }
    };
    execute().unwrap_or_else(|e| e)
}
pub(super) fn check_policy(req: &CaptureReq, private: bool) -> Result<(), CliResponse> {
    if private && !req.redact && (req.out.is_some() || req.copy || req.ocr || req.quick_access) {
        return Err(CliResponse::privacy_blocked(
            "force_redaction requires --redact for silent capture output",
        ));
    }
    Ok(())
}
pub(super) unsafe fn poll(app: &mut Application, visible: bool, private: bool, history: Shared) {
    let Some(pending) = app.cli_ipc.as_ref().and_then(|s| s.try_recv()) else {
        return;
    };
    if Instant::now() >= pending.deadline {
        return;
    }
    let result = match pending.action {
        Action::Capture(r) => {
            check_policy(&r, private).and_then(|_| acquire(app, r.mode, &history))
        }
        Action::Deliver(r, prepared) => check_policy(&r, private)
            .and_then(|_| output::deliver(app, visible, r, *prepared).map(Answer::Done)),
        Action::Pin(r, image) => pin(app, visible, r, image).map(Answer::Done),
        Action::History(_) if private => Err(CliResponse::privacy_blocked(
            "History may contain unredacted text and originals",
        )),
        Action::History(r) => {
            let history = history.borrow();
            Ok(Answer::Done(CliResponse::ok_data(filter_history_data(
                &history.data,
                history.profile_root.as_deref(),
                &r.search,
                r.limit,
            ))))
        }
    };
    let _ = pending.reply.send(result.unwrap_or_else(Answer::Done));
}
unsafe fn acquire(
    app: &Application,
    mode: CaptureMode,
    history: &Shared,
) -> Result<Answer, CliResponse> {
    let host = app
        .documents
        .iter()
        .find(|d| d.is_alive())
        .ok_or_else(|| error("E_NO_HOST", "No live host"))?;
    let state = &host.state;
    let busy = || error("E_BUSY", "Capture unavailable");
    if !super::capture_input::exclusive_available(state) {
        return Err(busy());
    }
    let _active = super::file_dialog::Guard::begin(&state.capture_active).ok_or_else(busy)?;
    let _guard = super::file_dialog::Guard::begin(&state.file_dialog).ok_or_else(busy)?;
    let _dock = super::quick_access_dock::CaptureSuspendGuard::enter();
    let failed = |e| error("E_CAPTURE_FAILED", e);
    let sequence = GetClipboardSequenceNumber();
    let (image, origin) = match mode {
        CaptureMode::Screen | CaptureMode::Region => {
            let frame = capture::virtual_desktop().map_err(failed)?;
            if mode == CaptureMode::Region {
                super::capture_region::select_positioned(
                    frame.image,
                    frame.origin,
                    super::capture_windows::snapshot().map_err(failed)?,
                )
                .map_err(failed)?
                .ok_or_else(|| error("E_CANCELLED", "Region selection cancelled"))?
            } else {
                (frame.image, frame.origin)
            }
        }
        CaptureMode::Window | CaptureMode::Last => {
            let [l, t, r, b] = if mode == CaptureMode::Window {
                let fg = GetForegroundWindow();
                if fg.is_invalid() {
                    return Err(error("E_NO_FOREGROUND", "No foreground window"));
                }
                let mut rc = RECT::default();
                if DwmGetWindowAttribute(
                    fg,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut rc as *mut RECT).cast(),
                    size_of::<RECT>() as u32,
                )
                .is_err()
                {
                    GetWindowRect(fg, &mut rc).map_err(failed)?;
                }
                [rc.left, rc.top, rc.right, rc.bottom]
            } else {
                let displays = super::capture_monitors::snapshot().map_err(failed)?;
                history
                    .borrow()
                    .last_region
                    .as_ref()
                    .and_then(|last| last.restore(&displays))
                    .ok_or_else(|| error("E_NO_LAST_REGION", "No restorable region"))?
            };
            (
                capture::region(l, t, r.saturating_sub(l), b.saturating_sub(t)).map_err(failed)?,
                POINT { x: l, y: t },
            )
        }
    };
    Ok(Answer::Captured(image, origin, sequence))
}
pub(super) unsafe fn pin(
    app: &mut Application,
    visible: bool,
    r: PinReq,
    image: Image,
) -> Result<CliResponse, CliResponse> {
    let fail = |e| error("E_PIN_FAILED", e);
    let mut doc = PreparedDocument::from_image(image, true).map_err(fail)?;
    doc.paste_origin = r.x.zip(r.y).map(|(x, y)| POINT { x, y });
    let index = app.documents.len();
    app.add_grouped(vec![doc], visible, r.group.clone())
        .map_err(fail)?;
    let doc = app
        .documents
        .get(index)
        .filter(|doc| doc.is_alive())
        .ok_or_else(|| error("E_PIN_FAILED", "Pin was not admitted"))?;
    let mut rc = RECT::default();
    GetWindowRect(doc.window.0, &mut rc).map_err(fail)?;
    Ok(CliResponse::ok_message(
        "Pinned",
        Some(json!({"group":r.group,"imagePath":r.image_path,
            "unitId":doc.state.unit_id.to_string(),"position":{"x":rc.left,"y":rc.top}})),
    ))
}
fn excerpt(text: &str, query: &str) -> String {
    let folded = text.to_lowercase();
    let hit = query
        .split_whitespace()
        .find_map(|term| folded.find(&term.to_lowercase()))
        .unwrap_or(0);
    let start = folded[..hit].chars().count().saturating_sub(32);
    text.chars().skip(start).take(128).collect()
}

fn created_at(ms: u64) -> String {
    let date = otter_core::library_search_filter::date(ms);
    format!(
        "{date}T{:02}:{:02}:{:02}.{:03}Z",
        ms / 3_600_000 % 24,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub(crate) fn filter_history_data(
    data: &crate::capture_history::Data,
    root: Option<&Path>,
    query: &str,
    limit: usize,
) -> Value {
    let q = otter_core::library_search_filter::Query::new(query);
    let mut colors = Vec::new();
    let mut shots = Vec::new();
    data.filter(&q, &mut colors, &mut shots);
    let total = shots.len();
    let mut items = Vec::new();
    // Reserve the frame envelope and charge each complete serialized item, including escapes.
    let mut remaining = otter_core::cli_protocol::MAX_CLI_IPC_BYTES - 160;
    for idx in shots.into_iter().take(limit) {
        let s = &data.screenshots[idx];
        let path = s
            .original_digest
            .as_deref()
            .filter(|digest| {
                s.pending_original.is_none()
                    && crate::capture_history::originals::valid_digest(digest)
            })
            .and_then(|digest| {
                crate::capture_history::originals::dir(root?)
                    .join(format!("{digest}.png"))
                    .to_str()
                    .map(str::to_owned)
            });
        let item = json!({
            "id": s.id,
            "size": [s.width,s.height],
            "createdAt": created_at(s.at),
            "match": s.ocr_text.as_deref().map(|text|excerpt(text,query)),
            "originalPath": path,
            "width": s.width,
            "height": s.height,
            "at": s.at,
            "sourceApp": s.source_app,
            "ocrText": s.ocr_text,
        });
        let cost = item.to_string().len() + 1;
        if cost > remaining {
            break;
        }
        remaining -= cost;
        items.push(item);
    }
    json!({ "total":total, "truncated":items.len()<total, "items": items })
}
