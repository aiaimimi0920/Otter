//! Paper geometry in device pixels, including immutable driver hard margins.
use super::{Failure, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaperKind {
    A4,
    Letter,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginPreset {
    Normal,
    Narrow,
}
/// `printable` uses physical-paper coordinates (including the driver's hard margin).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Device {
    pub dpi: [u32; 2],
    pub paper: [u32; 2],
    pub printable: Rect,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}
impl Device {
    pub fn nominal(settings: Settings, dpi: [u32; 2]) -> Self {
        let mut um = match settings.paper {
            PaperKind::A4 => [210_000, 297_000],
            PaperKind::Letter => [215_900, 279_400],
        };
        if settings.orientation == Orientation::Landscape {
            um.swap(0, 1);
        }
        let paper = [physical(um[0], dpi[0]), physical(um[1], dpi[1])];
        Self {
            dpi,
            paper,
            printable: Rect {
                x: 0,
                y: 0,
                w: paper[0],
                h: paper[1],
            },
        }
    }
    pub(super) fn content_area(self, settings: Settings) -> Result<(Rect, Option<Rect>), Failure> {
        let Self {
            dpi: [dx, dy],
            paper: [pw, ph],
            printable: p,
        } = self;
        if !(1..=9600).contains(&dx)
            || !(1..=9600).contains(&dy)
            || p.x.saturating_add(p.w) > pw
            || p.y.saturating_add(p.h) > ph
            || pw > 200_000
            || ph > 200_000
        {
            return Err(Failure::Dimensions);
        }
        let margin = match settings.margins {
            MarginPreset::Normal => 12700,
            MarginPreset::Narrow => 6350,
        };
        let (mx, my) = (physical(margin, dx), physical(margin, dy));
        let (x, y) = (p.x.max(mx), p.y.max(my));
        let right = (p.x + p.w).min(pw.saturating_sub(mx));
        let bottom = (p.y + p.h).min(ph.saturating_sub(my));
        let footer_height = if settings.footer {
            physical(6350, dy).max(1)
        } else {
            0
        };
        let w = right.saturating_sub(x);
        let h = bottom.saturating_sub(y).saturating_sub(footer_height);
        if w == 0 || h == 0 {
            return Err(Failure::Dimensions);
        }
        Ok((
            Rect { x, y, w, h },
            settings.footer.then_some(Rect {
                x,
                y: y + h,
                w,
                h: footer_height,
            }),
        ))
    }
}

fn physical(um: u32, dpi: u32) -> u32 {
    ((u64::from(um) * u64::from(dpi) + 12_700) / 25_400).min(u64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_dpi_and_driver_margins_bound_the_printable_content() {
        let mut settings = Settings::recommend(1600, 900);
        settings.paper = PaperKind::Letter;
        let mut device = Device::nominal(settings, [600, 300]);
        assert_eq!(device.paper, [6600, 2550]);
        device.printable = Rect {
            x: 340,
            y: 90,
            w: 5960,
            h: 2180,
        };
        let (content, footer) = device.content_area(settings).unwrap();
        assert_eq!(
            content,
            Rect {
                x: 340,
                y: 150,
                w: 5960,
                h: 2045
            }
        );
        assert_eq!(
            footer.unwrap(),
            Rect {
                x: 340,
                y: 2195,
                w: 5960,
                h: 75
            }
        );
        device.printable.w += 400;
        assert!(device.content_area(settings).is_err());
    }
}
