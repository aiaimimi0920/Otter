//! Otter Windows Surface windows, embedded native controls, Tile windows/terminal, and Surface batch/recovery runtimes.
#![allow(unused_imports)]

pub(crate) use otter_core::*;
pub(crate) use otter_media::*;
pub(crate) use otter_relay_loom::{
    ai_flow_contract, ai_flow_scene, ai_flow_verify, art_execution_grant, art_issuer_trust,
    art_live_trigger, art_local_requests, art_package_cache, device_approval,
    device_authorization_config, device_authorization_lease, device_authorization_owner,
    device_authorization_runtime, device_pairing, device_session_client,
    live_relay_catalog_runtime, live_relay_control_owner, live_relay_control_runtime,
    live_relay_http, live_relay_image, live_relay_media_endpoint, live_relay_media_pipeline,
    live_relay_media_socket, live_relay_media_transport, live_relay_media_worker,
    live_relay_source_runtime, live_relay_viewer_business, live_relay_viewer_runtime,
    live_relay_viewer_session, live_visibility_owner, loom_art_control, loom_art_exchange,
    loom_compute, loom_discovery, loom_discovery_manifest, loom_execution_signal,
    loom_extension_session, loom_handshake_exchange, loom_image_task, loom_local_connection,
    loom_locale_protocol, loom_locale_runtime, loom_mcp_context_client, loom_mcp_context_protocol,
    loom_media_target, loom_output_leases, loom_pin_interaction_protocol, loom_remote_connection,
    loom_shortcut_protocol, minified_transition, native_barcode, projection_account,
    projection_delivery, projection_delivery_runtime, projection_edit, session_workflow_dispatch,
    session_workflow_exchange, surface_activation, surface_attach_runtime,
    surface_control_connection, surface_convergence, surface_decision_runtime,
    surface_event_runtime, surface_javascript, surface_lifecycle_owner, surface_lifecycle_runtime,
    surface_live_binding_relay, surface_recovery_record, surface_recovery_runtime,
    surface_resource_runtime, surface_resource_snapshot, surface_result_commit,
    surface_result_ports, tile_identification, tile_runtime, tile_shared, tile_surface_actions,
    tile_surface_activity, tile_surface_click, tile_surface_edit, tile_surface_focus,
    tile_surface_geometry, tile_surface_hit, tile_surface_local, tile_surface_owner,
    tile_surface_scrollbar, tile_surface_slider, tile_surface_text, tile_surface_value,
    tile_surface_wire,
};
#[cfg(all(test, windows))]
pub(crate) use otter_relay_loom::{
    art_cache_fixture, art_offline_store, projection_joint_input, tile_image, tile_live_packet,
    tile_live_socket, tile_surface_action_dispatch, tile_surface_worker, tile_tests,
};
pub(crate) use otter_runtime::*;
pub(crate) use otter_session_store::{
    app_settings_document, session_coordinates, session_document, session_file_guard,
    session_file_replace, session_file_write, session_projection_scope, session_source,
    session_window, session_write, settings_source,
};
#[cfg(all(test, windows))]
pub(crate) use otter_surface_engine::shader_worker;
#[cfg(windows)]
pub(crate) use otter_surface_engine::{
    image_decode, shader_angle, shader_candidate, shader_process, shader_worker_wire, software_dib,
    surface_action_ack, surface_click_event, surface_click_route, surface_confirmation,
    surface_embedded_control, surface_image_paint, surface_image_worker_host,
    surface_image_worker_process, surface_image_worker_session, surface_input_event,
    surface_javascript_event, surface_javascript_wire, surface_javascript_worker,
    surface_live_binding, surface_native_measure, surface_presentation, surface_scroll,
    surface_svg_worker, surface_text, surface_webp_worker,
};
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub(crate) use otter_desktop_kit::{
    chrome_skin, dialog_controls, foundation,
    host_apartment::{Apartment, Window},
    modal_message, modal_shell, native_menu, session_end, strip_theme, tool_panel_font,
    win_prelude,
};
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use otter_desktop_kit::{
    modal_bitmap_fixture, private_desktop as workspace_window_fixture,
};
#[cfg(windows)]
pub(crate) use otter_render_surface::{composition, composition_d3d12, render_surface};

#[cfg(windows)]
pub mod surface_authorized_window;
#[cfg(windows)]
pub mod surface_batch_decision_runtime;
#[cfg(windows)]
pub mod surface_capabilities;
#[cfg(windows)]
pub mod surface_control_color;
#[cfg(windows)]
pub mod surface_control_colors;
#[cfg(windows)]
#[path = "surface_select_font.rs"]
pub mod surface_control_font;
#[cfg(windows)]
pub mod surface_edit_control;
#[cfg(windows)]
pub mod surface_edit_geometry;
#[cfg(windows)]
pub mod surface_edit_messages;
#[cfg(windows)]
pub mod surface_edit_mount;
#[cfg(windows)]
pub mod surface_edit_session;
#[cfg(windows)]
pub mod surface_event_batch_runtime;
#[cfg(windows)]
pub mod surface_event_record;
#[cfg(windows)]
pub mod surface_host;
#[cfg(windows)]
pub mod surface_recovery_store;
#[cfg(windows)]
pub mod surface_scroll_input;
#[cfg(windows)]
pub mod surface_scroll_repeat;
#[cfg(windows)]
pub mod surface_select_control;
#[cfg(windows)]
pub mod surface_slider_control;
#[cfg(windows)]
pub mod surface_window;
#[cfg(windows)]
pub mod surface_windows;
#[cfg(windows)]
pub mod tile_terminal;
#[cfg(windows)]
pub mod tile_window;

#[cfg(all(windows, any(test, feature = "test-support")))]
pub fn tile_test_window(
    shared: std::sync::Arc<otter_relay_loom::tile_shared::Shared>,
    output: &otter_runtime::tile_outputs::TileOutput,
) -> tile_window::Window {
    tile_window::Window::new(shared, output).unwrap()
}

#[cfg(all(windows, any(test, feature = "test-support")))]
pub fn tile_test_pump() {
    tile_terminal::pump().unwrap();
}

#[cfg(all(test, windows))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
pub(crate) use temp_root::test_temp_root;

#[cfg(all(test, windows))]
mod surface_relay_tests;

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
