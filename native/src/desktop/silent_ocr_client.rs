//! Loom extension OCR session lifecycle, adaptive multi-band dispatch, and error classification.
use super::super::{capability_job::Source, extension_command_route, image::Image};
use crate::{
    loom_bridge_identity::Identity,
    loom_bridge_stream::Interrupt,
    loom_extension_session::{Error, Image as LoomImage, Prepared, Session, Target},
    loom_extension_snapshot::Snapshot,
};
use otter_core::silent_ocr_tiling::{Band, Plan};
use serde_json::json;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::Duration,
};

#[path = "silent_ocr_extract.rs"]
mod extract;

#[derive(Debug)]
pub(super) enum Failure {
    Cancelled,
    Offline(String),
    Execution(String),
}

fn sticker_context() -> crate::extension_when::Context<'static> {
    crate::extension_when::Context {
        kind: Some(crate::extension_when::UnitKind::Sticker),
        has_image: true,
        attachment_types: &[],
    }
}

pub(super) fn is_supported(catalog: &Snapshot) -> bool {
    catalog
        .command(extension_command_route::OCR, &sticker_context())
        .is_some_and(|cmd| cmd.permissions().is_some())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), Failure> {
    if cancel.load(Ordering::Acquire) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn classify_error(error: Error, cancel: &AtomicBool, opening: bool) -> Failure {
    if cancel.load(Ordering::Acquire) || matches!(error, Error::Cancelled) {
        return Failure::Cancelled;
    }
    let diag = format!("extension command: {error:?}");
    match &error {
        Error::Hook(_) | Error::Unavailable => Failure::Offline(diag),
        Error::Unsupported | Error::Closed if opening => Failure::Offline(diag),
        Error::Remote { code, .. }
            if matches!(
                code.as_str(),
                "plugin_not_active" | "extension_command_not_found"
            ) =>
        {
            Failure::Offline(diag)
        }
        _ => Failure::Execution(diag),
    }
}

fn can_bisect(error: &Error) -> bool {
    matches!(error, Error::Limit | Error::Closed)
        || matches!(
            error,
            Error::Remote { code, .. }
                if matches!(
                    code.as_str(),
                    "invalid_input"
                        | "runtime_fault"
                        | "extension_runtime_unavailable"
                        | "extension_runtime_busy"
                )
        )
}

fn open_session(
    identity: &Identity,
    catalog: &Snapshot,
    cancel: &AtomicBool,
    interrupt: &Mutex<Option<Interrupt>>,
) -> Result<Session, Failure> {
    check_cancel(cancel)?;
    let session = Session::open(identity, cancel).map_err(|e| classify_error(e, cancel, true))?;
    {
        let mut slot = interrupt.lock().unwrap_or_else(|e| e.into_inner());
        check_cancel(cancel)?;
        *slot = Some(
            session
                .interrupt()
                .map_err(|e| classify_error(e, cancel, true))?,
        );
    }
    if !session.snapshot().is_some_and(|s| s.same_catalog(catalog)) {
        return Err(Failure::Execution(
            "extension command: AuthorityChanged".into(),
        ));
    }
    Ok(session)
}

pub(super) fn run_ocr(
    source: Source,
    catalog: &Snapshot,
    target: &Target,
    image: &Image,
    cancel: &AtomicBool,
    interrupt: &Mutex<Option<Interrupt>>,
) -> Result<Option<String>, Failure> {
    check_cancel(cancel)?;
    let plan = Plan::build(image.width, image.height, &image.pixels)
        .ok_or_else(|| Failure::Execution("invalid silent OCR image geometry".into()))?;
    let identity = match source {
        Source::Fixed(id) => id,
        Source::Discovery(cfg) => cfg
            .load()
            .map_err(|e| Failure::Offline(format!("extension discovery: {e:?}")))?,
    };
    let mut runner = Runner {
        identity: &identity,
        catalog,
        target,
        image,
        plan: &plan,
        cancel,
        interrupt,
        session: Some(open_session(&identity, catalog, cancel, interrupt)?),
    };
    let quick = plan.bands().len() > 1;
    let mut chunks = Vec::with_capacity(plan.bands().len());
    for &band in plan.bands() {
        runner.exec(band, quick, 0, &mut chunks)?;
    }
    Ok(extract::non_blank(&chunks.join("\n")))
}

struct Runner<'a> {
    identity: &'a Identity,
    catalog: &'a Snapshot,
    target: &'a Target,
    image: &'a Image,
    plan: &'a Plan,
    cancel: &'a AtomicBool,
    interrupt: &'a Mutex<Option<Interrupt>>,
    session: Option<Session>,
}

impl Runner<'_> {
    fn exec(
        &mut self,
        band: Band,
        quick: bool,
        depth: u8,
        out: &mut Vec<String>,
    ) -> Result<(), Failure> {
        check_cancel(self.cancel)?;
        if self.session.is_none() {
            for _ in 0..11 {
                check_cancel(self.cancel)?;
                thread::sleep(Duration::from_millis(20));
            }
            self.session = Some(open_session(
                self.identity,
                self.catalog,
                self.cancel,
                self.interrupt,
            )?);
        }
        let tile = if self.plan.is_passthrough() && depth == 0 {
            None
        } else {
            let (width, height, pixels) = self
                .plan
                .materialize(&self.image.pixels, band)
                .ok_or_else(|| Failure::Execution("OCR band staging budget exceeded".into()))?;
            Some(Image {
                width,
                height,
                pixels,
            })
        };
        let upload = tile.as_ref().unwrap_or(self.image);
        let input = if quick {
            json!({ "mode": "quick" })
        } else {
            json!({})
        };
        let res = self.session.as_mut().expect("open session").invoke(
            extension_command_route::OCR,
            &sticker_context(),
            self.target,
            |access| {
                let mut prepared = Prepared::new(input)?;
                if access.image_allowed() {
                    let png = super::super::export::png_raw(upload, self.cancel)
                        .map_err(|_| Error::Limit)?;
                    prepared = prepared.image(LoomImage::new("image/png", &png)?);
                }
                Ok(prepared)
            },
            self.cancel,
        );
        match res {
            Ok(outcome) => {
                if let Some(text) = extract::extract_text(&outcome) {
                    out.push(text);
                }
                Ok(())
            }
            Err(err) => {
                self.session = None;
                if !self.cancel.load(Ordering::Acquire) && depth < 2 && can_bisect(&err) {
                    if let Some([top, bottom]) = self.plan.bisect(band) {
                        self.exec(top, true, depth + 1, out)?;
                        return self.exec(bottom, true, depth + 1, out);
                    }
                }
                Err(classify_error(err, self.cancel, false))
            }
        }
    }
}
