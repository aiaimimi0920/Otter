//! Host Tile CLI facade injecting profile-based startup UI installation into otter-surface-ui.
pub use otter_surface_ui::tile_terminal::{config, pump, wait};
use windows::core::Result;

pub fn run(command: crate::tile_cli::Command) -> Result<()> {
    otter_surface_ui::tile_terminal::run_with_startup_ui(command, |profile| {
        super::settings_startup::resolve_in_profile(None, false, profile)?.install_startup_ui()
    })
}
