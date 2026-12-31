//! Excluded (`WDA_EXCLUDEFROMCAPTURE`) recording region frame overlay:
//! - Prepare: 4-edge pan and 8-handle resize. The HUD owns the preset picker.
//! - Countdown and active: click-through border with no resize handles.
#[path = "record_frame_overlay_proc.rs"]
mod frame_overlay_proc;
use frame_overlay_proc::frame_proc;

use crate::desktop::modal_shell;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_core::record_frame_presets::{self as presets, Bounds, FramePreset, HitZone};
use std::{cell::Cell, sync::OnceLock};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetStockObject, InvalidateRect, SetDCBrushColor, DC_BRUSH,
    HBRUSH, HDC, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub(super) const MSG_FRAME_RESIZED: u32 = WM_APP + 0x379;
const KEY_RGB: u32 = 0x00FF00FF;

pub(in crate::desktop::record_entry) struct FrameOverlay {
    hwnd: HWND,
    raw: *mut FrameState,
}

struct FrameState {
    hud_hwnd: HWND,
    rect: Cell<RECT>,
    monitor: RECT,
    allow_resize: bool,
    preset: Cell<FramePreset>,
    recording: Cell<bool>,
    paused: Cell<bool>,
    follow_guide: Cell<bool>,
    drag: Cell<Option<(HitZone, POINT, RECT)>>,
    countdown: Cell<bool>,
}

impl FrameState {
    fn editable(&self) -> bool {
        self.allow_resize && !self.recording.get() && !self.countdown.get()
    }

    unsafe fn end_drag(&self, hwnd: HWND) {
        if self.drag.take().is_some() && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
}

fn to_b(r: RECT) -> Bounds {
    Bounds {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}
fn from_b(b: Bounds) -> RECT {
    RECT {
        left: b.left,
        top: b.top,
        right: b.right,
        bottom: b.bottom,
    }
}
#[cfg(test)]
fn apply_resize(start: RECT, mon: RECT, idx: u8, dx: i32, dy: i32) -> RECT {
    apply_resize_preset(start, mon, idx, dx, dy, FramePreset::Free)
}
fn apply_resize_preset(
    start: RECT,
    mon: RECT,
    idx: u8,
    dx: i32,
    dy: i32,
    preset: FramePreset,
) -> RECT {
    from_b(presets::apply_resize_with_preset(
        to_b(start),
        to_b(mon),
        idx,
        dx,
        dy,
        preset,
    ))
}
unsafe fn metrics(h: HWND) -> (i32, i32, i32) {
    let hs = modal_shell::px(h, 10).max(8);
    (hs, hs, hs)
}
fn pt_from_lp(lp: LPARAM) -> (i32, i32) {
    (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32)
}

unsafe fn apply_new_rect(h: HWND, st: &FrameState, next: RECT, notify_hud: bool) {
    if st.rect.replace(next) == next {
        return;
    }
    let ob = presets::outer_bounds(to_b(next), metrics(h).0);
    let _ = SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        ob.left,
        ob.top,
        (ob.right - ob.left).max(1),
        (ob.bottom - ob.top).max(1),
        SWP_NOACTIVATE,
    );
    let _ = InvalidateRect(Some(h), None, false);
    if notify_hud {
        let _ = SendMessageW(st.hud_hwnd, MSG_FRAME_RESIZED, None, None);
    }
}

impl FrameOverlay {
    pub unsafe fn spawn(
        hud_hwnd: HWND,
        rect: RECT,
        monitor: RECT,
        allow_resize: bool,
    ) -> Result<Self> {
        static REG: OnceLock<bool> = OnceLock::new();
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        if REG.get().is_none() {
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(frame_proc),
                hInstance: instance,
                lpszClassName: w!("Otter.Record.FrameOverlay"),
                ..Default::default()
            });
            let _ = REG.set(true);
        }
        let ob = presets::outer_bounds(to_b(rect), metrics(hud_hwnd).0);
        let raw = Box::into_raw(Box::new(FrameState {
            hud_hwnd,
            rect: Cell::new(rect),
            monitor,
            allow_resize,
            preset: Cell::new(FramePreset::Free),
            recording: Cell::new(false),
            paused: Cell::new(false),
            follow_guide: Cell::new(false),
            drag: Cell::new(None),
            countdown: Cell::new(false),
        }));
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Otter.Record.FrameOverlay"),
            w!("Otter Record Frame"),
            WS_POPUP,
            ob.left,
            ob.top,
            (ob.right - ob.left).max(1),
            (ob.bottom - ob.top).max(1),
            Some(hud_hwnd),
            None,
            Some(instance),
            Some(raw.cast()),
        )
        .inspect_err(|_| drop(Box::from_raw(raw)))?;
        let overlay = Self { hwnd, raw };
        let _ = SetPropW(hwnd, w!("NonRudeHWND"), Some(HANDLE(1usize as _)));
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        if GetWindowDisplayAffinity(hwnd, &mut affinity).is_err()
            || affinity != WDA_EXCLUDEFROMCAPTURE.0
        {
            return Err(Error::from(E_ACCESSDENIED));
        }
        SetLayeredWindowAttributes(hwnd, modal_shell::bgr(KEY_RGB), 0, LWA_COLORKEY)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(overlay)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub fn preset(&self) -> FramePreset {
        unsafe { (*self.raw).preset.get() }
    }
    pub fn current_rect(&self) -> RECT {
        unsafe { (*self.raw).rect.get() }
    }
    pub unsafe fn set_rect(&self, next: RECT) {
        apply_new_rect(self.hwnd, &*self.raw, next, false);
    }
    pub unsafe fn apply_preset(&self, preset: FramePreset) {
        let st = &*self.raw;
        if !st.editable() {
            return;
        }
        st.preset.set(preset);
        let next = from_b(presets::apply_preset(
            to_b(st.rect.get()),
            to_b(st.monitor),
            preset,
        ));
        apply_new_rect(self.hwnd, st, next, true);
    }
    pub unsafe fn set_countdown(&self, countdown: bool) {
        if (*self.raw).countdown.replace(countdown) != countdown {
            self.sync_editable();
        }
    }
    pub unsafe fn set_recording_state(&self, recording: bool, paused: bool) {
        (*self.raw).countdown.set(false);
        (*self.raw).recording.set(recording);
        (*self.raw).paused.set(paused);
        self.sync_editable();
    }
    unsafe fn sync_editable(&self) {
        let st = &*self.raw;
        let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
        let pass = WS_EX_TRANSPARENT.0 as isize;
        let next = if st.editable() {
            ex & !pass
        } else {
            st.end_drag(self.hwnd);
            ex | pass
        };
        SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
    pub unsafe fn set_follow_guide(&self, show: bool) {
        if (*self.raw).follow_guide.replace(show) != show {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
    #[cfg(test)]
    pub fn has_follow_guide(&self) -> bool {
        unsafe { (*self.raw).follow_guide.get() }
    }
}

impl Drop for FrameOverlay {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "record_frame_overlay_tests.rs"]
mod tests;
