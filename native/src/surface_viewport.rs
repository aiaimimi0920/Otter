//! Shared client-area/DPI/font contracts for HWNDs and isolated JS; no outer-window dimensions or second set of layout defaults.
use crate::{
    surface_length::Context,
    surface_text::{Align, Style, Whitespace},
};
use serde::Serialize;
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::GetClientRect},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pixels: [u32; 2],
    dpi: u32,
}
otter_core::impl_json_object! {
    for Viewport (deny_unknown) {
        req "pixels" => pixels: [u32; 2],
        req "dpi" => dpi: u32,
    }
}
impl Viewport {
    pub fn new(pixels: [u32; 2], dpi: u32) -> Result<Self> {
        let value = Self { pixels, dpi };
        value.validate()?;
        Ok(value)
    }
    pub fn validate(self) -> Result<()> {
        if self.dpi == 0 || self.pixels.iter().any(|v| *v > 32768) {
            return Err(Error::new(E_INVALIDARG, "Invalid Surface viewport"));
        }
        Ok(())
    }
    pub fn from_window(hwnd: HWND) -> Result<Self> {
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut rect)?;
        }
        if rect.right < 0 || rect.bottom < 0 {
            return Err(Error::new(E_INVALIDARG, "Invalid Surface viewport"));
        }
        Self::new([rect.right as u32, rect.bottom as u32], unsafe {
            GetDpiForWindow(hwnd)
        })
    }
    pub fn pixels(self) -> [u32; 2] {
        self.pixels
    }
    pub fn dpi(self) -> u32 {
        self.dpi
    }
    pub fn ratio(self) -> f64 {
        f64::from(self.dpi) / 96.
    }
    pub fn logical(self) -> [f32; 2] {
        self.pixels.map(|v| v as f32 * 96. / self.dpi as f32)
    }
    pub fn context(self) -> Context {
        context(self.logical())
    }
}
pub fn style() -> Style<'static> {
    Style {
        family: "Segoe UI",
        size: 16.,
        weight: 400,
        whitespace: Whitespace::Normal,
        align: Align::Start,
        line_height: None,
    }
}
pub fn context(size: [f32; 2]) -> Context {
    Context {
        axis: size[0],
        viewport: size,
        container: size,
        root_font: 16.,
        font: 16.,
        fraction: None,
    }
}
