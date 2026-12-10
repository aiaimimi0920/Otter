//! Excluded (`WDA_EXCLUDEFROMCAPTURE`) recording region frame overlay:
//! - Prepare: DPI-adaptive `3 DIP` `#38BDF8` corner brackets, 4-edge pan (`IDC_SIZEALL`), 8-handle resize, and header pill.
//! - Active: click-through (`WS_EX_TRANSPARENT`) `#E11D48` (rec) / `#F59E0B` (paused) border.
#[path = "record_frame_overlay_proc.rs"]
mod frame_overlay_proc;
use frame_overlay_proc::frame_proc;

use crate::desktop::modal_shell;
use otter_core::record_frame_presets::{self as presets, Bounds, FramePreset, HitZone};
use std::{
    cell::{Cell, RefCell},
    sync::OnceLock,
};
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[path = "record_frame_header.rs"]
mod header;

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
    header: RefCell<Option<header::FrameHeader>>,
}

impl FrameState {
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
    if let Some(hdr) = st.header.borrow().as_ref() {
        hdr.sync_rect(next);
    }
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
            header: RefCell::new(None),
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
        if allow_resize {
            (*raw).header.replace(Some(header::FrameHeader::spawn(
                hwnd, hud_hwnd, rect, monitor,
            )?));
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(overlay)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub fn header_hwnd(&self) -> Option<HWND> {
        unsafe {
            (*self.raw)
                .header
                .borrow()
                .as_ref()
                .map(header::FrameHeader::hwnd)
        }
    }
    pub fn current_rect(&self) -> RECT {
        unsafe { (*self.raw).rect.get() }
    }
    pub unsafe fn set_rect(&self, next: RECT) {
        apply_new_rect(self.hwnd, &*self.raw, next, false);
    }
    pub unsafe fn sync_header(&self) {
        let st = &*self.raw;
        if let Some(hdr) = st.header.borrow().as_ref() {
            hdr.sync_rect(st.rect.get());
        }
    }
    #[cfg(test)]
    pub unsafe fn apply_preset(&self, preset: FramePreset) {
        let st = &*self.raw;
        st.preset.set(preset);
        let next = from_b(presets::apply_preset(
            to_b(st.rect.get()),
            to_b(st.monitor),
            preset,
        ));
        apply_new_rect(self.hwnd, st, next, true);
    }
    pub unsafe fn set_recording_state(&self, recording: bool, paused: bool) {
        let changed_rec = (*self.raw).recording.replace(recording) != recording;
        let changed_pause = (*self.raw).paused.replace(paused) != paused;
        if changed_rec && recording {
            (*self.raw).end_drag(self.hwnd);
            (*self.raw).header.borrow_mut().take();
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | (WS_EX_TRANSPARENT.0 as isize));
        }
        if changed_rec || changed_pause {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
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
            (*self.raw).header.borrow_mut().take();
            if IsWindow(Some(self.hwnd)).as_bool() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}

#[cfg(test)]
#[path = "record_frame_overlay_tests.rs"]
mod tests;
