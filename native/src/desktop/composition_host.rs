//! Host composition facade combining extracted GPU/DComp owners with live/relay sessions.
pub use otter_render_surface::composition::*;

#[allow(unused_imports)]
use windows::core::{Error, Interface, Result};
#[allow(unused_imports)]
use windows::Win32::Foundation::{E_FAIL, HWND};
#[allow(unused_imports)]
use windows::Win32::Graphics::Direct2D::Common::*;
#[allow(unused_imports)]
use windows::Win32::Graphics::Direct2D::*;
#[cfg(test)]
#[allow(unused_imports)]
use windows::Win32::Graphics::Direct3D::*;
#[allow(unused_imports)]
use windows::Win32::Graphics::Direct3D11::*;
#[allow(unused_imports)]
use windows::Win32::Graphics::Dxgi::Common::*;
#[allow(unused_imports)]
use windows::Win32::Graphics::Dxgi::*;

#[path = "composition_live.rs"]
pub mod live;
pub use otter_relay_ui::composition_relay as relay;
