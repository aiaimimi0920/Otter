//! Shared NeuroDesign dark-glass paint geometry (`#12161D` + `#D9FF38`) for the attached OKLab palette dock.
use crate::{color_format::Format, desktop::modal_shell, wcag_contrast::WcagAudit};
use otter_core::{
    capture_loupe_layout::scale,
    palette_oklab::Palette,
    pin_palette_layout::{spectral_segments, Dock, Hit},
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

fn pack_rgb([r, g, b]: [u8; 3]) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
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

unsafe fn select_font(dc: HDC, font: HFONT) -> HGDIOBJ {
    let obj = if !font.is_invalid() {
        HGDIOBJ(font.0)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    SelectObject(dc, obj)
}

pub(super) unsafe fn paint(
    dc: HDC,
    area: RECT,
    dpi: u32,
    (ui_font, mono_font): (HFONT, HFONT),
    palette: &Palette,
    format: Format,
    base: Option<usize>,
    hover: Option<Hit>,
) {
    let ink = Ink(dc);
    let bg = [0x12, 0x16, 0x1D];
    let outer_bd = [0x28, 0x2D, 0x37];
    let text_main = [0xF3, 0xF5, 0xF7];
    let accent = [0xD9, 0xFF, 0x38];
    let r4 = scale(4, dpi).max(3);

    ink.fill([0, 0, area.right, area.bottom], bg);
    let dock = Dock::new(area.right, dpi, palette.swatches.len());
    ink.spectrum(dock.spectrum, palette);
    ink.stroke(dock.spectrum, [0x26, 0x2C, 0x36]);

    let old_font = select_font(dc, mono_font);
    for (i, (&[l, t, r, b], swatch)) in dock.colors.iter().zip(&palette.swatches).enumerate() {
        let hot = hover == Some(Hit::Color(i));
        let anchored = base == Some(i);
        let split = t + (b - t) * 14 / 25;
        let card_rc = rect([l, t, r, b]);
        modal_shell::aa::rounded(dc, card_rc, r4, pack_rgb(swatch.rgb), pack_rgb(swatch.rgb));
        modal_shell::aa::fill(dc, rect([l + 1, split, r - 1, b - 1]), 0x191E27);
        modal_shell::aa::fill(dc, rect([l + 1, split, r - 1, split + 1]), 0x262C36);
        let rim = if hot || anchored { 0xD9FF38 } else { 0x2D3440 };
        ink.stroke(
            [l, t, r, b],
            [(rim >> 16) as u8, (rim >> 8) as u8, rim as u8],
        );

        let tag = match base {
            Some(j) if j == i => "A".to_string(),
            Some(j) => WcagAudit::evaluate(palette.swatches[j].rgb, swatch.rgb).compact(),
            None => String::new(),
        };
        let atop = if crate::color_format::use_black_cross(swatch.rgb) {
            [0x10, 0x14, 0x0C]
        } else {
            [0xF8, 0xFA, 0xFC]
        };
        let pad = scale(5, dpi).max(3);
        ink.text(
            [l + pad, t + 1, r - pad, split],
            &format!("{}%", swatch.percent),
            atop,
            DT_LEFT,
        );
        if !tag.is_empty() {
            ink.text([l + pad, t + 1, r - pad, split], &tag, atop, DT_RIGHT);
        }
        ink.text(
            [l + 3, split + 1, r - 3, b - 1],
            &format.describe(swatch.rgb),
            if hot { accent } else { text_main },
            DT_CENTER,
        );
    }

    let _ = select_font(dc, ui_font);
    for (area, hit, label) in [
        (
            dock.buttons[0],
            Hit::CopyCss,
            crate::ui_text::text("pin-palette-copy-css"),
        ),
        (
            dock.buttons[1],
            Hit::PinCard,
            crate::ui_text::text("pin-palette-pin-card"),
        ),
        (dock.buttons[2], Hit::Close, "✕"),
    ] {
        let hot = hover == Some(hit);
        let (fill, border, fg) = match (hit, hot) {
            (Hit::Close, true) => (0x381D22, 0x7A3A45, [0xFF, 0x8A, 0x8A]),
            (Hit::Close, false) => (0x191E27, 0x262C36, [0x8E, 0x98, 0xA8]),
            (_, true) => (0x262E3B, 0xD9FF38, text_main),
            (_, false) => (0x1D232D, 0x2D3440, text_main),
        };
        modal_shell::aa::rounded(dc, rect(area), r4, fill, border);
        ink.text(area, label, fg, DT_CENTER);
    }
    let _ = SelectObject(dc, old_font);
    ink.stroke([0, 0, area.right, area.bottom], outer_bd);
}
