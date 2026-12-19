//! Physical rectangles only, including anonymous monitors; never enumerate window titles or devices.
use crate::capture_loupe_layout::Bounds;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::{
    core::{Error, Result, BOOL},
    Win32::{Foundation::*, Graphics::Gdi::*},
};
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
