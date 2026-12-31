//! Shell file drops create new pins; copy bounded paths and release HDROP before starting background decoding.
use super::pin_layer_tree_actions::{enqueue, DeferredLayerCommand as Cmd};
use super::State;
use crate::win_prelude::foundation::*;
use crate::workspace_id::UnitId;
use std::{cell::RefCell, time::Instant};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Foundation::{E_POINTER, POINTL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[cfg(test)]
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::Shell::{
    DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint,
    RemoveWindowSubclass, SetWindowSubclass, HDROP,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, GetWindowLongPtrW, IsWindow, KillTimer, RemovePropW, SetPropW, SetTimer,
    GWLP_USERDATA, MB_ICONWARNING, MB_OK, WM_DROPFILES, WM_NCDESTROY,
};

#[path = "file_drop_target.rs"]
pub(in crate::desktop) mod target;
struct DropFiles(HDROP);

struct Ticket {
    unit: UnitId,
    path: PathBuf,
    issued: Instant,
    payload: Option<std::rc::Rc<crate::editor::scene_tree::LayerClipboardPayload>>,
}
thread_local! {
    static ACTIVE_PIN_OLE_SOURCE: RefCell<Option<Ticket>> = const { RefCell::new(None) };
    static POSTED_DROP: RefCell<Option<Ticket>> = const { RefCell::new(None) };
}
pub(super) struct OleSource;
impl OleSource {
    pub(super) fn begin(unit: UnitId, path: PathBuf) -> Self {
        ACTIVE_PIN_OLE_SOURCE.replace(Some(Ticket {
            unit,
            path,
            issued: Instant::now(),
            payload: None,
        }));
        Self
    }
    pub(super) fn capture(&self, state: &State) {
        use crate::editor::scene_tree::SceneNodeId;
        if let Ok(p) = state
            .canvas
            .try_borrow_mut()
            .map_err(|_| ())
            .and_then(|mut c| {
                if super::translation_layer::visible(&c, None).is_some() {
                    return Err(());
                }
                c.editor
                    .capture_scene_payload(
                        &[SceneNodeId::Root],
                        crate::ui_text::text("pin-layer-base"),
                    )
                    .map_err(|_| ())
            })
        {
            ACTIVE_PIN_OLE_SOURCE.with_borrow_mut(|s| {
                if let Some(t) = s {
                    t.payload = Some(std::rc::Rc::new(p));
                }
            });
        }
    }
    pub(super) fn delivered(&self) {
        // Shell may post WM_DROPFILES after DoDragDrop returns. Only the exact
        // unique staged file can consume this one-shot receipt.
        if let Some(mut t) = ACTIVE_PIN_OLE_SOURCE.take() {
            t.payload = None;
            t.issued = Instant::now();
            POSTED_DROP.replace(Some(t));
        }
    }
}
impl Drop for OleSource {
    fn drop(&mut self) {
        ACTIVE_PIN_OLE_SOURCE.take();
    }
}
fn internal_source(files: &[PathBuf]) -> Option<UnitId> {
    let [path] = files else {
        return None;
    };
    let active = ACTIVE_PIN_OLE_SOURCE.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|t| t.path == *path) {
            slot.take()
        } else {
            None
        }
    });
    active
        .or_else(|| {
            POSTED_DROP
                .take()
                .filter(|t| t.path == *path && t.issued.elapsed().as_secs() < 3)
        })
        .map(|t| t.unit)
}

pub(super) unsafe fn attach_panel(panel: HWND, owner: HWND) -> Result<()> {
    SetWindowSubclass(panel, Some(panel_drop), 0x4C445250, owner.0 as usize).ok()?;
    target::attach(panel, owner);
    Ok(())
}
unsafe extern "system" fn panel_drop(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        target::revoke(h);
        let _ = RemoveWindowSubclass(h, Some(panel_drop), id);
    }
    if msg != WM_DROPFILES {
        return DefSubclassProc(h, msg, wp, lp);
    }
    let owner = HWND(data as _);
    if super::host_lifetime::owns(owner) {
        let s = &*(GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State);
        let current = s
            .pin_settings
            .try_borrow()
            .is_ok_and(|session| session.contains_panel(h));
        if current {
            receive_into_layers(owner, s, wp, None);
            return LRESULT(0);
        }
    }
    drop(DropFiles(HDROP(wp.0 as _)));
    LRESULT(0)
}
impl Drop for DropFiles {
    fn drop(&mut self) {
        unsafe {
            DragFinish(self.0);
        }
    }
}

pub(super) unsafe fn take_paths(wp: WPARAM) -> Result<Vec<PathBuf>> {
    paths(DropFiles(HDROP(wp.0 as _)))
}
unsafe fn paths(drop: DropFiles) -> Result<Vec<PathBuf>> {
    read_paths(drop.0)
}
unsafe fn read_paths(drop: HDROP) -> Result<Vec<PathBuf>> {
    let count = DragQueryFileW(drop, u32::MAX, None);
    if count == 0 || count as usize > super::open_job::MAX_BATCH {
        return Err(Error::new(
            E_INVALIDARG,
            crate::ui_text::text("action-drop-count"),
        ));
    }
    let mut paths = Vec::new();
    for index in 0..count {
        let length = DragQueryFileW(drop, index, None) as usize;
        if length == 0 || length > 32767 {
            return Err(Error::new(
                E_INVALIDARG,
                crate::ui_text::text("action-drop-path"),
            ));
        }
        let mut name = vec![0u16; length + 1];
        if DragQueryFileW(drop, index, Some(&mut name)) as usize != length
            || name[length] != 0
            || name[..length].contains(&0)
        {
            return Err(Error::new(
                E_INVALIDARG,
                crate::ui_text::text("action-drop-incomplete"),
            ));
        }
        paths.push(PathBuf::from(OsString::from_wide(&name[..length])));
    }
    Ok(paths)
}

pub(super) unsafe fn receive(hwnd: HWND, state: &State, parameter: WPARAM) {
    let mut pt = POINT::default();
    let point = (DragQueryPoint(HDROP(parameter.0 as _), &mut pt).as_bool()
        && windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt).as_bool())
    .then_some(pt);
    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0 || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
    receive_at(hwnd, state, parameter, point, shift, false);
}

pub(in crate::desktop) unsafe fn receive_into_layers(
    owner_hwnd: HWND,
    state: &State,
    parameter: WPARAM,
    screen_pt: Option<POINT>,
) {
    receive_at(owner_hwnd, state, parameter, screen_pt, true, true);
}

unsafe fn receive_at(
    hwnd: HWND,
    state: &State,
    parameter: WPARAM,
    point: Option<POINT>,
    layers: bool,
    panel: bool,
) {
    // Take and release Shell packets even when the entry point is busy; never leak reentrantly delivered HDROP.
    let dropped = DropFiles(HDROP(parameter.0 as *mut _));
    let eligible = super::pin_egress_shortcuts::eligible(state);
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    let result = paths(dropped).and_then(|paths| {
        if let Some(source) = internal_source(&paths) {
            if eligible && source != state.unit_id {
                enqueue(hwnd, state, Cmd::DropPin(source, point));
            }
        } else if layers && eligible {
            enqueue(hwnd, state, Cmd::Import(paths, point));
        } else if !panel {
            return open(hwnd, state, paths);
        }
        Ok(())
    });
    if let Err(error) = result {
        if IsWindow(Some(hwnd)).as_bool() {
            crate::desktop::modal_message::show(
                Some(hwnd),
                &HSTRING::from(crate::ui_text::format1(
                    "action-import-failed",
                    "error",
                    error.to_string(),
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}

unsafe fn open(hwnd: HWND, state: &State, paths: Vec<PathBuf>) -> Result<()> {
    if state.open_job.borrow().is_some() {
        return Err(Error::new(
            E_FAIL,
            crate::ui_text::text("action-image-loading"),
        ));
    }
    if !IsWindow(Some(hwnd)).as_bool() {
        return Ok(());
    }
    state.canvas.borrow_mut().cancel_gesture();
    if GetCapture() == hwnd {
        ReleaseCapture()?;
    }
    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
    // Do not probe/decode files on UI threads; WIC failures preserve original documents.
    super::open_job::start_destination(hwnd, state, super::open_job::Input::Files(paths), true)
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-canvas",
        feature = "test-capture"
    )
))]
#[path = "file_drop_tests.rs"]
pub(super) mod tests;
