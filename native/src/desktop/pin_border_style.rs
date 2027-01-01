//! Physical padding and premultiplied BGRA for stationary and moving pins; document pixels remain unchanged.
pub(crate) use otter_surface_engine::pin_border_accent::{alpha, width, Accent};

/// Expand a host rectangle on all four sides by its visible white border width.
/// Unbound unit-test fixtures (`chrome` not attached) retain zero padding.
pub(in crate::desktop) fn outer_rect(
    owner: windows::Win32::Foundation::HWND,
    state: &super::State,
    rect: windows::Win32::Foundation::RECT,
    dpi: u32,
) -> windows::Win32::Foundation::RECT {
    let pad = if state.chrome.borrow().upgrade().is_some()
        && super::application::chrome::border_visible(&state.chrome, owner)
    {
        width(dpi) as i32
    } else {
        0
    };
    windows::Win32::Foundation::RECT {
        left: rect.left.saturating_sub(pad),
        top: rect.top.saturating_sub(pad),
        right: rect.right.saturating_add(pad),
        bottom: rect.bottom.saturating_add(pad),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn border_opacity_has_half_strength_floor_and_tracks_current_image() {
        for (image, expected) in [(0.0, 128), (0.3, 166), (0.5, 191), (1.0, 255)] {
            assert_eq!(alpha(image), expected);
        }
        assert_eq!(width(96), 2);
        assert_eq!(width(144), 3);
        assert_eq!(width(768), 16);
    }
}
