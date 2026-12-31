//! Placement, Live-Pin follow (`anchored_stack`), and `420ms` 4-edge auto-collapse for `OverlayStrip`.
use super::{OverlayStrip, StripPlacement};
use crate::desktop::tool_panel::strip::position::{anchored_stack, toolbar_bounds};
use otter_interaction::toolbar_placement::{snap_distance, DockEdge};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromRect, PtInRect, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, GWLP_USERDATA, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, WS_EX_TOPMOST,
};

pub(super) fn monitor_work_and_full(anchor: &RECT) -> (RECT, RECT) {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromRect(anchor, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            (mi.rcWork, mi.rcMonitor)
        } else {
            (*anchor, *anchor)
        }
    }
}

impl OverlayStrip {
    pub unsafe fn place_initial(&self) -> Result<()> {
        if (*self.drag_raw).moved.get() || (*self.drag_raw).snap.get().collapsed {
            return Ok(());
        }
        let dpi = GetDpiForWindow(self.owner).max(96);
        match self.placement.get() {
            StripPlacement::ScreenDock(bounds, _) => {
                let (work, mon) = monitor_work_and_full(&bounds);
                (*self.drag_raw).monitor.set(mon);
                neuro_mini_ui::resize(self.panel, (bounds.right - bounds.left).max(320), dpi)?;
                let mut pr = RECT::default();
                GetWindowRect(self.panel, &mut pr)?;
                let (w, h) = (pr.right - pr.left, pr.bottom - pr.top);
                let mut sn = (*self.drag_raw).snap.get();
                let pt = sn.place_screen(
                    toolbar_bounds(bounds),
                    toolbar_bounds(work),
                    toolbar_bounds(mon),
                    [w, h],
                    dpi,
                    self.show_save_pin,
                );
                SetWindowPos(
                    self.panel,
                    Some(HWND_TOPMOST),
                    pt.x,
                    pt.y,
                    w,
                    h,
                    SWP_NOACTIVATE,
                )?;
                (*self.drag_raw).snap.set(sn);
                neuro_mini_ui::sync_attached(self.panel)
            }
            StripPlacement::AttachedPin => self.follow_owner(),
        }
    }

    pub(super) unsafe fn band(&self) -> HWND {
        if matches!(self.placement.get(), StripPlacement::ScreenDock(..))
            || GetWindowLongPtrW(self.owner, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
        {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        }
    }

    pub unsafe fn follow_owner(&self) -> Result<()> {
        // Detaching or collapsing stops geometry tracking, not band tracking.
        let band = self.band();
        for hwnd in [
            Some(self.panel),
            Some(self.tab_hwnd),
            neuro_mini_ui::property_window(self.panel),
        ]
        .into_iter()
        .flatten()
        {
            let topmost = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
            if topmost != (band == HWND_TOPMOST) {
                SetWindowPos(
                    hwnd,
                    Some(band),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
            }
        }
        if (*self.drag_raw).moved.get() || (*self.drag_raw).snap.get().collapsed {
            return Ok(());
        }
        let mut anchor = RECT::default();
        GetWindowRect(self.owner, &mut anchor)?;
        let (work, mon) = monitor_work_and_full(&anchor);
        (*self.drag_raw).monitor.set(mon);
        let dpi = GetDpiForWindow(self.owner).max(96);
        neuro_mini_ui::resize(self.panel, (work.right - work.left).max(320), dpi)?;
        let mut old = RECT::default();
        GetWindowRect(self.panel, &mut old)?;
        let sec = neuro_mini_ui::attached_position(self.panel, work)?
            .map_or(0, |(_, r)| (r.bottom - r.top).max(0));
        let target = anchored_stack(
            anchor,
            work,
            old.right - old.left,
            old.bottom - old.top,
            sec,
            ((4 * dpi as i32) + 48) / 96,
            (12 * dpi as i32) / 96,
        );
        let mut sn = (*self.drag_raw).snap.get();
        sn.track_anchored(
            toolbar_bounds(mon),
            toolbar_bounds(target),
            snap_distance(dpi),
        );
        SetWindowPos(
            self.panel,
            Some(band),
            target.left,
            target.top,
            target.right - target.left,
            target.bottom - target.top,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )?;
        (*self.drag_raw).snap.set(sn);
        neuro_mini_ui::sync_attached(self.panel)
    }

    pub unsafe fn set_screen_bounds(&self, next: RECT) {
        if let StripPlacement::ScreenDock(_, exit) = self.placement.get() {
            self.placement.set(StripPlacement::ScreenDock(next, exit));
            let _ = self.place_initial();
        }
    }

    pub fn contains_screen_point(&self, pt: POINT) -> bool {
        unsafe {
            for h in [
                Some(self.panel),
                neuro_mini_ui::property_window(self.panel),
                Some(self.tab_hwnd),
            ]
            .into_iter()
            .flatten()
            {
                if IsWindowVisible(h).as_bool() {
                    let mut rc = RECT::default();
                    if GetWindowRect(h, &mut rc).is_ok() && PtInRect(&rc, pt).as_bool() {
                        return true;
                    }
                }
            }
            false
        }
    }

    pub(in crate::desktop) unsafe fn set_toolbar_visible(&self, visible: bool) {
        let mut sn = (*self.drag_raw).snap.get();
        sn.collapsed = false;
        sn.clear_leave();
        (*self.drag_raw).snap.set(sn);
        let _ = ShowWindow(self.tab_hwnd, SW_HIDE);
        if visible {
            let _ = ShowWindow(self.panel, SW_SHOWNOACTIVATE);
            let _ = neuro_mini_ui::sync_attached(self.panel);
        } else {
            if let Some(prop) = neuro_mini_ui::property_window(self.panel) {
                let _ = ShowWindow(prop, SW_HIDE);
            }
            let _ = ShowWindow(self.panel, SW_HIDE);
        }
    }

    pub unsafe fn tick_auto_collapse(&self, now_ms: u64) {
        if self.popup_open.get() || (*self.drag_raw).dragging.get().is_some() {
            return;
        }
        let mut sn = (*self.drag_raw).snap.get();
        if !sn.collapsed && (sn.edge.is_none() || !IsWindowVisible(self.panel).as_bool()) {
            return;
        }
        let mut cur = POINT::default();
        if GetCursorPos(&mut cur).is_err() {
            return;
        }
        if sn.collapsed {
            let mut trc = RECT::default();
            if GetWindowRect(self.tab_hwnd, &mut trc).is_ok() && PtInRect(&trc, cur).as_bool() {
                sn.collapsed = false;
                sn.clear_leave();
                (*self.drag_raw).snap.set(sn);
                let _ = ShowWindow(self.tab_hwnd, SW_HIDE);
                // A collapsed bar may have missed owner moves. Re-anchor
                // before making it visible, unless the user docked it.
                if (*self.drag_raw).moved.get() || self.place_initial().is_err() {
                    let _ = SetWindowPos(
                        self.panel,
                        Some(self.band()),
                        sn.origin.x,
                        sn.origin.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                let _ = ShowWindow(self.panel, SW_SHOWNOACTIVATE);
                let _ = neuro_mini_ui::sync_attached(self.panel);
            }
            return;
        }
        if self.contains_screen_point(cur) {
            sn.clear_leave();
            (*self.drag_raw).snap.set(sn);
            return;
        }
        sn.mark_leave(now_ms);
        if sn.tick_collapse(now_ms) {
            let mut pr = RECT::default();
            let _ = GetWindowRect(self.panel, &mut pr);
            let scale = (GetDpiForWindow(self.panel).max(96) as f32 / 96.0).clamp(1.0, 3.0);
            let trc = sn.collapsed_rect(
                toolbar_bounds((*self.drag_raw).monitor.get()),
                pr.right - pr.left,
                pr.bottom - pr.top,
                scale,
            );
            if let Some(prop) = neuro_mini_ui::property_window(self.panel) {
                let _ = ShowWindow(prop, SW_HIDE);
            }
            let _ = ShowWindow(self.panel, SW_HIDE);
            let reverse = matches!(sn.edge, Some(DockEdge::Bottom | DockEdge::Right));
            SetWindowLongPtrW(self.tab_hwnd, GWLP_USERDATA, reverse as isize);
            let _ = SetWindowPos(
                self.tab_hwnd,
                Some(self.band()),
                trc.left,
                trc.top,
                (trc.right - trc.left).max(1),
                (trc.bottom - trc.top).max(1),
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(self.tab_hwnd), None, false);
        }
        (*self.drag_raw).snap.set(sn);
    }
}
