//! Physical rectangles only, including anonymous monitors; never enumerate window titles or devices.
use crate::capture_loupe_layout::Bounds;
use windows::core::{Error, Result, BOOL};
use windows::Win32::Foundation::{E_FAIL, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONULL,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
pub(super) unsafe fn remember(
    origin: POINT,
    width: u32,
    height: u32,
) -> Option<crate::capture_last_region::Last> {
    let rect = [
        origin.x,
        origin.y,
        origin.x.checked_add(width.try_into().ok()?)?,
        origin.y.checked_add(height.try_into().ok()?)?,
    ];
    match snapshot() {
        Ok(displays) => crate::capture_last_region::Last::new(rect, displays),
        Err(e) => {
            eprintln!("native-capture-region-history: {e}");
            None
        }
    }
}
pub(super) unsafe fn snapshot() -> Result<Vec<Bounds>> {
    unsafe extern "system" fn visit(_: HMONITOR, _: HDC, r: *mut RECT, p: LPARAM) -> BOOL {
        let out = &mut *(p.0 as *mut Vec<Bounds>);
        if r.is_null() || out.len() >= 64 {
            return BOOL(0);
        }
        let r = *r;
        out.push([r.left, r.top, r.right, r.bottom]);
        BOOL(1)
    }
    let mut displays: Vec<Bounds> = Vec::new();
    if !EnumDisplayMonitors(
        None,
        None,
        Some(visit),
        LPARAM(&mut displays as *mut _ as isize),
    )
    .as_bool()
        || displays.is_empty()
    {
        return Err(Error::new(E_FAIL, "Cannot determine capture monitors"));
    }
    let mut keys: Vec<u128> = displays
        .iter()
        .map(|&r| otter_core::sort::pack_bounds(r))
        .collect();
    otter_core::sort::u128s(&mut keys);
    for (slot, key) in displays.iter_mut().zip(keys) {
        *slot = otter_core::sort::unpack_bounds(key);
    }
    Ok(displays)
}

/// Work areas are for window placement only; never crop actual capture topology.
pub(super) unsafe fn work_areas() -> Result<Vec<(Bounds, u32)>> {
    unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
        let out = &mut *(p.0 as *mut Vec<(Bounds, u32)>);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if out.len() >= 64 || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return BOOL(0);
        }
        let r = info.rcWork;
        if r.left < r.right && r.top < r.bottom {
            let (mut dx, mut dy) = (0, 0);
            let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
                && dx > 0
            {
                dx
            } else {
                96
            };
            out.push(([r.left, r.top, r.right, r.bottom], dpi));
        }
        BOOL(1)
    }
    let mut areas = Vec::new();
    if !EnumDisplayMonitors(
        None,
        None,
        Some(visit),
        LPARAM(&mut areas as *mut _ as isize),
    )
    .as_bool()
        || areas.is_empty()
    {
        return Err(Error::new(E_FAIL, "Cannot determine desktop work areas"));
    }
    Ok(areas)
}

/// Volatile evidence for immediate re-capture, never decoded from saved metadata.
/// A monitor move, DPI change or hotplug must not retarget a capture silently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RepeatArea {
    pub rect: Bounds,
    topology: Vec<Bounds>,
    monitors: Vec<(usize, u32, u32)>,
}
impl RepeatArea {
    pub fn bind(last: &crate::capture_last_region::Last) -> Option<Self> {
        let rect = last.rect();
        let topology = last.topology();
        if !crate::capture_last_region::covered(rect, topology) {
            return None;
        }
        Some(Self {
            rect,
            monitors: Self::identity(topology)?,
            topology: topology.to_vec(),
        })
    }

    fn identity(layout: &[Bounds]) -> Option<Vec<(usize, u32, u32)>> {
        layout
            .iter()
            .map(|&[x, y, _, _]| unsafe {
                let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL);
                let (mut dx, mut dy) = (0, 0);
                GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).ok()?;
                Some((monitor.0 as usize, dx, dy))
            })
            .collect()
    }

    pub fn current(&self) -> bool {
        unsafe { snapshot() }.is_ok_and(|layout| {
            layout == self.topology && Self::identity(&layout).as_ref() == Some(&self.monitors)
        })
    }
}
