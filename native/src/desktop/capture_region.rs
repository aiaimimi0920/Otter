//! Frozen-frame selection window; blocking message loop and event-driven drawing, with frame/state released only after window destruction.
use super::{capture_crop, capture_selection, image::Image, Window};
use std::cell::Cell;
#[path = "capture_region_paint.rs"]
mod drawing;
#[path = "capture_region_release.rs"]
pub(super) mod release;
pub(super) use release::delayed as select_delayed;
pub(super) use release::record as select_record_target;
pub(super) use release::tutorial as select_tutorial_target;
pub(super) fn select_with_intent(
    regions: crate::capture_last_region::RecentRegions,
    prefill: Option<crate::capture_last_region::Last>,
    preset_intent: Option<otter_core::capture_commit_intent::Intent>,
) -> Result<Option<super::capture_boolean_mask_delivery::SelectedCapture>> {
    let targets = super::capture_windows::candidates()?;
    release::select(
        targets.iter().map(|t| t.0).collect(),
        targets,
        regions,
        prefill,
        preset_intent,
    )
}
use crate::desktop::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use capture_selection::focus_selector;

use otter_media::capture_frozen::{Controller, Mode};
struct Selection<'a> {
    hud: super::capture_loupe_window::Selector,
    origin: POINT,
    image: &'a Image,
    input: Controller,
    paint_failed: Cell<bool>,
}
struct Class(HINSTANCE);
impl Drop for Class {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterClassW(w!("Otter.Native.CaptureRegion"), Some(self.0));
        }
    }
}

pub(super) fn select(image: Image, origin: POINT, windows: Vec<RECT>) -> Result<Option<Image>> {
    let windows =
        super::capture_windows::local_rectangles(windows, origin, image.width, image.height);
    select_with(image, origin, windows, true, |_| {})
}
pub(super) fn select_positioned(
    image: Image,
    origin: POINT,
    windows: Vec<RECT>,
) -> Result<Option<(Image, POINT)>> {
    let windows =
        super::capture_windows::local_rectangles(windows, origin, image.width, image.height);
    select_positioned_with(image, origin, windows, true, |_| {})
}
fn select_with(
    image: Image,
    origin: POINT,
    windows: Vec<RECT>,
    visible: bool,
    ready: impl FnOnce(HWND),
) -> Result<Option<Image>> {
    select_positioned_with(image, origin, windows, visible, ready)
        .map(|result| result.map(|(image, _)| image))
}
/// Recording's frozen image is for selection only, not video; release frozen pixels before resampling the real target.
pub(super) fn select_recording(
    image: Image,
    origin: POINT,
    windows: Vec<RECT>,
) -> Result<Option<RECT>> {
    let windows =
        super::capture_windows::local_rectangles(windows, origin, image.width, image.height);
    select_bounds_with(&image, origin, windows, true, Mode::Quick, |_| {})?
        .map(|(rect, _)| capture_crop::screen_rectangle(origin, rect))
        .transpose()
}
fn select_positioned_with(
    image: Image,
    origin: POINT,
    windows: Vec<RECT>,
    visible: bool,
    ready: impl FnOnce(HWND),
) -> Result<Option<(Image, POINT)>> {
    select_bounds_with(&image, origin, windows, visible, Mode::Quick, ready)?
        .map(|(rect, _)| capture_crop::positioned(&image, origin, rect))
        .transpose()
}
/// Scrolling capture retains selection confirmation; ordinary capture's release-to-submit must not change this specialized flow.
pub(super) fn select_adjustable(
    image: Image,
    origin: POINT,
    windows: Vec<RECT>,
) -> Result<Option<(Image, POINT)>> {
    let windows =
        super::capture_windows::local_rectangles(windows, origin, image.width, image.height);
    select_bounds_with(&image, origin, windows, true, Mode::Adjust, |_| {})?
        .map(|(rect, _)| capture_crop::positioned(&image, origin, rect))
        .transpose()
}
/// Live does not copy cropped frozen pixels; return selection intent, with window identity owned by the caller's pre-freeze snapshot.
pub(super) fn select_live(
    image: Image,
    origin: POINT,
    windows: Vec<RECT>,
) -> Result<Option<(RECT, bool)>> {
    let windows =
        super::capture_windows::local_rectangles(windows, origin, image.width, image.height);
    select_bounds_with(&image, origin, windows, true, Mode::Live, |_| {})?
        .map(|(rect, whole)| Ok((capture_crop::screen_rectangle(origin, rect)?, whole)))
        .transpose()
}
fn select_bounds_with(
    image: &Image,
    origin: POINT,
    windows: Vec<RECT>,
    visible: bool,
    mode: Mode,
    ready: impl FnOnce(HWND),
) -> Result<Option<(RECT, bool)>> {
    let _paint_session = super::buffered_paint::Session::new()?;
    let state = Selection {
        hud: Default::default(),
        origin,
        image,
        input: Controller::new(image.width, image.height, windows, mode),
        paint_failed: Cell::new(false),
    };
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            style: if mode == Mode::Live {
                CS_DBLCLKS
            } else {
                WNDCLASS_STYLES::default()
            },
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: w!("Otter.Native.CaptureRegion"),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_win32());
        }
        let _class = Class(instance);
        let window = Window(CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            &HSTRING::from(crate::ui_text::text(match mode {
                Mode::Quick => "capture-region-quick-title",
                Mode::Adjust => "capture-region-adjust-title",
                Mode::Live => "capture-region-live-title",
            })),
            WS_POPUP,
            origin.x,
            origin.y,
            image.width as i32,
            image.height as i32,
            None,
            None,
            Some(instance),
            Some((&state as *const Selection).cast()),
        )?);
        let _ = windows::Win32::UI::Input::Ime::ImmAssociateContext(
            window.0,
            windows::Win32::UI::Input::Ime::HIMC::default(),
        );
        if visible {
            state.hud.install(window.0)?;
            let _ = ShowWindow(window.0, SW_SHOW);
            focus_selector(window.0);
            state
                .input
                .prime(|pointer| state.hud.prime(window.0, pointer, origin));
        }
        ready(window.0);
        let mut message = MSG::default();
        while !state.input.done() {
            let result = GetMessageW(&mut message, None, 0, 0).0;
            if result == -1 {
                return Err(Error::from_win32());
            }
            if result == 0 {
                PostQuitMessage(message.wParam.0 as i32);
                break;
            }
            if !(message.hwnd == window.0 && (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message))
            {
                let _ = TranslateMessage(&message);
            }
            DispatchMessageW(&message);
        }
        if GetCapture() == window.0 {
            let _ = ReleaseCapture();
        }
        if let Some(h) = state.hud.get() {
            h.hide();
        }
        drop(window);
        drawing::clear_cached_resources();
    }
    if state.paint_failed.get() {
        return Err(Error::new(E_FAIL, "Cannot paint frozen capture"));
    }
    Ok(state.input.result())
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let state = &*pointer;
    let input = &state.input;
    if !input.done()
        && state.hud.dispatch(
            hwnd,
            message,
            wparam,
            lparam,
            input.pointer(),
            input.model().rect,
            state.origin,
            Some(state.image),
        )
    {
        return LRESULT(0);
    }
    if input.dispatch(hwnd, message, wparam, lparam, &|| state.hud.schedule(hwnd)) {
        return LRESULT(0);
    }
    match message {
        WM_KEYDOWN if wparam.0 == 0x43 => {
            let result =
                if GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0 {
                    input.preview_rect().map(|rect| {
                        super::clipboard::copy_region(hwnd, state.image, rect, state.origin, None)
                    })
                } else if !input.model().is_dragging() {
                    state
                        .hud
                        .get()
                        .and_then(|hud| hud.copy_frozen(hwnd, state.image, state.origin, lparam))
                } else {
                    None
                };
            match result {
                Some(Ok(())) => input.copied(hwnd),
                Some(Err(error)) => {
                    let text = HSTRING::from(crate::ui_text::format1(
                        "capture-copy-failed",
                        "error",
                        error.to_string(),
                    ));
                    crate::desktop::modal_message::show(
                        Some(hwnd),
                        &text,
                        w!("Otter"),
                        MB_OK | MB_ICONERROR,
                    );
                }
                None => {}
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            if let Err(error) = drawing::paint(hwnd, state, dc, &paint.rcPaint) {
                eprintln!("native-capture-paint: {error}");
                state.paint_failed.set(true);
                input.stop();
            }
            let _ = EndPaint(hwnd, &paint);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_region_tests.rs"]
mod tests;
