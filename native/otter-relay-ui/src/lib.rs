//! Otter Windows Live Relay viewer composition windows, sessions, observations, and remote trigger UI.
#![allow(unused_imports)]

pub(crate) use otter_core::*;
pub(crate) use otter_media::*;
pub(crate) use otter_relay_loom::{
    art_live_trigger, device_authorization_config, device_authorization_lease,
    device_session_client, live_relay_catalog_runtime, live_relay_control_owner,
    live_relay_control_runtime, live_relay_http, live_relay_media_endpoint,
    live_relay_media_pipeline, live_relay_media_socket, live_relay_media_transport,
    live_relay_media_worker, live_relay_source_runtime, live_relay_viewer_business,
    live_relay_viewer_runtime, live_relay_viewer_session, projection_account, projection_delivery,
    projection_delivery_runtime, surface_attach_runtime, surface_decision_runtime,
    surface_event_runtime, surface_javascript, surface_lifecycle_owner, surface_lifecycle_runtime,
    surface_live_binding_relay, surface_recovery_record, surface_recovery_runtime,
    surface_resource_runtime, surface_resource_snapshot, surface_result_commit,
};
pub(crate) use otter_runtime::*;
pub(crate) use otter_session_store::{
    app_settings_document, session_coordinates, session_document, session_file_guard,
    session_file_replace, session_file_write, session_projection_scope, session_source,
    session_window, session_write, settings_source,
};
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_surface_engine::shader_worker;
#[cfg(windows)]
pub(crate) use otter_surface_engine::{
    image_decode, software_dib, surface_action_ack, surface_click_event, surface_click_route,
    surface_confirmation, surface_embedded_control, surface_image_paint, surface_input_event,
    surface_javascript_event, surface_javascript_wire, surface_javascript_worker,
    surface_live_binding, surface_presentation, surface_scroll, surface_svg_worker,
    surface_webp_worker,
};
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub(crate) use otter_desktop_kit::{
    d2d_dc, foundation,
    host_apartment::{Apartment, Window},
    modal_shell, native_menu, session_end, strip_theme, unit_id, win_prelude, window_input_event,
};
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_desktop_kit::{
    modal_bitmap_fixture, private_desktop as workspace_window_fixture,
};
#[cfg(windows)]
pub(crate) use otter_render_surface::composition;
#[cfg(windows)]
pub(crate) use otter_surface_ui::{
    surface_authorized_window, surface_batch_decision_runtime, surface_capabilities,
    surface_event_batch_runtime, surface_event_record, surface_recovery_store, surface_window,
    surface_windows,
};

#[cfg(windows)]
#[derive(Clone, Copy)]
pub struct TriggerDialogs {
    pub show_trigger: unsafe fn(windows::Win32::Foundation::HWND, String) -> Option<String>,
    pub show_local_trigger: unsafe fn(windows::Win32::Foundation::HWND, String) -> Option<String>,
}

#[cfg(windows)]
static TRIGGER_DIALOGS: std::sync::OnceLock<TriggerDialogs> = std::sync::OnceLock::new();

#[cfg(windows)]
pub fn install_trigger_dialogs(dialogs: TriggerDialogs) {
    let _ = TRIGGER_DIALOGS.set(dialogs);
}

#[cfg(windows)]
pub(crate) unsafe fn show_trigger(
    owner: windows::Win32::Foundation::HWND,
    value: String,
) -> Option<String> {
    TRIGGER_DIALOGS
        .get()
        .and_then(|d| (d.show_trigger)(owner, value))
}

#[cfg(windows)]
pub(crate) unsafe fn show_local_trigger(
    owner: windows::Win32::Foundation::HWND,
    value: String,
) -> Option<String> {
    TRIGGER_DIALOGS
        .get()
        .and_then(|d| (d.show_local_trigger)(owner, value))
}

#[cfg(windows)]
pub mod composition_relay;

#[cfg(all(test, windows))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
pub(crate) use temp_root::test_temp_root;

#[cfg(all(test, windows))]
mod relay_host_tests;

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
