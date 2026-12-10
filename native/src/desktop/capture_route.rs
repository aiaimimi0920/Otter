//! Acquisition/delivery policy for capture commands; full-screen capture must not start region selection or window enumeration.
use super::*;
use crate::desktop::capture::Frame;

use otter_core::capture_commit_intent::Intent;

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
            NEW_PIN => (true, true, None),
            NEW_FULL_PIN => (true, false, None),
            SILENT_OCR => (true, true, Some(Intent::SilentOcr)),
            QUICK_SAVE => (true, true, Some(Intent::QuickSave)),
            LONG_RECORDING | LONG_VERTICAL | LONG_HORIZONTAL => (true, true, None),
            _ => return None,
        };
        Some(Self {
            new_pin,
            quick_region: matches!(command, COMMAND | NEW_PIN | SILENT_OCR | QUICK_SAVE),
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
            (NEW_FULL_PIN, true, false, None),
            (SILENT_OCR, true, true, Some(Intent::SilentOcr)),
            (QUICK_SAVE, true, true, Some(Intent::QuickSave)),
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
                matches!(command, COMMAND | NEW_PIN | SILENT_OCR | QUICK_SAVE)
            );
        }
        assert!(Route::resolve(usize::MAX).is_none());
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
