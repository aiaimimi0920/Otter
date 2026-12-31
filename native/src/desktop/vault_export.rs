//! Pure-local Knowledge Base (Vault) direct export and Markdown link copy.
//! Validates fixed-local directory handles, writes atomically with zero overwrite, respects
//! `force_redaction` policy, and formats `{{name}}` / `{{stem}}` into clipboard text.
use super::{
    clipboard, display_snapshot,
    export::{self, codec::Format},
    export_image_autosave, export_naming,
    image::Image,
    preferences_dialog::Page,
    silent_capture_job::{self, Jobs},
    silent_capture_toast::{self, Action, Tone},
    State,
};
use crate::ui_text::text;
use otter_core::wave3_prefs::{VaultExportPrefs, VaultImageFormat};
use std::{
    cell::RefCell,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

pub(super) const COMMAND: usize = 0x2373;
pub(super) const TIMER: usize = 0x4F65;

enum Payload {
    Pin {
        image: Image,
        editor: crate::editor::Editor,
        style: export::style::Snapshot,
        opacity: f32,
    },
    Flat(Image),
}

struct Outcome {
    result: Result<PendingExport, String>,
    private: bool,
    anchor: POINT,
    expected_sequence: u32,
}

thread_local! {
    static JOBS: RefCell<Jobs<Outcome>> = const { RefCell::new(Jobs::independent()) };
}

pub(super) unsafe fn retire(owner: Option<HWND>) {
    JOBS.with_borrow_mut(|jobs| jobs.retire(owner, TIMER));
}

pub(super) fn shutdown() {
    unsafe { retire(None) };
    for worker in JOBS.with_borrow_mut(Jobs::drain) {
        let _ = worker.join();
    }
}

unsafe fn warn(hwnd: HWND, anchor: Option<POINT>, msg: &str) {
    let _ = silent_capture_toast::show(
        hwnd,
        anchor,
        Tone::Warning,
        msg,
        "",
        Action::None,
        Some(2800),
    );
}

unsafe fn prompt_configure(hwnd: HWND, state: &State) {
    warn(hwnd, None, text("toast-vault-not-configured"));
    let _ = super::reference_ui::preferences(hwnd, state, Page::Naming);
}

/// Export the current static pin's flattened display snapshot to the configured local Vault folder.
pub(super) unsafe fn start_pin(hwnd: HWND, state: &State) -> bool {
    if !state.lifetime.owns(hwnd)
        || state.modals.blocked()
        || !display_snapshot::static_pin_ready(state)
        || state.session_end.paused()
    {
        return false;
    }
    let prefs = state.vault_export_prefs.borrow().clone();
    if !prefs.is_configured() {
        prompt_configure(hwnd, state);
        return false;
    }
    if let Err(err) = prefs.validate() {
        eprintln!("native-vault-export: invalid prefs: {err}");
        warn(hwnd, None, text("toast-vault-failed"));
        return false;
    }
    let sequence = GetClipboardSequenceNumber();
    let private = state.force_redaction();
    if !super::sensitive_review::output_ready(hwnd, state) {
        return false;
    }
    let (image, editor, style, opacity, stem) = {
        let canvas = state.canvas.borrow();
        let Some((image, editor)) = display_snapshot::capture(&canvas, None) else {
            return false;
        };
        let style = export::style::Snapshot::capture_output(&canvas, None);
        let opacity = canvas.normal_opacity;
        let Some(stem) = export_naming::save_stem(state) else {
            drop(canvas);
            warn(hwnd, None, text("toast-vault-failed"));
            return false;
        };
        (image, editor, style, opacity, stem)
    };
    let anchor = super::silent_capture_toast::cursor();
    launch(
        hwnd,
        prefs,
        stem,
        Payload::Pin {
            image,
            editor,
            style,
            opacity,
        },
        anchor,
        sequence,
        private,
        None,
    )
}

// Only a real pin can have user-applied masks. A temporary empty editor
// would just export the original card bytes under a protected policy.
fn card_payload(image: Image, private: bool) -> Option<Payload> {
    (!private).then_some(Payload::Flat(image))
}

pub(super) unsafe fn start_card(
    hwnd: HWND,
    state: &State,
    image: Image,
    origin: POINT,
    unit: &crate::workspace_id::UnitId,
    meta: Option<&super::capture_window_meta::Meta>,
    id: u64,
) -> bool {
    use super::quick_access_dock::{finish_card, Receipt};
    if !state.lifetime.owns(hwnd) || state.modals.blocked() || state.session_end.paused() {
        finish_card(id, Receipt::Failed("qa-notice-host"));
        return false;
    }
    let prefs = state.vault_export_prefs.borrow().clone();
    if !prefs.is_configured() {
        finish_card(id, Receipt::Failed("qa-notice-vault-unset"));
        let _ = super::reference_ui::preferences(hwnd, state, Page::Naming);
        return false;
    }
    if prefs.validate().is_err() {
        finish_card(id, Receipt::Failed("qa-notice-vault-unset"));
        return false;
    }
    let sequence = GetClipboardSequenceNumber();
    let private = state.force_redaction();
    let Some(stem) = export_naming::card_stem(state, (image.width, image.height), unit, meta)
    else {
        finish_card(id, Receipt::Failed("qa-notice-filename"));
        return false;
    };
    let anchor = POINT {
        x: origin.x.saturating_add(image.width as i32 / 2),
        y: origin.y.saturating_add(image.height as i32 / 2),
    };
    let Some(payload) = card_payload(image, private) else {
        finish_card(id, Receipt::ReviewRequired);
        return false;
    };
    launch(
        hwnd,
        prefs,
        stem,
        payload,
        anchor,
        sequence,
        private,
        Some(id),
    )
}

#[allow(clippy::too_many_arguments)]
unsafe fn launch(
    hwnd: HWND,
    prefs: VaultExportPrefs,
    stem: String,
    payload: Payload,
    anchor: POINT,
    expected_sequence: u32,
    private: bool,
    card: Option<u64>,
) -> bool {
    let ticket = silent_capture_job::Ticket::get();
    let started = JOBS.with_borrow_mut(|jobs| {
        let run = move |stop: &silent_capture_job::Stop| {
            let result = stage_export(&prefs, &stem, payload, &stop.cancel);
            Ok(Outcome {
                result,
                private,
                anchor,
                expected_sequence,
            })
        };
        if card.is_some() {
            jobs.start_for_card(hwnd, ticket, TIMER, "otter-vault-export", card, run)
        } else {
            jobs.start(hwnd, ticket, TIMER, "otter-vault-export", run)
        }
    });
    if let Err(err) = started {
        eprintln!("native-vault-export: {err}");
        if let Some(id) = card {
            super::quick_access_dock::finish_card(
                id,
                super::quick_access_dock::Receipt::Failed("qa-notice-worker"),
            );
        } else {
            warn(hwnd, Some(anchor), text("toast-vault-failed"));
        }
        return false;
    }
    true
}

struct PendingExport {
    target: std::sync::Arc<export_image_autosave::Target>,
    file: export_image_autosave::archive_file::Staged,
    prefs: VaultExportPrefs,
    stem: String,
}

fn stage_export(
    prefs: &VaultExportPrefs,
    stem: &str,
    payload: Payload,
    cancel: &AtomicBool,
) -> Result<PendingExport, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Vault export cancelled".into());
    }
    prefs.validate().map_err(str::to_owned)?;
    if !prefs.is_configured() {
        return Err("Vault directory is not configured".into());
    }
    let target = export_image_autosave::grant(Path::new(prefs.directory.trim()))?;
    let format = match prefs.format {
        VaultImageFormat::Png => Format::Png,
        VaultImageFormat::Webp => Format::WebpLossless,
    };
    let bytes = match payload {
        Payload::Pin {
            image,
            editor,
            style,
            opacity,
        } => {
            let src = export::codec::Source {
                image,
                editor,
                style,
                opacity,
            };
            src.encode_wrapped(format, None, None, cancel, |_, _| Ok(()))
                .map_err(|e| e.to_string())?
        }
        Payload::Flat(image) => {
            let editor = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
                size: (image.width, image.height),
                base: image.pixels.clone(),
                annotation_size: None,
                annotations: None,
            })
            .map_err(|e| format!("{e:?}"))?;
            let src = export::codec::Source {
                image,
                editor,
                style: Default::default(),
                opacity: 1.0,
            };
            src.encode_wrapped(format, None, None, cancel, |_, _| Ok(()))
                .map_err(|e| e.to_string())?
        }
    };
    let file = target
        .begin_file()
        .and_then(|f| f.stage_bytes(&bytes, cancel))
        .map_err(|e| e.to_string())?;
    Ok(PendingExport {
        target,
        file,
        prefs: prefs.clone(),
        // Window titles can contain wiki delimiters, URL escapes and fragments.
        // Allocate the safe name first so both templates use the file actually saved.
        stem: stem
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect(),
    })
}

// Only the live UI owner may authorize the final, non-overwriting rename.
fn publish(
    pending: PendingExport,
    current: &VaultExportPrefs,
    policy_matches: bool,
) -> Result<(PathBuf, String), String> {
    let PendingExport {
        target,
        file,
        prefs,
        stem,
    } = pending;
    if !policy_matches || &prefs != current {
        return Err("Vault authorization changed".into());
    }
    let _pins = target.pin_directories().map_err(|e| e.to_string())?;
    let file_name_buf = file
        .commit_incremented(&stem, prefs.format.extension(), &AtomicBool::new(false))
        .map_err(|e| e.to_string())?;
    let file_name = file_name_buf
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("Invalid published filename")?;
    let file_stem = Path::new(file_name)
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or("Invalid published stem")?;
    let markdown = prefs.format_markdown(file_name, file_stem);
    Ok((target.path().join(file_name), markdown))
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    use super::quick_access_dock::{finish_card, Receipt};
    let card = JOBS.with_borrow(Jobs::active_card);
    let Some((_, res)) = JOBS.with_borrow_mut(|jobs| jobs.take_result(hwnd, TIMER)) else {
        return;
    };
    let Ok(outcome) = res else {
        if let Some(id) = card {
            finish_card(id, Receipt::Failed("qa-notice-worker"));
        }
        return;
    };
    if !state.lifetime.owns(hwnd) || state.session_end.paused() {
        return;
    }
    let current = state.vault_export_prefs.borrow().clone();
    let valid = || {
        state.lifetime.owns(hwnd)
            && IsWindow(Some(hwnd)).as_bool()
            && !state.session_end.paused()
            && state.force_redaction() == outcome.private
            && *state.vault_export_prefs.borrow() == current
    };
    match outcome
        .result
        .and_then(|pending| publish(pending, &current, valid()))
    {
        Ok((_path, markdown)) => {
            // Only the pre-write guard can distinguish an external copy from our own EmptyClipboard.
            let superseded = std::cell::Cell::new(false);
            let copied = clipboard::copy_extension_text_guarded(
                hwnd,
                &markdown,
                || {
                    let expected = outcome.expected_sequence;
                    superseded.set(expected != 0 && GetClipboardSequenceNumber() != expected);
                    expected != 0 && !superseded.get() && valid()
                },
                valid,
            );
            if copied.is_err() {
                let key = if superseded.get() {
                    "toast-vault-clipboard-changed"
                } else {
                    "toast-vault-copy-failed"
                };
                if let Some(id) = card {
                    finish_card(id, Receipt::VaultSaved(Some(key)));
                } else {
                    warn(hwnd, Some(outcome.anchor), text(key));
                }
                return;
            }
            if let Some(id) = card {
                finish_card(id, Receipt::VaultSaved(None));
                return;
            }
            let _ = silent_capture_toast::show(
                hwnd,
                Some(outcome.anchor),
                Tone::Success,
                text("toast-vault-copied"),
                markdown,
                Action::None,
                Some(2000),
            );
        }
        Err(err) => {
            eprintln!("native-vault-export: {err}");
            if let Some(id) = card {
                finish_card(id, Receipt::Failed("qa-notice-vault-write"));
            } else {
                warn(hwnd, Some(outcome.anchor), text("toast-vault-failed"));
            }
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "vault_export_tests.rs"]
mod tests;
