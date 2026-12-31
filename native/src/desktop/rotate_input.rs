//! Whole-image 90-degree rotation host: pre-measures upright text on the UI thread, dispatches
//! single-flight worker execution, swaps pin HWND dimensions around screen center, and commits undoably.
use super::{canvas::Canvas, State};
use crate::{
    editor::EditError, editor_rotate90::Rotate90Plan, flip_job::Error, raster_rotate90::Turn90,
};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostMessageW, SetTimer, MB_ICONERROR, MB_OK, WM_CLOSE,
};

pub(super) const CCW: usize = 0x1034;
pub(super) const CW: usize = 0x1035;
pub(super) const TIMER: usize = 0x4F9E;

pub(super) fn busy(state: &State) -> bool {
    state.crop_job.borrow().is_some()
        || state.flip_job.borrow().is_busy()
        || state.erase_job.borrow().is_busy()
        || state.resize_job.borrow().is_busy()
        || state.rasterize_job.borrow().is_some()
}

pub(super) fn settings_can_orient(state: &State, c: &Canvas) -> bool {
    c.minified.is_none()
        && !state.is_art()
        && !state.pin_locked.get()
        && !state.live_pin.get()
        && !c.live_pin
        && (c.editor.layers().is_some() || state.resolved_display.borrow().is_some())
}

pub(super) unsafe fn execute_setting(owner: HWND, state: &State, id: u16) {
    if !available(state) {
        return;
    }
    match id {
        super::pin_settings::FLIP_X => {
            super::flip_input::start(owner, state, super::flip_input::HORIZONTAL)
        }
        super::pin_settings::FLIP_Y => {
            super::flip_input::start(owner, state, super::flip_input::VERTICAL)
        }
        super::pin_settings::ROTATE_CCW => start(owner, state, CCW),
        super::pin_settings::ROTATE_CW => start(owner, state, CW),
        _ => {}
    }
}

pub(super) fn available(state: &State) -> bool {
    !busy(state)
        && !state.group_locked.get()
        && !state.pin_locked.get()
        && !state.is_art()
        && !state.live_pin.get()
        && state.canvas.try_borrow().is_ok_and(|c| {
            c.minified.is_none()
                && !c.live_pin
                && (c.editor.layers().is_some() || state.resolved_display.borrow().is_some())
        })
}

pub(super) unsafe fn start(hwnd: HWND, state: &State, command: usize) {
    if !available(state) {
        return;
    }
    let turn = match command {
        CCW => Turn90::CounterClockwise,
        CW => Turn90::Clockwise,
        _ => return,
    };
    if !super::display_edit::prepare_content(state) {
        return;
    }
    super::crop_input::preview::hide(state);
    super::crop_input::ghost::hide(state);
    let prepared = {
        let mut canvas = state.canvas.borrow_mut();
        canvas.cancel_gesture();
        canvas.editor.prepare_rotate90(turn, |text| {
            super::annotation_text::measure_flip_metrics(text).map_err(|_| EditError::InvalidPoint)
        })
    };
    let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
    let plan = match prepared {
        Ok(Some(plan)) => plan,
        Ok(None) => return,
        Err(error) => {
            report(hwnd, &format!("{error:?}"));
            return;
        }
    };
    if !plan.requires_effect_compute() {
        match plan.compute_atomic(&crate::blur::NEVER_CANCEL) {
            Ok(plan) => {
                let res = accept(&mut state.canvas.borrow_mut(), plan);
                match res {
                    Ok(true) => {
                        if let Err(error) = super::crop_window::sync_rotated(hwnd, state) {
                            *state.error.borrow_mut() = Some(error);
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                        super::tool_panel::refresh(hwnd);
                    }
                    Ok(false) => {}
                    Err(error) => report(hwnd, &format!("{error:?}")),
                }
            }
            Err(error) => report(hwnd, &format!("{error:?}")),
        }
        return;
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    if let Err(error) = submit_with(
        state,
        plan,
        || SetTimer(Some(hwnd), TIMER, 15, None) != 0,
        || {
            let _ = KillTimer(Some(hwnd), TIMER);
        },
    ) {
        report(hwnd, &error);
    }
}

fn submit_with(
    state: &State,
    plan: Rotate90Plan,
    reserve_timer: impl FnOnce() -> bool,
    cancel_timer: impl FnOnce(),
) -> Result<(), String> {
    if busy(state) {
        return Err("Busy".into());
    }
    if !reserve_timer() {
        return Err("Cannot schedule rotation result".into());
    }
    state.blur_job.borrow_mut().cancel();
    if let Err(error) = state.flip_job.borrow_mut().start_rotate(plan) {
        cancel_timer();
        return Err(format!("{error:?}"));
    }
    Ok(())
}

fn accept(canvas: &mut Canvas, plan: Rotate90Plan) -> std::result::Result<bool, EditError> {
    if canvas.selection_drag.is_some()
        || canvas.marquee.is_some()
        || canvas.path_drag.is_some()
        || canvas.erase_gesture.is_some()
    {
        return Ok(false);
    }
    if !canvas.editor.commit_rotate90(plan)? {
        return Ok(false);
    }
    canvas.selected = None;
    canvas.multi_selection = None;
    canvas.sync_raster_source();
    Ok(true)
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    let Some(ready) = state.flip_job.borrow_mut().poll_rotate() else {
        return;
    };
    let _ = KillTimer(Some(hwnd), TIMER);
    match ready {
        Ok(plan) => {
            let result = accept(&mut state.canvas.borrow_mut(), plan);
            match result {
                Ok(true) => {
                    if let Err(error) = super::crop_window::sync_rotated(hwnd, state) {
                        *state.error.borrow_mut() = Some(error);
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    super::tool_panel::refresh(hwnd);
                }
                Ok(false) => {}
                Err(error) => report(hwnd, &format!("{error:?}")),
            }
        }
        Err(Error::Cancelled) => {}
        Err(error) => report(hwnd, &format!("{error:?}")),
    }
}

unsafe fn report(hwnd: HWND, error: &str) {
    crate::desktop::modal_message::show(
        Some(hwnd),
        &HSTRING::from(crate::ui_text::format1(
            "action-rotate-failed",
            "error",
            error,
        )),
        w!("Otter"),
        MB_OK | MB_ICONERROR,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{desktop::image::Image, editor::Tool, viewport::Point};

    fn setup(turn: Turn90) -> (Canvas, Rotate90Plan) {
        let mut canvas = Canvas::new(Some(Image {
            width: 3,
            height: 2,
            pixels: (0..6u8)
                .flat_map(|i| [i * 10, 20, 30, 255])
                .collect::<Vec<_>>()
                .into(),
        }))
        .unwrap();
        canvas
            .editor
            .begin(Tool::Line, Point { x: 0.0, y: 0.0 })
            .unwrap();
        canvas.editor.extend(Point { x: 2.0, y: 1.0 }).unwrap();
        assert!(canvas.editor.commit());
        canvas.selected = Some((0, canvas.editor.revision()));
        let plan = canvas
            .editor
            .prepare_rotate90(turn, |_| unreachable!())
            .unwrap()
            .unwrap()
            .compute(|| false)
            .unwrap();
        (canvas, plan)
    }

    #[test]
    fn commit_swaps_canvas_dimensions_clears_selection_and_undoes_cleanly() {
        let (mut canvas, plan) = setup(Turn90::Clockwise);
        assert!(accept(&mut canvas, plan).unwrap());
        assert!(canvas.selected.is_none());
        let img = canvas.image.as_ref().unwrap();
        assert_eq!((img.width, img.height), (2, 3));
        assert!(canvas.editor.undo());
        canvas.sync_raster_source();
        let restored = canvas.image.as_ref().unwrap();
        assert_eq!((restored.width, restored.height), (3, 2));
    }

    #[test]
    fn active_drag_or_stale_revision_rejects_finished_rotation() {
        let (mut canvas, plan) = setup(Turn90::CounterClockwise);
        canvas.selection_drag = Some((Point::default(), Point { x: 1.0, y: 0.0 }));
        assert!(!accept(&mut canvas, plan).unwrap());
        assert_eq!(canvas.image.as_ref().unwrap().width, 3);

        let (mut canvas2, plan2) = setup(Turn90::Clockwise);
        assert!(canvas2.editor.undo());
        assert!(!accept(&mut canvas2, plan2).unwrap());
    }
}
