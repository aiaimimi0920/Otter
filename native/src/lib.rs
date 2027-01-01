//! Windows host and session/relay orchestration; re-export lower-level crates to preserve module-path contracts.
pub use otter_core::*;
pub use otter_media::*;
pub use otter_runtime::*;
pub use otter_session_store::{
    app_settings_document, cache_policy, capture_file, capture_history, clipboard_cache,
    clipboard_history, loom_base64, session_append, session_art, session_art_batch,
    session_art_write, session_assets, session_capture, session_capture_original,
    session_coordinates, session_crop, session_crop_write, session_document, session_file_guard,
    session_file_replace, session_file_write, session_library, session_minified,
    session_projection_scope, session_source, session_window, session_window_write, session_write,
    settings_source, settings_update, unit_node_settings,
};
#[cfg(all(test, windows))]
pub use otter_surface_engine::shader_worker;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub use otter_surface_engine::surface_webp_smoke;
#[cfg(windows)]
pub use otter_surface_engine::{
    image_decode, shader_angle, shader_candidate, shader_process, surface_image_paint,
    surface_image_worker_session, surface_javascript_event, surface_javascript_worker,
    surface_native_measure, surface_text,
};
#[cfg(windows)]
pub(crate) use otter_surface_engine::{
    shader_worker_wire, software_dib, surface_javascript_wire, surface_scroll,
};
pub use otter_surface_engine::{
    surface_action_ack, surface_click_event, surface_click_route, surface_confirmation,
    surface_embedded_control, surface_image_worker_host, surface_image_worker_process,
    surface_input_event, surface_live_binding, surface_presentation, surface_svg_worker,
    surface_webp_worker,
};

#[cfg(windows)]
pub(crate) use otter_relay_loom::{
    ai_flow_contract, ai_flow_scene, ai_flow_verify, art_live_trigger, loom_compute,
    loom_image_task, loom_local_connection, loom_locale_runtime, loom_mcp_context_client,
    loom_mcp_context_protocol, loom_remote_connection, surface_control_connection,
    tile_identification, tile_shared, tile_surface_owner, tile_surface_wire,
};
#[cfg(all(test, windows))]
pub(crate) use otter_relay_loom::{
    art_cache_fixture, art_offline_store, projection_joint_input, tile_image, tile_live_packet,
    tile_live_socket, tile_surface_action_dispatch, tile_surface_worker, tile_tests,
};
pub use otter_relay_loom::{
    art_execution_grant, art_issuer_trust, art_local_requests, art_package_cache,
    live_relay_media_endpoint, live_relay_viewer_business, live_relay_viewer_session,
    loom_art_control, loom_art_exchange, loom_discovery, loom_discovery_manifest,
    loom_execution_signal, loom_extension_session, loom_handshake_exchange, loom_locale_protocol,
    loom_media_target, loom_output_leases, loom_pin_interaction_protocol, loom_shortcut_protocol,
    minified_transition, projection_edit, session_workflow_dispatch, session_workflow_exchange,
    surface_activation, surface_convergence, surface_decision_runtime, surface_event_runtime,
    surface_recovery_record, surface_resource_snapshot, surface_result_commit,
    surface_result_ports,
};
#[cfg(windows)]
pub use otter_relay_loom::{
    device_approval, device_authorization_config, device_authorization_lease,
    device_authorization_owner, device_authorization_runtime, device_pairing,
    device_session_client, live_relay_catalog_runtime, live_relay_control_owner,
    live_relay_control_runtime, live_relay_http, live_relay_media_pipeline,
    live_relay_media_socket, live_relay_media_transport, live_relay_media_worker,
    live_relay_source_runtime, live_relay_viewer_runtime, live_visibility_owner, native_barcode,
    projection_account, projection_delivery, projection_delivery_runtime, surface_attach_runtime,
    surface_javascript, surface_lifecycle_owner, surface_lifecycle_runtime,
    surface_recovery_runtime, surface_resource_runtime, tile_runtime,
};
pub(crate) use otter_relay_loom::{
    surface_live_binding_relay, tile_surface_actions, tile_surface_activity, tile_surface_click,
    tile_surface_edit, tile_surface_focus, tile_surface_geometry, tile_surface_hit,
    tile_surface_local, tile_surface_scrollbar, tile_surface_slider, tile_surface_text,
    tile_surface_value,
};
pub use otter_ui_text::ui_text;

#[cfg(windows)]
pub mod app_updater;
#[cfg(windows)]
pub mod capture_dynamic;
#[cfg(windows)]
pub mod capture_job;
#[cfg(windows)]
pub mod cli_client;
#[cfg(windows)]
pub mod desktop;
#[cfg(all(test, windows))]
mod host_relay_tests;
#[cfg(windows)]
pub mod live_job;
pub mod loom_bridge_client;
#[cfg(windows)]
pub(crate) mod loom_watermark_http;
#[cfg(windows)]
pub mod native_menu;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
mod runtime_host_tests;
#[cfg(all(
    test,
    windows,
    any(not(feature = "scoped-tests"), feature = "test-save")
))]
mod session_library_candidate_job_tests;
#[cfg(all(
    test,
    windows,
    any(not(feature = "scoped-tests"), feature = "test-loom")
))]
mod shader_image_runtime_tests;
pub mod surface_batch_decision_runtime;
pub mod surface_event_batch_runtime;
pub mod surface_event_record;
pub mod surface_recovery_store;
#[cfg(all(test, windows))]
#[path = "../tests/support/temp_root.rs"]
mod temp_root;
#[cfg(all(test, windows))]
#[path = "../tests/support/process.rs"]
mod test_process;
#[cfg(all(test, windows))]
pub(crate) use temp_root::test_temp_root;
#[cfg(windows)]
pub(crate) mod win_prelude;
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
