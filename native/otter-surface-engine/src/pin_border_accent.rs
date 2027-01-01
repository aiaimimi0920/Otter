//! Pure physical border padding and premultiplied BGRA ring calculations shared by software DIB frames and pin chrome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Accent {
    #[default]
    Idle,
    Editing,
    Live,
}
impl Accent {
    pub fn rings(self, alpha: u8, width: u32) -> (u32, [u8; 4], [u8; 4]) {
        let premul = |b: u8, g: u8, r: u8, a: u8| {
            let scale = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            [scale(b), scale(g), scale(r), a]
        };
        let dark = premul(27, 24, 24, ((u16::from(alpha) * 115 + 127) / 255) as u8);
        match self {
            Self::Idle => (width / 2, dark, [alpha; 4]),
            Self::Editing => (
                (width / 4).max(1).min(width),
                dark,
                premul(56, 255, 217, alpha),
            ),
            Self::Live => (0, [alpha; 4], [alpha; 4]),
        }
    }
}
pub fn width(dpi: u32) -> u32 {
    (2 * dpi.clamp(96, 768) + 48) / 96
}
pub fn alpha(opacity: f32) -> u8 {
    ((0.5 + opacity * 0.5) * 255.0).round() as u8
}
