//! Theme the attached dock, keeping the spectrum and WCAG samples in the source color space.
use crate::{
    color_format::Format,
    desktop::{chrome_skin as skin, modal_shell, strip_theme},
    wcag_contrast::WcagAudit,
};
use otter_core::{
    capture_loupe_layout::scale,
    palette_oklab::Palette,
    pin_palette_layout::{spectral_segments, Dock, Hit},
};
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    DrawTextW, FillRect, FrameRect, GetStockObject, SelectObject, SetBkMode, SetDCBrushColor,
    SetTextColor, DC_BRUSH, DEFAULT_GUI_FONT, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, HFONT, HGDIOBJ,
    TRANSPARENT,
};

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

fn rgb(value: u32) -> [u8; 3] {
    let [_, r, g, b] = value.to_be_bytes();
    [r, g, b]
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
    let c = strip_theme::current().colors();
    let r4 = scale(4, dpi).max(3);

    ink.fill([0, 0, area.right, area.bottom], rgb(c.background));
    let dock = Dock::new(area.right, dpi, palette.swatches.len());
    ink.spectrum(dock.spectrum, palette);
    ink.stroke(dock.spectrum, rgb(c.line));

    let old_font = select_font(dc, mono_font);
    for (i, (&[l, t, r, b], swatch)) in dock.colors.iter().zip(&palette.swatches).enumerate() {
        let hot = hover == Some(Hit::Color(i));
        let anchored = base == Some(i);
        let split = t + (b - t) * 14 / 25;
        let card_rc = rect([l, t, r, b]);
        modal_shell::aa::rounded(dc, card_rc, r4, pack_rgb(swatch.rgb), pack_rgb(swatch.rgb));
        modal_shell::aa::fill(dc, rect([l + 1, split, r - 1, b - 1]), c.panel);
        modal_shell::aa::fill(dc, rect([l + 1, split, r - 1, split + 1]), c.line);
        let rim = if hot || anchored { c.accent } else { c.edge };
        ink.stroke([l, t, r, b], rgb(rim));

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
            rgb(if hot { c.accent } else { c.text }),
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
        let role = if hit == Hit::Close && hot {
            skin::Command::Destructive
        } else {
            skin::Command::Standard
        };
        let style = skin::command(role, skin::interaction(true, hot, false), false);
        modal_shell::aa::rounded(dc, rect(area), r4, style.fill, style.edge);
        ink.text(area, label, rgb(style.ink), DT_CENTER);
    }
    let _ = SelectObject(dc, old_font);
    ink.stroke([0, 0, area.right, area.bottom], rgb(c.edge));
}
