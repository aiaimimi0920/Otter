//! Selected text uses Loom's authorized named input but never the whole-image
//! fallback. Do not attach a partial translation to the original document.
use super::*;
use crate::desktop::{
    self as d,
    silent_capture_toast::{show, Action, Tone},
};
use extension_command_route::TRANSLATE;
use serde_json::json;

pub(super) unsafe fn unavailable(hwnd: HWND) {
    let _ = show(
        hwnd,
        None,
        Tone::Warning,
        crate::ui_text::text("toast-translate-pin-kept"),
        "",
        Action::LoomSettings,
        Some(4000),
    );
}
pub(in crate::desktop) unsafe fn capture(hwnd: HWND, state: &State) {
    if state.authorization.borrow().connected
        && !busy(state)
        && d::extension_overlay::available(state, true)
        && d::extension_overlay::toggle(hwnd, state, true).is_ok()
    {
        if let Some(intent) = state.extension_commands.borrow_mut().requested.as_mut() {
            intent.capture_translation = true;
            return;
        }
    }
    unavailable(hwnd);
}
fn check(state: &State, text: &str) -> std::result::Result<(), (&'static str, Action)> {
    if text.trim().is_empty() || text.chars().nth(16384).is_some() {
        return Err(("toast-ocr-translate-selection", Action::None));
    }
    if busy(state) {
        return Err(("toast-ocr-translate-busy", Action::None));
    }
    let permitted = state.authorization.borrow().connected
        && command_available(state, TRANSLATE)
        && Context::capture(state).with(|ctx| {
            state
                .extensions
                .borrow()
                .snapshot
                .as_ref()
                .and_then(|s| s.command(TRANSLATE, ctx))
                .is_some_and(|c| {
                    c.plugin() == crate::extension_visual::TRANSLATE
                        && c.permits("hook.unit.attachments.read")
                        && c.permits("hook.unit.attachments.write")
                        && !c.permits("hook.unit.image.read")
                        && c.payload()
                            .is_some_and(|p| p["inputContext"] == "ocr-text.v1")
                })
        });
    permitted
        .then_some(())
        .ok_or(("toast-ocr-translate-connect", Action::LoomSettings))
}
#[cfg(test)]
pub(in crate::desktop) fn available(state: &State, text: &str) -> bool {
    check(state, text).is_ok()
}
pub(in crate::desktop) unsafe fn request(hwnd: HWND, state: &State, text: String) -> Result<()> {
    if !state.lifetime.owns(hwnd) {
        return Ok(());
    }
    if let Err((key, action)) = check(state, &text) {
        return show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text(key),
            "",
            action,
            Some(4000),
        );
    }
    let Some((_, proof)) = d::pin_palette_source::Source::capture_document(state) else {
        return show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text("display-output-edit-pending"),
            "",
            Action::None,
            Some(2400),
        );
    };
    request_command(hwnd, state, TRANSLATE)?;
    let mut view = state.extension_commands.borrow_mut();
    let Some(intent) = view.requested.as_mut() else {
        drop(view);
        return show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text("integration-translation-incomplete"),
            "",
            Action::None,
            Some(2400),
        );
    };
    intent.selected = Some((text, proof));
    // The toast creates a window. Never keep a RefCell guard across its messages.
    drop(view);
    show(
        hwnd,
        None,
        Tone::Loading,
        crate::ui_text::text("toast-ocr-translating"),
        "",
        Action::None,
        Some(1800),
    )
}
fn named(text: &str, language: &str, provider: &str, revision: u64) -> serde_json::Value {
    let mut v =
        json!({"text":text,"targetLanguage":language,"sourceRevision":revision,"textBlocks":[]});
    if provider != "auto" {
        v["providerMode"] = provider.into();
    }
    v
}
pub(super) unsafe fn handle(
    hwnd: HWND,
    state: &State,
    request: &Request,
    intent: &Intent,
    settings: &crate::app_settings_document::Document,
    text: &str,
) -> std::result::Result<Reply, Error> {
    if !state.lifetime.owns(hwnd)
        || !state.authorization.borrow().connected
        || intent.command != TRANSLATE
    {
        return Err(Error::AuthorityChanged);
    }
    match request {
        Request::Toggle { .. } => Ok(Reply::Toggled(false)),
        Request::Input => {
            let (language, provider) = settings.translation_options();
            Ok(Reply::Input(Some(named(
                text,
                language,
                provider,
                intent.revision,
            ))))
        }
        Request::Resources { image: false, .. } => Ok(Reply::Resources {
            image: None,
            store: None,
        }),
        Request::Resources { .. } => Err(Error::Denied),
        Request::Apply {
            command, outcome, ..
        } => {
            if command != TRANSLATE
                || outcome.plugin() != crate::extension_visual::TRANSLATE
                || outcome.generation() != intent.catalog.generation()
                || !intent.context.with(|ctx| {
                    intent.catalog.command(command, ctx).is_some_and(|c| {
                        c.scope() == outcome.scope()
                            && c.plugin() == outcome.plugin()
                            && c.permits("hook.unit.attachments.write")
                    })
                })
            {
                return Err(Error::Denied);
            }
            let translated = outcome
                .effects()
                .iter()
                .find_map(|effect| {
                    let p = effect.payload();
                    let data = &p["payload"];
                    if *effect.kind() != crate::loom_extension_session::EffectKind::AttachmentUpsert
                        || p["attachmentId"] != "neuro.official/text-translation.result"
                        || p["typeId"] != crate::extension_visual::TRANSLATION
                        || data["originalText"] != text
                        || data["sourceRevision"] != intent.revision
                    {
                        return None;
                    }
                    data["text"]
                        .as_str()
                        .filter(|t| !t.trim().is_empty() && t.len() <= 65536 && !t.contains('\0'))
                })
                .ok_or(Error::Wire)?;
            let _ = show(
                hwnd,
                None,
                Tone::Success,
                crate::ui_text::text("toast-ocr-translation"),
                d::silent_ocr_job::summarize(translated),
                Action::None,
                Some(6500),
            );
            Ok(Reply::Applied(Context::capture(state)))
        }
    }
}
#[test]
fn ocr_selection_named_input_does_not_disclose_document_or_other_rows() {
    assert_eq!(
        named("选段", "en", "auto", 7),
        json!({"text":"选段","targetLanguage":"en","sourceRevision":7,"textBlocks":[]})
    );
}
