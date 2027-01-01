//! Host Surface JavaScript facade combining the pure QuickJS session engine with authorized/signed Loom runtimes.
pub use otter_surface_engine::surface_javascript::*;

#[path = "surface_javascript_authorized.rs"]
pub mod authorized;
#[path = "surface_javascript_signed.rs"]
pub mod signed;

#[cfg(test)]
#[path = "surface_javascript_runtime_tests.rs"]
mod runtime_tests;
