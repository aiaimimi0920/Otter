//! Build script generating compacted QuickJS bootstrap modules for otter-surface-engine.
#[path = "build_support/js_bootstrap.rs"]
mod js_bootstrap;

fn main() {
    js_bootstrap::generate();
}
