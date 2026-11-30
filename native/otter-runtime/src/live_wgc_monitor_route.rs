//! Resolve the selected GDI monitor to exactly one active DisplayConfig
//! target. Do not equate GDI names, dimensions or a friendly display name
//! with an output identity. Reject clone sources and incomplete observations.
use super::Output;
use windows::Win32::{Devices::Display::*, Graphics::Gdi::*, UI::HiDpi::*};

#[derive(Clone, PartialEq)]
pub(super) struct Route {
    pub(super) output: Output,
    endpoints: [(i32, u32, u32); 2],
    rotation: DISPLAYCONFIG_ROTATION,
}
fn name(s: &[u16]) -> Option<String> {
    let len = s.iter().position(|v| *v == 0)?;
    (len != 0)
        .then(|| String::from_utf16(&s[..len]).ok())
        .flatten()
}
fn paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    unsafe {
        let (mut n, mut m) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut m).0 != 0
            || !(1..=128).contains(&n)
            || !(1..=512).contains(&m)
        {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n,
            paths.as_mut_ptr(),
            &mut m,
            modes.as_mut_ptr(),
            None,
        )
        .0 != 0
            || n as usize > paths.len()
            || m as usize > modes.len()
        {
            return None;
        }
        paths.truncate(n as usize);
        Some(paths)
    }
}
pub(super) fn resolve(monitor: HMONITOR) -> Option<Route> {
    unsafe {
        // Require an already physical coordinate context; never change process DPI.
        if monitor.0.is_null()
            || !AreDpiAwarenessContextsEqual(
                GetThreadDpiAwarenessContext(),
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            )
            .as_bool()
        {
            return None;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, &mut info.monitorInfo).ok().ok()?;
        let gdi = name(&info.szDevice)?;
        let bounds = info.monitorInfo.rcMonitor;
        crate::capture_target::dimensions(bounds).ok()?;
        let (mut dx, mut dy) = (0, 0);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).ok()?;
        if dx == 0 || dy == 0 {
            return None;
        }
        let path = unique(&paths()?, &gdi, |s| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of_val(&source) as u32,
                adapterId: s.adapterId,
                id: s.id,
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                return None;
            }
            name(&source.viewGdiDeviceName)
        })?;
        let (s, t) = (path.sourceInfo, path.targetInfo);
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of_val(&target) as u32,
            adapterId: t.adapterId,
            id: t.id,
        };
        if DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
            return None;
        }
        Some(Route {
            output: Output {
                id: crate::tile_outputs::output_identity(&name(&target.monitorDevicePath)?),
                bounds,
                dpi: [dx, dy],
            },
            endpoints: [
                (s.adapterId.HighPart, s.adapterId.LowPart, s.id),
                (t.adapterId.HighPart, t.adapterId.LowPart, t.id),
            ],
            rotation: t.rotation,
        })
    }
}
// A failed source-name lookup anywhere means we could have missed a clone.
fn unique(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    gdi: &str,
    mut lookup: impl FnMut(DISPLAYCONFIG_PATH_SOURCE_INFO) -> Option<String>,
) -> Option<DISPLAYCONFIG_PATH_INFO> {
    let mut result = None;
    for path in paths {
        if lookup(path.sourceInfo)?.eq_ignore_ascii_case(gdi) {
            if !path.targetInfo.targetAvailable.as_bool() || result.is_some() {
                return None;
            }
            result = Some(*path);
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_display_routes_require_one_available_target_and_a_complete_source_lookup() {
        let mut a = DISPLAYCONFIG_PATH_INFO::default();
        a.targetInfo.targetAvailable = true.into();
        a.targetInfo.id = 2;
        let mut b = a;
        b.targetInfo.id = 3;
        b.sourceInfo.id = 1;
        for (second, want) in [
            (Some("OTHER"), Some(2)),
            (Some("DISPLAY"), None),
            (None, None),
        ] {
            assert_eq!(
                unique(&[a, b], "display", |s| if s.id == 0 {
                    Some("Display".into())
                } else {
                    second.map(str::to_string)
                })
                .map(|p| p.targetInfo.id),
                want
            );
        }
        a.targetInfo.targetAvailable = false.into();
        assert!(unique(&[a], "display", |_| Some("display".into())).is_none());
    }
}
