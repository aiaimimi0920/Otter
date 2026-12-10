//! WCAG sRGB contrast. Compare unrounded ratios; formatting is presentation only.
use crate::color_format::Format;

pub const BLACK: [u8; 3] = [0; 3];
pub const WHITE: [u8; 3] = [255; 3];

pub(crate) fn linear_srgb(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub fn srgb_relative_luminance(rgb: [u8; 3]) -> f64 {
    let [r, g, b] = rgb.map(linear_srgb);
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let [a, b] = [a, b].map(srgb_relative_luminance);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Grade {
    Fail,
    Aa,
    Aaa,
}

impl Grade {
    fn against(ratio: f64, aa: f64, aaa: f64) -> Self {
        if ratio >= aaa {
            Self::Aaa
        } else if ratio >= aa {
            Self::Aa
        } else {
            Self::Fail
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fail => "Fail ✕",
            Self::Aa => "AA ✓",
            Self::Aaa => "AAA ✓",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WcagAudit {
    pub base: [u8; 3],
    pub sample: [u8; 3],
    pub ratio: f64,
    pub normal: Grade,
    pub large: Grade,
}

impl WcagAudit {
    pub fn evaluate(base: [u8; 3], sample: [u8; 3]) -> Self {
        let ratio = contrast_ratio(base, sample);
        Self {
            base,
            sample,
            ratio,
            normal: Grade::against(ratio, 4.5, 7.),
            large: Grade::against(ratio, 3., 4.5),
        }
    }

    pub fn compact(self) -> String {
        let label = match (self.normal, self.large) {
            (Grade::Aaa, _) => "AAA",
            (Grade::Aa, _) => "AA",
            (_, Grade::Aa) => "UI✓",
            _ => "✕",
        };
        format!("{:.1}:1 {label}", self.ratio)
    }

    pub fn format_report(&self, format: Format) -> String {
        format!(
            "{} on {} — WCAG {:.2}:1 (Normal {} · UI/Large {})",
            format.describe(self.sample),
            format.describe(self.base),
            self.ratio,
            self.normal.label(),
            self.large.label(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_contrast_grades_use_unrounded_symmetric_srgb_ratios() {
        use Grade::*;
        for (shade, expected, normal, large) in [
            (0x00, "21.00", Aaa, Aaa),
            (0x76, "4.54", Aa, Aaa),
            (0x77, "4.48", Fail, Aa),
            (0x94, "3.03", Fail, Aa),
            (0x95, "3.00", Fail, Fail),
        ] {
            let a = WcagAudit::evaluate(WHITE, [shade; 3]);
            assert_eq!(format!("{:.2}", a.ratio), expected, "{shade:#x}");
            assert_eq!((a.normal, a.large), (normal, large), "{shade:#x}");
            assert_eq!(a.ratio, contrast_ratio([shade; 3], WHITE));
        }
        assert_eq!(contrast_ratio(WHITE, WHITE), 1.);
    }

    #[test]
    fn wcag_contrast_reports_use_selected_format_and_foreground_order() {
        let audit = WcagAudit::evaluate(WHITE, BLACK);
        for (format, prefix) in [
            (Format::Hex, "#000000 on #FFFFFF"),
            (Format::Rgb, "rgb(0, 0, 0) on rgb(255, 255, 255)"),
            (Format::Hsl, "hsl(0, 0%, 0%) on hsl(0, 0%, 100%)"),
        ] {
            assert_eq!(
                audit.format_report(format),
                format!("{prefix} — WCAG 21.00:1 (Normal AAA ✓ · UI/Large AAA ✓)")
            );
        }
    }
}
