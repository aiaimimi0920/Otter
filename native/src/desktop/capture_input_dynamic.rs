//! Final capture after release selection; ordinary selections do not pre-capture pixels, preserving original dynamic range and delivery transactions.
use super::*;
use crate::desktop::capture_boolean_mask_delivery::{self, SelectedCapture};
pub(in crate::desktop) enum Delivery {
    Copy(Image, POINT),
    Export(Image),
    SilentOcr(Image, POINT),
    QuickSave(Image, POINT),
    QuickAccess {
        image: Image,
        origin: POINT,
        remember_rect: Option<RECT>,
        meta: Option<crate::desktop::capture_window_meta::Meta>,
    },
    Delayed(Image, POINT),
    Image(Image, Option<POINT>),
    Long(Image, POINT, crate::long_capture::Axis, (u32, u32)),
    Prepared {
        prepared: Box<crate::capture_job::PreparedCapture>,
        origin: POINT,
        meta: Option<crate::desktop::capture_window_meta::Meta>,
        edit: bool,
        translate: bool,
        remember_rect: Option<RECT>,
    },
}
pub(in crate::desktop) fn recording_context(
    output: &super::long_capture_dialog::Output,
) -> Result<(POINT, crate::capture_job::Context)> {
    let origin = POINT {
        x: output.source_region.left,
        y: output.source_region.top,
    };
    let width = u32::try_from(output.source_region.width)
        .map_err(|_| Error::new(E_INVALIDARG, "Invalid recorded capture width"))?;
    let height = u32::try_from(output.source_region.height)
        .map_err(|_| Error::new(E_INVALIDARG, "Invalid recorded capture height"))?;
    screen(origin, width, height)?;
    let mut context = crate::capture_job::Context::region(Some(origin), width, height, "gdi");
    context.kind = crate::session_capture::Kind::Long;
    context.axis = output.axis.map(|axis| match axis {
        crate::long_capture::Axis::Vertical => crate::session_capture::Axis::Vertical,
        crate::long_capture::Axis::Horizontal => crate::session_capture::Axis::Horizontal,
    });
    context.recording = Some(crate::session_capture::Recording {
        frame_count: output.frame_count,
        direction: output.direction.map(|direction| match direction {
            crate::long_capture::Direction::Up => crate::session_capture::Direction::Up,
            crate::long_capture::Direction::Down => crate::session_capture::Direction::Down,
            crate::long_capture::Direction::Left => crate::session_capture::Direction::Left,
            crate::long_capture::Direction::Right => crate::session_capture::Direction::Right,
        }),
        spatial_position: output.spatial_position.map(|(x, y)| [x, y]),
    });
    Ok((origin, context))
}
fn screen(origin: POINT, width: u32, height: u32) -> Result<RECT> {
    crate::viewport::checked_image_bytes(width, height)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid capture region dimensions"))?;
    let right = i32::try_from(i64::from(origin.x) + i64::from(width))
        .map_err(|_| Error::new(E_INVALIDARG, "Capture region overflows desktop coordinates"))?;
    let bottom = i32::try_from(i64::from(origin.y) + i64::from(height))
        .map_err(|_| Error::new(E_INVALIDARG, "Capture region overflows desktop coordinates"))?;
    Ok(RECT {
        left: origin.x,
        top: origin.y,
        right,
        bottom,
    })
}
pub(super) fn acquire_with<T>(
    new_pin: bool,
    select: impl FnOnce() -> Result<Option<SelectedCapture>>,
    owner: impl Fn() -> Result<bool>,
    confirm_replace: impl FnOnce() -> bool,
    capture: impl FnOnce(SelectedCapture) -> Result<Option<T>>,
) -> Result<Option<T>> {
    let Some(selected) = select()? else {
        return Ok(None);
    };
    if !owner()? {
        return Ok(None);
    }
    // Both the selector and the discard prompt pump messages. Never prompt for
    // another document or acquire pixels on an expired confirmation.
    if !new_pin && selected.intent == Intent::Pin && (!confirm_replace() || !owner()?) {
        return Ok(None);
    }
    capture(selected)
}
pub(super) unsafe fn prepare(
    hwnd: HWND,
    state: &State,
    selected: SelectedCapture,
) -> Result<Option<Delivery>> {
    let intent = selected.intent;
    let remember_rect = selected.boolean_mask.is_none().then_some(selected.screen);
    let wincap = state.interaction_extras.get().window_capture;
    let (clean_target, screen) = crate::desktop::capture_window_clean::resolve_selection(
        wincap,
        selected.boolean_mask.is_some(),
        selected.window_target,
        selected.screen,
    );
    let mask = std::cell::Cell::new(selected.boolean_mask);
    let mode = crate::capture_dynamic::Mode::parse(
        std::env::var("OTTER_CAPTURE_DYNAMIC_RANGE").ok().as_deref(),
    );
    // The selector (and any replacement confirmation) must leave the compositor before sampling.
    crate::desktop::smoke_timing::run("capture-release-flush", || DwmFlush())?;
    let clean = clean_target.is_some();
    let shadow = clean && wincap.soft_shadow;
    let mut delivery = prepare_with(
        screen,
        clean,
        intent,
        || {
            crate::desktop::smoke_timing::run("capture-acquire-preview", || {
                capture_boolean_mask_delivery::wait_quick_selection(
                    hwnd,
                    screen,
                    mode,
                    mask.take(),
                    clean_target,
                    wincap.soft_shadow,
                )
            })
            .map_err(|error| Error::new(E_FAIL, error))
        },
        |origin| {
            let root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
            let local = std::env::var_os("LOCALAPPDATA");
            let profile =
                crate::settings_profile::select(None, root.as_deref(), local.as_deref(), false)
                    .map_err(|error| Error::new(E_FAIL, error))?
                    .and_then(|selection| selection.path.parent().map(|path| path.to_owned()))
                    .ok_or_else(|| Error::new(E_FAIL, "Missing native capture profile"))?;
            let meta = crate::desktop::capture_window_meta::region(
                &state.naming.borrow(),
                origin,
                screen.right.abs_diff(screen.left),
                screen.bottom.abs_diff(screen.top),
            );
            crate::desktop::smoke_timing::run("capture-acquire-and-stage", || {
                let req = crate::desktop::capture::CachedRequest {
                    screen,
                    mode,
                    standard_region: true,
                    gain: 1.0,
                    profile,
                    stem: "Otter_hdr_capture".into(),
                    policy: state.cache_policy.get(),
                };
                capture_boolean_mask_delivery::wait_cached_selection(
                    hwnd,
                    req,
                    mask.take(),
                    clean_target,
                    wincap.soft_shadow,
                )
            })
            .map(|result| result.map(|prepared| (prepared, meta)))
            .map_err(|error| Error::new(E_FAIL, error))
        },
    )?;
    crate::desktop::quick_access_actions::finalize_delivery(
        state,
        &mut delivery,
        remember_rect,
        screen,
        clean,
        shadow,
    );
    Ok(delivery)
}
fn prepare_with(
    screen: RECT,
    clean: bool,
    intent: Intent,
    direct: impl FnOnce() -> Result<Option<crate::capture_dynamic::Outcome>>,
    document: impl FnOnce(
        POINT,
    ) -> Result<
        Option<(
            crate::capture_job::PreparedCapture,
            Option<crate::desktop::capture_window_meta::Meta>,
        )>,
    >,
) -> Result<Option<Delivery>> {
    let origin = POINT {
        x: screen.left,
        y: screen.top,
    };
    match intent {
        Intent::Pin | Intent::PinAndEdit | Intent::PinAndTranslate => Ok(document(origin)?.map(
            |(prepared, meta)| Delivery::Prepared {
                prepared: Box::new(prepared),
                origin,
                meta,
                edit: intent == Intent::PinAndEdit,
                translate: intent == Intent::PinAndTranslate,
                remember_rect: Some(screen),
            },
        )),
        Intent::CopyOnly
        | Intent::ExportDialog
        | Intent::SilentOcr
        | Intent::QuickSave
        | Intent::QuickAccess => direct()?
            .map(|outcome| {
                let frame = crate::desktop::capture_window_clean::checked_preview(
                    outcome.frame,
                    screen,
                    clean,
                )
                .map_err(|_| Error::new(E_INVALIDARG, "Invalid capture preview"))?;
                let image = Image {
                    width: frame.width,
                    height: frame.height,
                    pixels: frame.pixels,
                };
                Ok(match intent {
                    Intent::CopyOnly => Delivery::Copy(image, origin),
                    Intent::ExportDialog => Delivery::Export(image),
                    Intent::SilentOcr => Delivery::SilentOcr(image, origin),
                    Intent::QuickSave => Delivery::QuickSave(image, origin),
                    Intent::QuickAccess => Delivery::QuickAccess {
                        image,
                        origin,
                        remember_rect: Some(screen),
                        meta: None,
                    },
                    _ => unreachable!(),
                })
            })
            .transpose(),
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_release_delivery_tests.rs"]
mod release_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_input_dynamic_tests.rs"]
mod tests;
