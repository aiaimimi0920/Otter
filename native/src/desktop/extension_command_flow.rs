//! OCR to named text to translation over one sequential connection; obtain a fresh one-shot permit before every actual image/attachment read.
use super::{
    extension_command_bridge::{Port, Reply, Request},
    extension_command_route::{Context, OCR, OCR_OVERLAY, TRANSLATE, TRANSLATION_OVERLAY},
};
use crate::{
    loom_extension_session::{Attachment, Error, Image, Prepared, Session, Target},
    loom_extension_snapshot::Snapshot,
};
use serde_json::{json, Value};
use std::sync::Arc;
pub(super) struct Spec {
    pub(super) catalog: Arc<Snapshot>,
    pub(super) target: Target,
    pub(super) context: Context,
    pub(super) command: String,
    pub(super) input: Value,
}
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cause {
    Cancelled,
    InvalidInput,
    RuntimeFault,
    Remote,
    Denied,
    Unavailable,
    Timeout,
    Protocol,
    Worker,
}

impl Cause {
    // Never log a remote message, an arbitrary remote code, or the user's text.
    pub(super) fn classify(error: &Error) -> Self {
        match error {
            Error::Cancelled => Self::Cancelled,
            Error::Remote { code, .. } => match code.as_str() {
                "invalid_input" => Self::InvalidInput,
                "runtime_fault" => Self::RuntimeFault,
                _ => Self::Remote,
            },
            Error::Denied | Error::AuthorityChanged => Self::Denied,
            Error::Unavailable | Error::Closed | Error::Hook(_) => Self::Unavailable,
            Error::Timeout => Self::Timeout,
            _ => Self::Protocol,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Extension,
    Ocr,
    Translation,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failure(Step, Cause);
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self(Step::Extension, Cause::classify(&error))
    }
}
impl Failure {
    pub(super) fn worker() -> Self {
        Self(Step::Extension, Cause::Worker)
    }
    pub(super) fn at(command: &str, error: Error) -> Self {
        let step = match command {
            OCR => Step::Ocr,
            TRANSLATE => Step::Translation,
            _ => Step::Extension,
        };
        Self(step, Cause::classify(&error))
    }
    pub(super) fn notice(&self) -> Option<(&'static str, &'static str)> {
        if self.1 == Cause::Cancelled {
            return None;
        }
        Some(match self.0 {
            Step::Ocr => ("integration-ocr-incomplete", "integration-ocr-retry"),
            Step::Translation => (
                "integration-translation-incomplete",
                "integration-translation-retry",
            ),
            Step::Extension => (
                "integration-extension-incomplete",
                "integration-extension-retry",
            ),
        })
    }
}

pub(super) fn run(session: &mut Session, mut spec: Spec, port: &Port) -> Result<(), Failure> {
    if !session
        .snapshot()
        .is_some_and(|s| s.same_catalog(&spec.catalog))
    {
        return Err(Error::AuthorityChanged.into());
    }
    if let Some(translation) = match spec.command.as_str() {
        OCR_OVERLAY => Some(false),
        TRANSLATION_OVERLAY => Some(true),
        _ => None,
    } {
        if toggle(session, &spec, translation, port)? {
            return Ok(());
        }
        spec.command = if translation { TRANSLATE } else { OCR }.into();
    }
    let context = spec.context.with(|context| {
        let command = spec
            .catalog
            .command(&spec.command, context)
            .ok_or(Error::Unavailable)?;
        Ok(
            match command.payload().and_then(|p| p.get("inputContext")) {
                None => false,
                Some(v)
                    if v == "ocr-text.v1"
                        && session.supports_ocr_text()
                        && command.permits("hook.unit.attachments.read") =>
                {
                    true
                }
                _ => return Err(Error::Unsupported),
            },
        )
    })?;
    let input = if context {
        // Named input has independent checkOnly; translation-plugin opaque read authority must not expose OCR attachments.
        spec.context.with(|context| {
            session.authorize(&spec.command, context, &spec.target, &port.cancel)
        })?;
        let toggle_type = spec.context.with(|context| {
            spec.catalog.command(&spec.command, context).and_then(|c| {
                c.payload()
                    .and_then(|p| p.get("toggleAttachmentType"))
                    .cloned()
            })
        });
        if let Some(kind) = toggle_type {
            if kind != crate::extension_visual::TRANSLATION {
                return Err(Error::Unsupported.into());
            }
            permitted_toggle(&spec, true)?;
            if matches!(
                port.ask(Request::Toggle { translation: true })?,
                Reply::Toggled(true)
            ) {
                return Ok(());
            }
        }
        match input(port)? {
            Some(value) => value,
            None => {
                spec.context = invoke(session, &spec, OCR, json!({}), port)
                    .map_err(|error| Failure::at(OCR, error))?;
                input(port)
                    .and_then(|value| value.ok_or(Error::Unavailable))
                    .map_err(|error| Failure::at(OCR, error))?
            }
        }
    } else {
        spec.input.clone()
    };
    invoke(session, &spec, &spec.command, input, port)
        .map_err(|error| Failure::at(&spec.command, error))?;
    Ok(())
}
fn permitted_toggle(spec: &Spec, translation: bool) -> Result<(), Error> {
    spec.context.with(|context| {
        let c = spec
            .catalog
            .command(&spec.command, context)
            .ok_or(Error::Unavailable)?;
        if c.plugin()
            != if translation {
                crate::extension_visual::TRANSLATE
            } else {
                crate::extension_visual::OCR
            }
            || !c.permits("hook.unit.attachments.read")
            || !c.permits("hook.unit.attachments.write")
        {
            return Err(Error::Denied);
        }
        Ok(())
    })
}
fn toggle(
    session: &mut Session,
    spec: &Spec,
    translation: bool,
    port: &Port,
) -> Result<bool, Error> {
    permitted_toggle(spec, translation)?;
    spec.context
        .with(|context| session.authorize(&spec.command, context, &spec.target, &port.cancel))?;
    match port.ask(Request::Toggle { translation })? {
        Reply::Toggled(changed) => Ok(changed),
        _ => Err(Error::Wire),
    }
}
fn input(port: &Port) -> Result<Option<Value>, Error> {
    match port.ask(Request::Input)? {
        Reply::Input(input) => Ok(input),
        _ => Err(Error::Wire),
    }
}
fn invoke(
    session: &mut Session,
    spec: &Spec,
    command: &str,
    input: Value,
    port: &Port,
) -> Result<Context, Error> {
    let mut formula = None;
    let outcome = spec.context.with(|context| {
        session.invoke(
            command,
            context,
            &spec.target,
            |access| {
                let (image, store) = match port.ask(Request::Resources {
                    image: access.image_allowed(),
                    attachments: access.attachments_allowed(),
                })? {
                    Reply::Formula(upload)
                        if access.image_allowed() && !access.attachments_allowed() =>
                    {
                        let (prepared, plan) = upload.prepare(&port.cancel)?;
                        formula = Some(plan);
                        return Ok(prepared);
                    }
                    Reply::Resources { image, store } => (image, store),
                    Reply::MaskBase(source) if access.image_allowed() => (
                        Some(
                            source
                                .compose_clean_base(&port.cancel)
                                .map_err(|_| Error::Unavailable)?,
                        ),
                        None,
                    ),
                    _ => return Err(Error::Wire),
                };
                port.check()?;
                let mut prepared = Prepared::new(input)?;
                if access.image_allowed() {
                    let image = image.ok_or(Error::Unavailable)?;
                    let png =
                        super::export::png_raw(&image, &port.cancel).map_err(|_| Error::Limit)?;
                    prepared = prepared.image(Image::new("image/png", &png)?);
                }
                if let Some(store) = store {
                    for item in store
                        .items()
                        .iter()
                        .filter(|i| i.attachment.plugin() == access.plugin())
                    {
                        prepared = prepared
                            .attachment(Attachment::from_validated(item.attachment.clone()))?;
                    }
                }
                port.check()?;
                Ok(prepared)
            },
            &port.cancel,
        )
    })?;
    port.check()?;
    let formula = formula
        .map(|plan| plan.convert(&outcome, &spec.catalog))
        .transpose()?;
    port.check()?;
    match port.ask(Request::Apply {
        command: command.into(),
        formula,
        outcome,
    })? {
        Reply::Applied(context) => Ok(context),
        _ => Err(Error::Wire),
    }
}
