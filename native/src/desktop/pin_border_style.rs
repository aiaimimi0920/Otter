//! Physical padding and premultiplied BGRA for stationary and moving pins; document pixels remain unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Accent {
    Idle,
    Hover,
    Editing,
    Live,
}
impl Accent {
    pub(crate) fn rings(self, alpha: u8, width: u32) -> (u32, [u8; 4], [u8; 4]) {
        let premul = |b: u8, g: u8, r: u8, a: u8| {
            let scale = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            [scale(b), scale(g), scale(r), a]
        };
        let dark = premul(27, 24, 24, ((u16::from(alpha) * 115 + 127) / 255) as u8);
        match self {
            Self::Idle => (width / 2, dark, [alpha; 4]),
            Self::Hover => (width / 2, dark, premul(141, 255, 233, alpha)),
            Self::Editing => (
                (width / 4).max(1).min(width),
                dark,
                premul(56, 255, 217, alpha),
            ),
            Self::Live => (0, [alpha; 4], [alpha; 4]),
        }
    }
}
pub(crate) fn width(dpi: u32) -> u32 {
    (2 * dpi.clamp(96, 768) + 48) / 96
}
pub(crate) fn alpha(opacity: f32) -> u8 {
    ((0.5 + opacity * 0.5) * 255.0).round() as u8
}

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
