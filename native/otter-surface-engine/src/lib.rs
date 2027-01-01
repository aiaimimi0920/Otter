//! Otter Surface presentation, QuickJS subset engine, SVG/WebP/Shader workers, and image decode extensions.
pub(crate) use otter_core::*;
pub(crate) use otter_media::*;
pub(crate) use otter_runtime::*;

#[cfg(all(not(test), feature = "test-support"))]
static PRODUCT_PROCESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Called at the start of `otter.exe`'s `main()` so even when Cargo unifies `test-support`
/// into an integration-test build of the product EXE, worker spawning stays on `--native-*-worker`.
pub fn mark_product_process() {
    #[cfg(all(not(test), feature = "test-support"))]
    PRODUCT_PROCESS.store(true, std::sync::atomic::Ordering::Release);
}

pub fn in_libtest_harness() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(all(not(test), feature = "test-support"))]
    {
        !PRODUCT_PROCESS.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        false
    }
}

#[cfg(windows)]
pub mod image_decode;
pub mod pin_border_accent;
#[cfg(windows)]
pub mod shader_angle;
#[cfg(windows)]
pub mod shader_candidate;
#[cfg(windows)]
pub mod shader_process;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod shader_worker;
#[cfg(windows)]
pub mod shader_worker_wire;
#[cfg(windows)]
#[path = "software_bitmap.rs"]
pub mod software_dib;
pub mod surface_action_ack;
pub mod surface_click_event;
pub mod surface_click_route;
pub mod surface_confirmation;
pub mod surface_embedded_control;
#[cfg(windows)]
pub mod surface_image_paint;
pub mod surface_image_worker_host;
#[path = "surface_webp_process.rs"]
pub mod surface_image_worker_process;
#[cfg(windows)]
pub mod surface_image_worker_session;
pub mod surface_input_event;
#[cfg(windows)]
pub mod surface_javascript;
#[cfg(windows)]
pub mod surface_javascript_event;
#[cfg(windows)]
pub mod surface_javascript_wire;
#[cfg(windows)]
pub mod surface_javascript_worker;
pub mod surface_live_binding;
pub mod surface_live_trigger_event;
#[cfg(windows)]
pub mod surface_native_measure;
pub mod surface_paint_frame;
pub mod surface_presentation;
pub mod surface_scroll;
pub mod surface_svg_worker;
#[cfg(windows)]
pub mod surface_text;
#[cfg(any(
    test,
    debug_assertions,
    feature = "smoke-test",
    feature = "test-support"
))]
pub mod surface_webp_smoke;
pub mod surface_webp_worker;

#[cfg(all(test, windows))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
pub(crate) use temp_root::test_temp_root;

#[cfg(all(test, windows))]
mod surface_worker_entries {
    #[test]
    #[ignore = "private bounded Shader child entry; invoked by parent fixtures"]
    fn shader_worker_entry() {
        std::process::exit(if crate::shader_worker::run_inherited().is_ok() {
            0
        } else {
            1
        });
    }
    #[test]
    #[ignore = "private bounded JavaScript worker; parent fixtures only"]
    fn javascript_worker_entry() {
        std::process::exit(
            if crate::surface_javascript_worker::run_inherited().is_ok() {
                0
            } else {
                1
            },
        );
    }
    #[test]
    #[ignore = "explicit diagnostic parent only; same bounded worker and operation deadlines"]
    fn javascript_diagnostic_worker_entry() {
        crate::surface_javascript_wire::diagnostics::with_success_reports(|| {
            std::process::exit(
                if crate::surface_javascript_worker::run_inherited().is_ok() {
                    0
                } else {
                    1
                },
            );
        });
    }
    #[test]
    #[ignore = "private SVG child invoked by bounded parent tests"]
    fn svg_worker_entry() {
        std::process::exit(if crate::surface_svg_worker::run_inherited().is_ok() {
            0
        } else {
            1
        });
    }
    #[test]
    #[ignore = "private SVG session child invoked by bounded parent tests"]
    fn svg_session_worker_entry() {
        std::process::exit(
            if crate::surface_svg_worker::run_session_inherited().is_ok() {
                0
            } else {
                1
            },
        );
    }
    #[test]
    #[ignore = "private pipe child entry; invoked by bounded parent tests"]
    fn webp_worker_entry() {
        std::process::exit(if crate::surface_webp_worker::run_inherited().is_ok() {
            0
        } else {
            1
        });
    }
    #[test]
    #[ignore = "private session pipe child entry; invoked by bounded parent tests"]
    fn webp_session_worker_entry() {
        std::process::exit(
            if crate::surface_webp_worker::run_session_inherited().is_ok() {
                0
            } else {
                1
            },
        );
    }
}
