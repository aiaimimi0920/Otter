//! Otter Live Relay, Loom bridge/compute, Art execution, Projection delivery, Device auth, Barcode, and Tile runtimes.
pub(crate) use otter_core::*;
pub(crate) use otter_media::*;
pub(crate) use otter_runtime::*;
pub(crate) use otter_session_store::{
    loom_base64, session_coordinates, session_document, session_file_guard, session_file_replace,
    session_file_write, session_projection_scope, session_source, session_window, session_write,
    settings_source,
};
#[cfg(test)]
pub(crate) use otter_session_store::{session_window_write, settings_update};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use otter_surface_engine::surface_click_route;
#[cfg(windows)]
pub(crate) use otter_surface_engine::{
    image_decode, surface_image_paint, surface_javascript_event, surface_javascript_wire,
    surface_scroll,
};
#[cfg(all(test, windows))]
pub(crate) use otter_surface_engine::{shader_worker, surface_javascript_worker};
pub(crate) use otter_surface_engine::{
    surface_action_ack, surface_click_event, surface_confirmation, surface_input_event,
    surface_live_binding, surface_presentation,
};
#[cfg(test)]
pub(crate) use otter_surface_engine::{
    surface_embedded_control, surface_svg_worker, surface_webp_worker,
};
pub(crate) use otter_ui_text::ui_text;

#[cfg(windows)]
pub mod ai_flow_contract;
#[cfg(windows)]
pub mod ai_flow_grid;
#[cfg(windows)]
pub mod ai_flow_polish;
#[cfg(windows)]
pub mod ai_flow_scene;
#[cfg(windows)]
pub mod ai_flow_semantics_prompt;
#[cfg(all(test, windows))]
mod ai_flow_semantics_tests;
#[cfg(all(test, windows))]
mod ai_flow_tests;
#[cfg(windows)]
pub mod ai_flow_verify;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod art_cache_fixture;
pub mod art_execution_grant;
pub mod art_issuer_trust;
#[cfg(windows)]
pub mod art_live_trigger;
pub mod art_local_requests;
pub mod art_offline_store;
pub mod art_package_cache;
pub mod art_package_content;
#[cfg(windows)]
pub mod device_approval;
#[cfg(windows)]
pub mod device_authorization_config;
#[cfg(windows)]
pub mod device_authorization_lease;
#[cfg(windows)]
pub mod device_authorization_owner;
#[cfg(windows)]
pub mod device_authorization_runtime;
#[cfg(windows)]
pub mod device_pairing;
#[cfg(windows)]
pub mod device_session_client;
#[cfg(windows)]
pub mod live_relay_catalog_runtime;
#[cfg(windows)]
pub mod live_relay_control_owner;
#[cfg(windows)]
pub mod live_relay_control_runtime;
#[cfg(windows)]
pub mod live_relay_http;
#[cfg(windows)]
pub mod live_relay_image;
pub mod live_relay_media_endpoint;
#[cfg(windows)]
pub mod live_relay_media_pipeline;
#[cfg(windows)]
pub mod live_relay_media_socket;
#[cfg(windows)]
pub mod live_relay_media_transport;
#[cfg(windows)]
pub mod live_relay_media_worker;
#[cfg(windows)]
pub mod live_relay_source_runtime;
pub mod live_relay_viewer_business;
#[cfg(windows)]
pub mod live_relay_viewer_runtime;
pub mod live_relay_viewer_session;
#[cfg(windows)]
pub mod live_visibility_owner;
pub mod loom_art_control;
pub mod loom_art_exchange;
pub mod loom_bridge_client;
#[cfg(windows)]
pub mod loom_compute;
pub mod loom_discovery;
pub mod loom_discovery_manifest;
pub use otter_media::loom_execution_signal;
pub mod loom_extension_session;
pub mod loom_handshake_exchange;
#[cfg(windows)]
pub mod loom_image_task;
#[cfg(windows)]
pub mod loom_local_connection;
pub mod loom_locale_protocol;
#[cfg(windows)]
pub mod loom_locale_runtime;
#[cfg(windows)]
pub mod loom_mcp_context_client;
#[cfg(windows)]
pub mod loom_mcp_context_protocol;
pub mod loom_media_target;
pub mod loom_output_leases;
pub mod loom_pin_interaction_protocol;
#[cfg(windows)]
pub mod loom_remote_connection;
pub mod loom_selected_connection;
pub mod loom_shortcut_protocol;
#[cfg(windows)]
pub mod media_websocket;
pub mod minified_transition;
#[cfg(windows)]
pub mod native_barcode;
#[cfg(windows)]
pub mod projection_account;
#[cfg(windows)]
pub mod projection_delivery;
#[cfg(windows)]
pub mod projection_delivery_runtime;
pub mod projection_edit;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod projection_joint_input;
pub mod session_workflow_dispatch;
pub mod session_workflow_exchange;
pub mod surface_activation;
#[cfg(windows)]
pub mod surface_attach_runtime;
#[cfg(windows)]
pub mod surface_control_connection;
pub mod surface_convergence;
#[cfg(test)]
mod surface_convergence_tests;
pub mod surface_decision_runtime;
pub mod surface_event_runtime;
#[cfg(windows)]
pub mod surface_javascript;
#[cfg(windows)]
pub mod surface_lifecycle_owner;
#[cfg(windows)]
pub mod surface_lifecycle_runtime;
pub mod surface_live_binding_relay;
pub mod surface_recovery_record;
#[cfg(windows)]
pub mod surface_recovery_runtime;
#[cfg(windows)]
pub mod surface_resource_runtime;
pub mod surface_resource_snapshot;
pub mod surface_result_commit;
pub mod surface_result_ports;
#[cfg(windows)]
pub mod tile_assets;
#[cfg(windows)]
pub mod tile_identification;
#[cfg(windows)]
pub mod tile_image;
#[cfg(windows)]
pub mod tile_live_packet;
#[cfg(windows)]
pub mod tile_live_queue;
#[cfg(windows)]
pub mod tile_live_socket;
#[cfg(windows)]
pub mod tile_runtime;
#[cfg(windows)]
pub mod tile_shared;
pub mod tile_surface_action_dispatch;
pub mod tile_surface_actions;
pub mod tile_surface_activity;
pub mod tile_surface_click;
pub mod tile_surface_edit;
pub mod tile_surface_edits;
pub mod tile_surface_focus;
pub mod tile_surface_geometry;
pub mod tile_surface_hit;
pub mod tile_surface_local;
#[cfg(windows)]
pub mod tile_surface_owner;
pub mod tile_surface_scrollbar;
pub mod tile_surface_slider;
pub mod tile_surface_text;
pub mod tile_surface_value;
#[cfg(windows)]
pub mod tile_surface_wire;
#[cfg(windows)]
pub mod tile_surface_worker;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod tile_tests;

#[cfg(all(windows, any(test, feature = "test-support")))]
#[allow(dead_code)]
#[path = "../../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
#[allow(dead_code)]
#[path = "../../tests/support/process.rs"]
mod test_process;
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use temp_root::test_temp_root;

#[cfg(all(test, windows))]
mod runtime_worker_entries {
    #[test]
    #[ignore = "Only launched with inherited restricted worker handles"]
    fn browser_scroll_worker_entry() {
        crate::live_browser_scroll::process::run_inherited().unwrap();
    }
    #[test]
    #[ignore = "private UIA worker entry, only owned bounded parent invokes"]
    fn uia_observation_worker_entry() {
        std::process::exit(
            if crate::live_source_uia::process::run_inherited().is_ok() {
                0
            } else {
                1
            },
        );
    }
    #[test]
    #[ignore = "private HLSL child entry; invoked by bounded parent"]
    fn hlsl_worker_entry() {
        std::process::exit(if crate::shader_hlsl::process::run_inherited().is_ok() {
            0
        } else {
            1
        });
    }
    #[test]
    #[ignore = "private HLSL warm session child entry; invoked by bounded parent"]
    fn hlsl_session_worker_entry() {
        std::process::exit(if crate::shader_hlsl::session::run_inherited().is_ok() {
            0
        } else {
            1
        });
    }
    #[test]
    #[ignore = "private helper launched only by recovery Client fixtures"]
    fn recovery_client_fixture_entry() {
        crate::live_recovery_client::run_fixture_child();
    }
}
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
