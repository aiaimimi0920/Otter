//! Selection result contract and background pixel masking / SDR routing for boolean multi-region captures.
use crate::{
    capture_dynamic::{Frame, Mode, Outcome},
    capture_job::PreparedCapture,
    desktop::capture::CachedRequest,
};
use otter_core::{
    capture_boolean_region::{apply_mask_bgra_cancellable, EvaluatedRegion, GapFill},
    capture_commit_intent::Intent,
};
use std::sync::atomic::AtomicBool;
use windows::Win32::Foundation::{HWND, RECT};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct SelectedCapture {
    pub screen: RECT,
    pub intent: Intent,
    pub boolean_mask: Option<(EvaluatedRegion, GapFill)>,
    pub window_target: Option<crate::desktop::capture_window_clean::WindowCaptureTarget>,
}

impl SelectedCapture {
    pub(in crate::desktop) fn plain(screen: RECT, intent: Intent) -> Self {
        Self {
            screen,
            intent,
            boolean_mask: None,
            window_target: None,
        }
    }
}

pub(in crate::desktop) fn effective_mode(
    requested: Mode,
    mask: Option<&(EvaluatedRegion, GapFill)>,
) -> Mode {
    // Neither an unmasked RGB16 original nor a preview with a different gap
    // color may escape via archive/export. Only rectangular captures keep HDR.
    if mask.is_some_and(|(region, _)| region.is_non_rectangular()) {
        Mode::Sdr
    } else {
        requested
    }
}

pub(in crate::desktop) fn apply_mask_to_outcome(
    outcome: Outcome,
    mask: &(EvaluatedRegion, GapFill),
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    if !mask.0.is_non_rectangular() {
        return Ok(outcome);
    }
    let (mut preview, _) = outcome.frame.into_parts();
    let expected = crate::viewport::checked_image_bytes(preview.width, preview.height)
        .ok_or_else(|| "Boolean mask dimensions exceed image budget".to_owned())?;
    if preview.pixels.len() != expected {
        return Err("Boolean mask pixel buffer size mismatch".to_owned());
    }
    let pixels = preview
        .pixels
        .as_mut_unique()
        .ok_or_else(|| "Boolean mask requires an owned capture frame".to_owned())?;
    let cancelled = crate::blur::cancel_check(cancel);
    if !apply_mask_bgra_cancellable(
        &mask.0,
        pixels,
        (preview.width, preview.height),
        mask.1,
        cancelled,
    ) {
        return Err(if cancelled() {
            "Capture cancelled"
        } else {
            "Invalid boolean mask geometry"
        }
        .into());
    }
    Ok(Outcome {
        frame: Frame::Sdr(preview),
        ..outcome
    })
}

pub(super) unsafe fn wait_quick_masked(
    owner: HWND,
    screen: RECT,
    requested: Mode,
    mask: Option<(EvaluatedRegion, GapFill)>,
) -> Result<Option<Outcome>, String> {
    let mode = effective_mode(requested, mask.as_ref());
    if let Some(mask) = mask.filter(|(region, _)| region.is_non_rectangular()) {
        crate::desktop::capture::run_quiet(owner, screen, move |cancel| {
            let outcome = crate::desktop::capture::dynamic_region(screen, mode, true, 1.0, cancel)?;
            apply_mask_to_outcome(outcome, &mask, cancel)
        })
    } else {
        crate::desktop::capture::wait_quick(owner, screen, mode)
    }
}

pub(super) unsafe fn wait_cached_masked(
    owner: HWND,
    mut request: CachedRequest,
    mask: Option<(EvaluatedRegion, GapFill)>,
) -> Result<Option<PreparedCapture>, String> {
    request.mode = effective_mode(request.mode, mask.as_ref());
    if let Some(mask) = mask.filter(|(region, _)| region.is_non_rectangular()) {
        let screen = request.screen;
        crate::desktop::capture::run_quiet(owner, screen, move |cancel| {
            let outcome = crate::desktop::capture::dynamic_region(
                request.screen,
                request.mode,
                request.standard_region,
                request.gain,
                cancel,
            )?;
            let masked = apply_mask_to_outcome(outcome, &mask, cancel)?;
            PreparedCapture::prepare(
                masked,
                &request.profile,
                &request.stem,
                request.policy,
                cancel,
            )
            .map_err(|error| error.to_string())
        })
    } else {
        crate::desktop::capture::wait_cached(owner, request)
    }
}

pub(super) unsafe fn wait_quick_selection(
    owner: HWND,
    screen: RECT,
    mode: Mode,
    mask: Option<(EvaluatedRegion, GapFill)>,
    clean: Option<crate::desktop::capture_window_clean::WindowCaptureTarget>,
    soft_shadow: bool,
) -> Result<Option<Outcome>, String> {
    match clean {
        Some(target) => wait_quick_clean_window(owner, screen, target, soft_shadow),
        None => wait_quick_masked(owner, screen, mode, mask),
    }
}

pub(super) unsafe fn wait_cached_selection(
    owner: HWND,
    request: CachedRequest,
    mask: Option<(EvaluatedRegion, GapFill)>,
    clean: Option<crate::desktop::capture_window_clean::WindowCaptureTarget>,
    soft_shadow: bool,
) -> Result<Option<PreparedCapture>, String> {
    match clean {
        Some(target) => wait_cached_clean_window(owner, request, target, soft_shadow),
        None => wait_cached_masked(owner, request, mask),
    }
}

pub(super) unsafe fn wait_quick_clean_window(
    owner: HWND,
    screen: RECT,
    target: crate::desktop::capture_window_clean::WindowCaptureTarget,
    soft_shadow: bool,
) -> Result<Option<Outcome>, String> {
    crate::desktop::capture::run_quiet(owner, screen, move |cancel| {
        crate::desktop::capture_window_clean::capture(target, soft_shadow, cancel)
    })
}

pub(super) unsafe fn wait_cached_clean_window(
    owner: HWND,
    request: CachedRequest,
    target: crate::desktop::capture_window_clean::WindowCaptureTarget,
    soft_shadow: bool,
) -> Result<Option<PreparedCapture>, String> {
    let screen = request.screen;
    crate::desktop::capture::run_quiet(owner, screen, move |cancel| {
        let outcome = crate::desktop::capture_window_clean::capture(target, soft_shadow, cancel)?;
        PreparedCapture::prepare(
            outcome,
            &request.profile,
            &request.stem,
            request.policy,
            cancel,
        )
        .map_err(|error| error.to_string())
    })
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;
    use crate::capture_color::ScRgb;
    use otter_core::capture_boolean_region::{BooleanOp, BooleanRegion, Step};

    #[test]
    fn transparent_non_rectangular_mask_forces_sdr_and_drops_hdr_bypass() {
        let mut region = BooleanRegion::new([20, 20]);
        region.push_step(Step {
            op: BooleanOp::Union,
            rect: [0, 0, 4, 4],
        });
        region.push_step(Step {
            op: BooleanOp::Subtract,
            rect: [1, 1, 3, 3],
        });
        let eval = region.evaluate(None);
        assert_eq!(
            effective_mode(Mode::Auto, Some(&(eval.clone(), GapFill::Transparent))),
            Mode::Sdr
        );
        assert_eq!(
            effective_mode(Mode::Hdr, Some(&(eval.clone(), GapFill::White))),
            Mode::Sdr
        );
        let bytes = [0x4000u16; 4 * 4 * 4]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let src = ScRgb::new(&bytes, 4, 4, 32).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let outcome = Outcome {
            backend: crate::capture_dynamic::Backend::Wgc,
            frame: Frame::Hdr {
                image: src.to_hdr(0.01, 1000.0, 1.0, &stop).unwrap(),
                preview: src.to_sdr(320.0, 1.0, &stop).unwrap(),
            },
            reason: None,
            downgraded: false,
            display: None,
            diagnostic: None,
        };
        let masked = apply_mask_to_outcome(outcome, &(eval, GapFill::Transparent), &stop).unwrap();
        let Frame::Sdr(frame) = masked.frame else {
            panic!("masked non-rectangular outcome must stay SDR without HDR original")
        };
        assert_eq!(&frame.pixels[(4 + 1) * 4..(4 + 2) * 4], &[0, 0, 0, 0]);
        assert_eq!(frame.pixels[3], 255);
    }
}
