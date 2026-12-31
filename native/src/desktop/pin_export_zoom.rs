//! Freeze document and physical presentation geometry without sampling or flattening pixels.
use super::{display_snapshot, export, State};
use otter_core::export_zoom_policy::{ExportScaleMode, PinZoomSnapshot};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, HMENU, MF_STRING};
pub(super) const COPY_SCALED_VIEW: usize = 0x1059;
pub(super) fn snapshot(state: &State) -> Option<PinZoomSnapshot> {
    let canvas = state.canvas.borrow();
    if !canvas.pinned || canvas.live_pin || canvas.display_waiting {
        return None;
    }
    let frame = state.resolved_display.borrow();
    let (image, editor) = display_snapshot::capture(&canvas, frame.as_ref())?;
    let natural_size = export::dimensions(&image, Some(&editor)).ok()?;
    let geometry = canvas.pixel_geometry()?;
    let mapping = editor.raster_base_projection();
    let density = mapping.map_or((1.0, 1.0), |p| {
        (
            p.source.width / p.target.width,
            p.source.height / p.target.height,
        )
    });
    let display = (
        natural_size.0 as f64 * density.0 * geometry.step.0 as f64 * geometry.source.0 as f64
            / image.width as f64,
        natural_size.1 as f64 * density.1 * geometry.step.1 as f64 * geometry.source.1 as f64
            / image.height as f64,
    );
    let display_size = dimensions(display)?;
    Some(PinZoomSnapshot {
        natural_size,
        display_size,
        pixel_view: state.pixel_view.get(),
    })
}
fn dimensions(size: (f64, f64)) -> Option<(u32, u32)> {
    if ![size.0, size.1]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0 && *v <= u32::MAX as f64)
    {
        return None;
    }
    Some((
        size.0.round().max(1.0) as u32,
        size.1.round().max(1.0) as u32,
    ))
}
pub(super) fn available(state: &State) -> bool {
    snapshot(state).is_some_and(|s| {
        (s.is_scaled() || s.pixel_view.show_grid)
            && s.output(ExportScaleMode::CurrentPinZoom).is_some()
    })
}
pub(super) unsafe fn command(hwnd: HWND, state: &State) {
    if !display_snapshot::ready(state) || state.modals.blocked() || state.file_dialog.get() {
        super::copy_job::cancel(state);
        return;
    }
    let Some(snapshot) =
        snapshot(state).filter(|s| s.output(ExportScaleMode::CurrentPinZoom).is_some())
    else {
        return;
    };
    super::copy_job::start_scaled(
        hwnd,
        state,
        export::zoom::Request {
            snapshot,
            bake_grid: snapshot.can_bake_grid(ExportScaleMode::CurrentPinZoom),
        },
    );
}
pub(super) unsafe fn append(menu: HMENU, state: &State) -> windows::core::Result<()> {
    if available(state) {
        AppendMenuW(
            menu,
            MF_STRING,
            COPY_SCALED_VIEW,
            &windows::core::HSTRING::from(format!(
                "{}\tCtrl+Shift+C",
                crate::ui_text::text("pin-copy-scaled-view")
            )),
        )?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_current_pin_zoom_rejects_nonfinite_physical_dimensions() {
        for size in [
            (f64::NAN, 10.0),
            (10.0, f64::INFINITY),
            (0.0, 10.0),
            (-1.0, 10.0),
        ] {
            assert_eq!(dimensions(size), None);
        }
        assert_eq!(dimensions((255.6, 128.4)), Some((256, 128)));
        assert_eq!(dimensions((0.2, 0.3)), Some((1, 1)));
    }
    #[test]
    fn export_current_pin_zoom_menu_budget_and_rounding_are_independent() {
        for (size, scaled, permitted) in [
            ((32, 32), false, true),
            ((33, 31), false, true),
            ((256, 256), true, true),
            ((8193, 32), true, false),
            ((8000, 4001), true, false),
        ] {
            let snapshot = PinZoomSnapshot {
                natural_size: (32, 32),
                display_size: size,
                pixel_view: Default::default(),
            };
            assert_eq!(snapshot.is_scaled(), scaled, "{size:?}");
            assert_eq!(
                snapshot.output(ExportScaleMode::CurrentPinZoom).is_some(),
                permitted,
                "{size:?}"
            );
            assert_eq!(
                snapshot.output(ExportScaleMode::Original1x1),
                Some((32, 32))
            );
        }
    }
}
