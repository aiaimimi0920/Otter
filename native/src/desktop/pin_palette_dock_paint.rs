//! Shared paint geometry for the headerless palette and its swatch audit badges.
use crate::{color_format::Format, wcag_contrast::WcagAudit};
use otter_core::{
    palette_oklab::Palette,
    pin_palette_layout::{spectral_segments, Dock},
};
use windows::Win32::{Foundation::*, Graphics::Gdi::*};

pub(super) struct Ink(pub HDC);

fn rect([left, top, right, bottom]: [i32; 4]) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn color([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from_le_bytes([r, g, b, 0]))
}

impl Ink {
    pub(super) unsafe fn fill(&self, bounds: [i32; 4], rgb: [u8; 3]) {
        SetDCBrushColor(self.0, color(rgb));
        FillRect(self.0, &rect(bounds), HBRUSH(GetStockObject(DC_BRUSH).0));
    }

    pub(super) unsafe fn stroke(&self, bounds: [i32; 4], rgb: [u8; 3]) {
        SetDCBrushColor(self.0, color(rgb));
        FrameRect(self.0, &rect(bounds), HBRUSH(GetStockObject(DC_BRUSH).0));
    }

    pub(super) unsafe fn text(
        &self,
        bounds: [i32; 4],
        text: &str,
        rgb: [u8; 3],
        align: DRAW_TEXT_FORMAT,
    ) {
        SetBkMode(self.0, TRANSPARENT);
        SetTextColor(self.0, color(rgb));
        let mut units: Vec<_> = text.encode_utf16().collect();
        DrawTextW(
            self.0,
            &mut units,
            &mut rect(bounds),
            align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }

    pub(super) unsafe fn spectrum(&self, bounds: [i32; 4], palette: &Palette) {
        let segments = spectral_segments(bounds, palette.swatches.iter().map(|s| s.share_permille));
        for (area, swatch) in segments.zip(&palette.swatches) {
            self.fill(area, swatch.rgb);
        }
    }
}

pub(super) unsafe fn paint(
    dc: HDC,
    area: RECT,
    dpi: u32,
    palette: &Palette,
    format: Format,
    base: Option<usize>,
    hover: Option<usize>,
    dark: bool,
) {
    let ink = Ink(dc);
    let (paper, card, border, text) = if dark {
        ([24, 28, 38], [38, 45, 59], [82, 95, 116], [248, 250, 252])
    } else {
        (
            [246, 248, 252],
            [226, 232, 241],
            [175, 186, 204],
            [15, 23, 42],
        )
    };
    ink.fill([0, 0, area.right, area.bottom], paper);
    let dock = Dock::new(area.right, dpi, palette.swatches.len());
    ink.spectrum(dock.spectrum, palette);
    for (i, (&[l, t, r, b], swatch)) in dock.colors.iter().zip(&palette.swatches).enumerate() {
        let split = t + (b - t) / 2;
        ink.fill([l, t, r, split], swatch.rgb);
        ink.fill([l, split, r, b], card);
        ink.stroke(
            [l, t, r, b],
            if hover == Some(i) {
                [64, 135, 250]
            } else {
                border
            },
        );
        let tag = match base {
            Some(j) if j == i => "A".to_string(),
            Some(j) => WcagAudit::evaluate(palette.swatches[j].rgb, swatch.rgb).compact(),
            None => String::new(),
        };
        let atop = if crate::color_format::use_black_cross(swatch.rgb) {
            [0; 3]
        } else {
            [255; 3]
        };
        ink.text(
            [l + 3, t, r - 3, split],
            &format!("{}%", swatch.percent),
            atop,
            DT_LEFT,
        );
        ink.text([l + 3, t, r - 3, split], &tag, atop, DT_RIGHT);
        ink.text(
            [l + 2, split, r - 2, b],
            &format.describe(swatch.rgb),
            text,
            DT_CENTER,
        );
    }
    for (area, label) in dock.buttons.into_iter().zip([
        crate::ui_text::text("pin-palette-copy-css"),
        crate::ui_text::text("pin-palette-pin-card"),
        "×",
    ]) {
        ink.fill(area, card);
        ink.stroke(area, border);
        ink.text(area, &label, text, DT_CENTER);
    }
}
