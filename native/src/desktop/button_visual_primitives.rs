//! RGB conversion and the few fixed inks still used by host-owned overlays.
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

pub(in crate::desktop) const SIGNAL: u32 = 0xd9ff38;
pub(in crate::desktop) fn d2d_color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a,
    }
}
