//! Windows DirectComposition/D3D11/D3D12/Software rendering surfaces and composition lifetime owners.
pub(crate) use otter_core::{byte_budget, pixels, viewport};
#[cfg(all(test, windows))]
pub(crate) use otter_desktop_kit::host_apartment::{Apartment, Window};
#[cfg(windows)]
pub(crate) use otter_desktop_kit::{render_frame, smoke_timing, win_prelude};
#[cfg(windows)]
pub(crate) use otter_runtime::workspace;
#[cfg(windows)]
pub(crate) use otter_surface_engine::software_dib;

#[cfg(windows)]
pub mod click_through_styles;
#[cfg(windows)]
pub mod composition;
#[cfg(windows)]
pub mod composition_creation;
#[cfg(windows)]
pub mod composition_d3d12;
#[cfg(windows)]
#[path = "composition_d3d12_lifetime.rs"]
pub mod composition_lifetime;
#[cfg(windows)]
pub mod composition_present_status;
#[cfg(windows)]
pub mod composition_retirement;
#[cfg(all(test, windows))]
mod composition_software_transition_tests;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod presentation_readback_test;
#[cfg(windows)]
pub mod render_surface;
#[cfg(windows)]
pub mod render_window_visibility;
#[cfg(windows)]
pub mod ruler_surface;
#[cfg(windows)]
pub mod software_surface;
