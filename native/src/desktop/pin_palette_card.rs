//! Opaque specification card drawn separately from the owner pin, from a flattened thumbnail only.
use super::{
    image::Image,
    pin_palette_dock_paint::Ink,
    pin_palette_source::{buffer, Evidence},
    State,
};
use crate::{
    color_format::Format,
    pixels::Pixels,
    wcag_contrast::{contrast_ratio, BLACK, WHITE},
};
use otter_core::palette_oklab::Palette;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, GetMonitorInfoW, MonitorFromWindow, SelectObject, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_LEFT, DT_RIGHT, FW_NORMAL, HDC, HFONT,
    HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

const WIDTH: i32 = 768;
const BANNER: [i32; 4] = [24, 64, WIDTH - 24, 196];
const PAPER: [u8; 3] = [0x12, 0x16, 0x1D];
const CARD_BG: [u8; 3] = [0x19, 0x1E, 0x27];
const CARD_BORDER: [u8; 3] = [0x26, 0x2C, 0x36];
const OUTER_BORDER: [u8; 3] = [0x28, 0x2D, 0x37];
const SIGNAL: [u8; 3] = [0xD9, 0xFF, 0x38];
const MUTED: [u8; 3] = [0x8E, 0x98, 0xA8];

struct Font(HDC, HFONT, HGDIOBJ);
impl Font {
    unsafe fn new(dc: HDC) -> Result<Self> {
        let font = CreateFontW(
            -21,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        if font.is_invalid() {
            return Err(windows::core::Error::from_win32());
        }
        let prior = SelectObject(dc, font.into());
        if prior.is_invalid() {
            let _ = DeleteObject(font.into());
            return Err(windows::core::Error::from_win32());
        }
        Ok(Self(dc, font, prior))
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.0, self.2);
            let _ = DeleteObject(self.1.into());
        }
    }
}

pub(super) fn render(source: &Image, palette: &Palette) -> Result<Image> {
    let height = 252 + palette.swatches.len() as i32 * 50;
    let size = D2D_SIZE_U {
        width: WIDTH as u32,
        height: height as u32,
    };
    let dib = crate::software_dib::Bitmap::new(size)?;
    let (mut output, lease) = buffer((WIDTH * height * 4) as usize)?;
    let ink = Ink(dib.dc());
    unsafe {
        let _font = Font::new(dib.dc())?;
        ink.fill([0, 0, WIDTH, height], PAPER);
        ink.fill([24, 28, 28, 46], SIGNAL);
        ink.text(
            [38, 16, WIDTH - 24, 58],
            &crate::ui_text::text("pin-palette-card-title"),
            WHITE,
            DT_LEFT,
        );
        ink.fill(BANNER, CARD_BG);
        ink.stroke(BANNER, CARD_BORDER);
        ink.spectrum([24, 205, WIDTH - 24, 215], palette);
        ink.stroke([24, 205, WIDTH - 24, 215], CARD_BORDER);
        for (i, s) in palette.swatches.iter().enumerate() {
            let y = 228 + i as i32 * 50;
            ink.fill([24, y, WIDTH - 24, y + 45], CARD_BG);
            ink.stroke([24, y, WIDTH - 24, y + 45], CARD_BORDER);
            ink.fill([30, y + 6, 112, y + 39], s.rgb);
            ink.stroke([30, y + 6, 112, y + 39], CARD_BORDER);
            ink.text(
                [126, y, 224, y + 45],
                &Format::Hex.describe(s.rgb),
                WHITE,
                DT_LEFT,
            );
            ink.text(
                [232, y, 432, y + 45],
                &Format::Rgb.describe(s.rgb),
                MUTED,
                DT_LEFT,
            );
            ink.text(
                [444, y, 504, y + 45],
                &format!("{}%", s.percent),
                SIGNAL,
                DT_LEFT,
            );
            let dark = contrast_ratio(s.rgb, BLACK);
            let light = contrast_ratio(s.rgb, WHITE);
            let key = if dark >= light {
                "pin-palette-card-black"
            } else {
                "pin-palette-card-white"
            };
            let label = format!("{} {:.2}:1", crate::ui_text::text(key), dark.max(light));
            ink.text([512, y, WIDTH - 35, y + 45], &label, MUTED, DT_RIGHT);
        }
        ink.stroke([0, 0, WIDTH, height], OUTER_BORDER);
        dib.copy_into(&mut output)?;
    }
    for pixel in output.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    thumbnail(source, &mut output);
    Ok(Image {
        width: size.width,
        height: size.height,
        pixels: Pixels::from_reserved(output, lease),
    })
}

fn thumbnail(source: &Image, output: &mut [u8]) {
    let [l, t, r, b] = BANNER;
    let scale =
        ((r - l) as f64 / f64::from(source.width)).min((b - t) as f64 / f64::from(source.height));
    let w = (f64::from(source.width) * scale).round().max(1.) as usize;
    let h = (f64::from(source.height) * scale).round().max(1.) as usize;
    let x = (l + r - w as i32) as usize / 2;
    let y = (t + b - h as i32) as usize / 2;
    let (sw, sh) = (source.width as usize, source.height as usize);
    for row in 0..h {
        for col in 0..w {
            let src = (row * sh / h * sw + col * sw / w) * 4;
            let dst = ((y + row) * WIDTH as usize + x + col) * 4;
            let inv = 255 - u16::from(source.pixels[src + 3]);
            for c in 0..3 {
                output[dst + c] = source.pixels[src + c]
                    .saturating_add((u16::from(output[dst + c]) * inv / 255) as u8);
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Origin {
    pub(super) unit: crate::workspace_id::UnitId,
    evidence: Evidence,
    retired: Arc<AtomicBool>,
}

impl Origin {
    pub(super) fn new(state: &State, evidence: Evidence, retired: Arc<AtomicBool>) -> Self {
        Self {
            unit: state.unit_id.clone(),
            evidence,
            retired,
        }
    }

    pub(super) fn current(&self, state: &State) -> bool {
        !self.retired.load(Ordering::Acquire)
            && self.unit == state.unit_id
            && self.evidence.current(state)
    }
}

pub(super) unsafe fn open(hwnd: HWND, state: &State, card: Image, origin: Origin) -> Result<()> {
    let mut bounds = RECT::default();
    GetWindowRect(hwnd, &mut bounds)?;
    let gap = otter_core::capture_loupe_layout::scale(24, GetDpiForWindow(hwnd));
    let (x, y) = (bounds.left + gap, bounds.top + gap);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let at = if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
        .as_bool()
    {
        let a = info.rcWork;
        POINT {
            x: x.clamp(a.left, (a.right - card.width as i32).max(a.left)),
            y: y.clamp(a.top, (a.bottom - card.height as i32).max(a.top)),
        }
    } else {
        POINT { x, y }
    };
    super::open_job::start_positioned(
        hwnd,
        state,
        super::open_job::Input::PaletteCard(card, Box::new(origin)),
        true,
        Some((at, None)),
    )
}
