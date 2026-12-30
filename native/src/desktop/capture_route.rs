//! Acquisition/delivery policy for capture commands; full-screen capture must not start region selection or window enumeration.
use super::*;
use crate::desktop::capture::Frame;

use otter_core::capture_commit_intent::Intent;

// A staged silent capture may already own its action toast. Use an independent,
// document-owned notice so failures never displace the pending user action.
pub(in crate::desktop) unsafe fn report_start_failure(
    hwnd: HWND,
    state: &State,
    title: &str,
    error: &Error,
) {
    use crate::desktop::extension_notices::{show_kind, Kind};
    if !state.lifetime.owns(hwnd) || state.exit_requested.get() || state.session_end.paused() {
        return;
    }
    let reason = error.message();
    let message = if reason.is_empty() {
        error.to_string()
    } else {
        reason
    };
    if let Err(failure) = show_kind(
        hwnd,
        state,
        None,
        crate::ui_text::text(title),
        &message,
        Kind::Error,
    ) {
        eprintln!("native-capture-feedback: {}", failure.code());
        crate::desktop::modal_message::show(
            Some(hwnd),
            &HSTRING::from(message),
            w!("Otter"),
            MB_OK | MB_ICONWARNING,
        );
    }
}

pub(super) unsafe fn report_failure(hwnd: HWND, intent: Option<Intent>, result: Result<()>) {
    if let Err(error) = result {
        if matches!(intent, Some(Intent::SilentOcr | Intent::QuickSave)) {
            crate::desktop::silent_capture_toast::report_capture_failure(hwnd, &error);
        } else if IsWindow(Some(hwnd)).as_bool() {
            crate::desktop::modal_message::show(
                Some(hwnd),
                &HSTRING::from(crate::ui_text::format1(
                    "capture-failed",
                    "error",
                    error.to_string(),
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}

pub(super) fn freeze(
    capture: impl FnOnce() -> Result<Frame>,
    snapshot: impl FnOnce() -> Result<Vec<RECT>>,
    select: impl FnOnce(Image, POINT, Vec<RECT>) -> Result<Option<(Image, POINT)>>,
) -> Result<Option<(Image, POINT)>> {
    let frame = capture()?;
    select(frame.image, frame.origin, snapshot()?)
}

pub(super) struct Route {
    pub new_pin: bool,
    pub quick_region: bool,
    pub preset_intent: Option<Intent>,
    region: bool,
}
impl Route {
    pub fn resolve(command: usize) -> Option<Self> {
        let (new_pin, region, preset_intent) = match command {
            COMMAND => (false, true, None),
            FULL_SCREEN => (false, false, None),
            NEW_PIN | FROZEN => (true, true, None),
            NEW_FULL_PIN => (true, false, None),
            SILENT_OCR => (true, true, Some(Intent::SilentOcr)),
            QUICK_SAVE => (true, true, Some(Intent::QuickSave)),
            QUICK_ACCESS => (true, true, Some(Intent::QuickAccess)),
            LONG_RECORDING | LONG_VERTICAL | LONG_HORIZONTAL => (true, true, None),
            _ => return None,
        };
        Some(Self {
            new_pin,
            quick_region: matches!(
                command,
                COMMAND | NEW_PIN | SILENT_OCR | QUICK_SAVE | QUICK_ACCESS
            ),
            preset_intent,
            region,
        })
    }

    pub fn acquire_with(
        &self,
        snapshot: impl FnOnce() -> Result<Vec<RECT>>,
        capture: impl FnOnce() -> Result<Frame>,
        select: impl FnOnce(Image, POINT, Vec<RECT>) -> Result<Option<(Image, POINT)>>,
    ) -> Result<Option<(Image, Option<POINT>)>> {
        let windows = if self.region { snapshot()? } else { Vec::new() };
        let frame = capture()?;
        if self.region {
            select(frame.image, frame.origin, windows)
                .map(|result| result.map(|(image, origin)| (image, Some(origin))))
        } else {
            Ok(Some((frame.image, Some(frame.origin))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_separate_selection_and_document_delivery() {
        for (command, new_pin, region, preset) in [
            (COMMAND, false, true, None),
            (FULL_SCREEN, false, false, None),
            (NEW_PIN, true, true, None),
            (FROZEN, true, true, None),
            (NEW_FULL_PIN, true, false, None),
            (SILENT_OCR, true, true, Some(Intent::SilentOcr)),
            (QUICK_SAVE, true, true, Some(Intent::QuickSave)),
            (QUICK_ACCESS, true, true, Some(Intent::QuickAccess)),
            (LONG_VERTICAL, true, true, None),
            (LONG_RECORDING, true, true, None),
            (LONG_HORIZONTAL, true, true, None),
        ] {
            let route = Route::resolve(command).unwrap();
            assert_eq!(
                (route.new_pin, route.region, route.preset_intent),
                (new_pin, region, preset)
            );
            assert_eq!(
                route.quick_region,
                matches!(
                    command,
                    COMMAND | NEW_PIN | SILENT_OCR | QUICK_SAVE | QUICK_ACCESS
                )
            );
        }
        assert!(Route::resolve(usize::MAX).is_none());
    }
    #[test]
    fn frozen_pixels_precede_window_enumeration_and_cancellation_drops_the_frame() {
        for cancel in [true, false] {
            let pixel = std::cell::Cell::new(17);
            let result = freeze(
                || {
                    Ok(Frame {
                        image: Image {
                            width: 1,
                            height: 1,
                            pixels: vec![pixel.get(), 0, 0, 255].into(),
                        },
                        origin: POINT { x: -40, y: 8 },
                    })
                },
                || {
                    pixel.set(200);
                    Ok(vec![])
                },
                |image, origin, _| {
                    assert_eq!(pixel.get(), 200);
                    assert_eq!(image.pixels[0], 17);
                    Ok((!cancel).then_some((image, origin)))
                },
            )
            .unwrap();
            assert_eq!(
                result.map(|(image, p)| (image.pixels[0], p.x, p.y)),
                (!cancel).then_some((17, -40, 8))
            );
        }
    }
    #[test]
    fn full_capture_never_enumerates_or_selects_and_preserves_pixels_and_origin() {
        for command in [FULL_SCREEN, NEW_FULL_PIN] {
            let pixels: crate::pixels::Pixels = vec![255; 16].into();
            let original = pixels.clone();
            let count = std::cell::Cell::new(0);
            let result = Route::resolve(command)
                .unwrap()
                .acquire_with(
                    || panic!("Full capture must not enumerate windows"),
                    || {
                        count.set(count.get() + 1);
                        Ok(Frame {
                            image: Image {
                                width: 2,
                                height: 2,
                                pixels,
                            },
                            origin: POINT { x: -1920, y: 80 },
                        })
                    },
                    |_, _, _| panic!("Full capture must not open selector"),
                )
                .unwrap()
                .unwrap();
            assert_eq!(count.get(), 1);
            assert!(result.0.pixels.same_storage(&original));
            let origin = result.1.unwrap();
            assert_eq!((origin.x, origin.y), (-1920, 80));
        }
    }
    #[test]
    fn region_cancellation_is_preserved_and_capture_failure_skips_selector() {
        let route = Route::resolve(NEW_PIN).unwrap();
        let result = route
            .acquire_with(
                || Ok(Vec::new()),
                || {
                    Ok(Frame {
                        image: Image {
                            width: 1,
                            height: 1,
                            pixels: vec![255; 4].into(),
                        },
                        origin: POINT::default(),
                    })
                },
                |_, _, _| Ok(None),
            )
            .unwrap();
        assert!(result.is_none());
        assert!(route
            .acquire_with(
                || Ok(Vec::new()),
                || Err(Error::new(E_FAIL, "fixture capture failure")),
                |_, _, _| panic!("No selection after capture failure")
            )
            .is_err());
    }
}
