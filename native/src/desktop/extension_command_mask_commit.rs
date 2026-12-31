//! Validate OCR against a private attachment store; masking must not replay any other effects.
use super::*;
use crate::desktop as d;

pub(super) unsafe fn apply(
    hwnd: HWND,
    state: &State,
    intent: &Intent,
    command: &str,
    outcome: &crate::loom_extension_session::Outcome,
) -> std::result::Result<Reply, Error> {
    if !state.lifetime.owns(hwnd)
        || command != extension_command_route::OCR
        || outcome.generation() != intent.catalog.generation()
        || outcome.plugin() != crate::extension_visual::OCR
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
    let mut clone = state.extension_document.borrow().store.clone();
    let effect = outcome
        .effects()
        .iter()
        .find(|e| {
            *e.kind() == crate::loom_extension_session::EffectKind::AttachmentUpsert
                && e.payload()["attachmentId"] == "neuro.official/ocr.result"
        })
        .ok_or(Error::Unavailable)?;
    clone
        .upsert(
            &intent.catalog,
            outcome.scope(),
            intent.revision,
            intent.revision,
            effect.payload().clone(),
        )
        .map_err(|_| Error::Wire)?;
    let data = clone
        .items()
        .iter()
        .find(|i| {
            i.attachment.id() == "neuro.official/ocr.result"
                && i.attachment.schema() == "1"
                && i.attachment.type_id() == crate::extension_visual::OCR_RESULT
        })
        .and_then(|i| i.attachment.payload())
        .ok_or(Error::Wire)?;
    d::sensitive_review::received(hwnd, state, data).map_err(|_| Error::Unavailable)?;
    Ok(Reply::Applied(Context::capture(state)))
}
