//! Route timer messages for host background tasks and short settings feedback; each responsible module still owns its timer lifecycle.
use crate::desktop::{self, State};
use windows::Win32::Foundation::HWND;

pub(super) unsafe fn complete(hwnd: HWND, state: &State, id: usize) -> bool {
    match id {
        desktop::pin_settings::TEXT_TIMER => desktop::pin_settings::text_timer(hwnd, state),
        super::render_recovery::TIMER => super::render_recovery::poll(hwnd, state),
        desktop::export_job::EXPORT_TIMER => desktop::export_job::finish(hwnd, state),
        desktop::open_job::OPEN_TIMER => desktop::open_job::finish(hwnd, state, false),
        desktop::blur_input::TIMER => desktop::blur_input::poll(hwnd, state),
        desktop::spotlight_blur_input::TIMER => desktop::spotlight_blur_input::poll(hwnd, state),
        desktop::translation_bake_job::TIMER => desktop::translation_bake_job::poll(hwnd, state),
        desktop::erase_input::TIMER => desktop::erase_input::poll(hwnd, state),
        desktop::resize_input::TIMER => desktop::resize_input::poll(hwnd, state),
        desktop::flip_input::TIMER => desktop::flip_input::poll(hwnd, state),
        desktop::rotate_input::TIMER => desktop::rotate_input::poll(hwnd, state),
        desktop::crop_apply::TIMER => desktop::crop_apply::poll(hwnd, state),
        desktop::rasterize_input::TIMER => desktop::rasterize_input::poll(hwnd, state),
        desktop::silent_ocr_job::TIMER => desktop::silent_ocr_job::poll(hwnd, state),
        desktop::local_ocr_job::TIMER => desktop::local_ocr_job::poll(hwnd, state),
        desktop::inpaint_job::TIMER => desktop::inpaint_job::poll(hwnd, state),
        desktop::silent_quick_save::TIMER => desktop::silent_quick_save::poll(hwnd, state),
        desktop::vault_export::TIMER => desktop::vault_export::poll(hwnd, state),
        _ => return false,
    }
    true
}

pub(super) unsafe fn cancel_all(hwnd: HWND, state: &State) {
    desktop::copy_job::cancel(state);
    state.blur_job.borrow_mut().cancel();
    desktop::spotlight_blur_input::cancel(hwnd, state);
    // Escape cancels a draft mode change, not an initial bake of a committed
    // attachment. The caller already holds the canvas borrow.
    state
        .extension_overlay
        .borrow_mut()
        .bake
        .cancel_mode_change();
    state.erase_job.borrow_mut().cancel();
    desktop::rasterize_input::cancel(state);
    state.resize_job.borrow().cancel();
    state.flip_job.borrow().cancel();
    desktop::crop_apply::cancel(state);
    desktop::open_job::cancel(state);
    desktop::local_ocr_job::retire(Some(hwnd));
    desktop::inpaint_job::retire(Some(hwnd));
    desktop::vault_export::retire(Some(hwnd));
}
