//! Win32 monitor snapshots for static and Live pin gestures.
use otter_core::{
    pin_edge_hide::{DragTracker, MonitorWork},
    pin_geometry::PinRect,
};
use std::time::Instant;
use windows::Win32::{Foundation::*, Graphics::Gdi::*};

const MAX_MONITORS: usize = 64;

// Never enumerate displays per mouse move. Recheck actual monitor geometry on release.
pub(in crate::desktop) unsafe fn begin_drag(
    rect: Option<PinRect>,
    cursor: Option<(i32, i32)>,
) -> DragTracker {
    let now = Instant::now();
    let mut tracker = DragTracker::new(rect, outer_monitors());
    if let Some(pt) = cursor {
        tracker.push(pt, now);
    }
    tracker
}

pub(in crate::desktop) unsafe fn outer_monitors() -> Vec<MonitorWork> {
    let mut out: Vec<MonitorWork> = Vec::with_capacity(4);
    unsafe extern "system" fn visit(
        hmon: HMONITOR,
        _: HDC,
        _: *mut RECT,
        lp: LPARAM,
    ) -> windows::core::BOOL {
        let out = &mut *(lp.0 as *mut Vec<MonitorWork>);
        if out.len() >= MAX_MONITORS {
            return false.into();
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let to_pin = |r: RECT| PinRect {
                x: r.left,
                y: r.top,
                width: (r.right - r.left).max(0) as u32,
                height: (r.bottom - r.top).max(0) as u32,
            };
            out.push(MonitorWork {
                monitor: to_pin(info.rcMonitor),
                work: to_pin(info.rcWork),
            });
        }
        true.into()
    }
    let _ = EnumDisplayMonitors(
        None,
        None,
        Some(visit),
        LPARAM(&mut out as *mut Vec<MonitorWork> as isize),
    );
    out
}
