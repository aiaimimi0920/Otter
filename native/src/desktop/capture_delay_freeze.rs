//! One-shot selection and delivery. Neither mode inherits Quick Access or edit intents.
use super::*;
use crate::desktop;

pub(in crate::desktop) unsafe fn select_delay_region(
    _hwnd: HWND,
    state: &State,
) -> Result<Option<RECT>> {
    if !desktop::capture_countdown::ready(state) || !exclusive_available(state) {
        return Ok(None);
    }
    let Some(_capture) = desktop::file_dialog::Guard::begin(&state.capture_active) else {
        return Ok(None);
    };
    let Some(_dialog) = desktop::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(None);
    };
    let _pause = state.long_recorder.pause();
    state.canvas.borrow_mut().cancel_gesture();
    if !GetCapture().is_invalid() {
        let _ = ReleaseCapture();
    }
    let last = state.capture_history.borrow().last_region.clone();
    let _qa_suspend = desktop::quick_access_dock::CaptureSuspendGuard::enter();
    desktop::capture_region::select_delayed(desktop::capture_windows::candidates()?, last)
}

pub(in crate::desktop) unsafe fn delayed(
    hwnd: HWND,
    state: &State,
    region: Option<RECT>,
) -> Result<()> {
    if !desktop::capture_countdown::ready(state) || !exclusive_available(state) {
        return Ok(());
    }
    let Some(_capture) = desktop::file_dialog::Guard::begin(&state.capture_active) else {
        return Ok(());
    };
    let Some(_dialog) = desktop::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(());
    };
    let _pause = state.long_recorder.pause();
    run_delivery(hwnd, state, true, |_| {
        let _qa_suspend = desktop::quick_access_dock::CaptureSuspendGuard::enter();
        let _icons = desktop::desktop_icons::TempHideGuard::enter(
            state.interaction_extras.get().hide_desktop_icons,
        );
        let Some(region) = region else {
            return route::freeze(
                desktop::capture::virtual_desktop,
                desktop::capture_windows::snapshot,
                desktop::capture_region::select_positioned,
            )
            .map(frozen);
        };
        let width = region.right.saturating_sub(region.left);
        let height = region.bottom.saturating_sub(region.top);
        let image = desktop::capture::region(region.left, region.top, width, height)?;
        Ok(Some(Delivery::Delayed(
            image,
            POINT {
                x: region.left,
                y: region.top,
            },
        )))
    })
}

fn frozen(selection: Option<(Image, POINT)>) -> Option<Delivery> {
    selection.map(|(image, origin)| Delivery::Delayed(image, origin))
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn capture_delay_freeze_routes_only_the_selected_frame_or_cancels() {
    assert!(frozen(None).is_none());
    let image = Image {
        width: 1,
        height: 1,
        pixels: vec![1, 2, 3, 255].into(),
    };
    let point = POINT { x: -300, y: 40 };
    let Some(Delivery::Delayed(frame, origin)) = frozen(Some((image, point))) else {
        panic!("not one pin")
    };
    assert_eq!(origin, point);
    assert_eq!(&frame.pixels[..], &[1, 2, 3, 255]);
}
