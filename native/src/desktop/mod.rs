//! HWND/COM lifetimes stay within this module; test entries register no global shortcuts and read no production data.
mod annotation_bezier;
mod annotation_blur;
mod annotation_dash;
mod annotation_freehand;
mod annotation_inpaint;
mod annotation_linear;
mod annotation_mosaic;
mod annotation_opacity;
mod annotation_paintbrush;
mod annotation_polygons;
mod annotation_rotation;
mod annotation_serial;
mod annotation_shapes;
mod annotation_text;
#[cfg(test)]
pub(crate) use annotation_text::measure as measure_annotation_text;
#[allow(unused_imports)]
pub use annotation_text::measure_flip_metrics;
mod annotations;
mod app_icon;
pub mod tile_terminal;
mod tile_window;
#[cfg(test)]
pub(crate) fn tile_test_window(
    shared: std::sync::Arc<crate::tile_shared::Shared>,
    output: &crate::tile_outputs::TileOutput,
) -> tile_window::Window {
    tile_window::Window::new(shared, output).unwrap()
}
#[cfg(test)]
pub(crate) fn tile_test_pump() {
    tile_terminal::pump().unwrap();
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
mod annotation_redaction_label_tests;
mod application;
mod application_hotkey;
mod art_local_owner;
pub mod art_local_tasks;
mod art_local_window;
mod blur_default;
mod blur_input;
mod blur_numeric;
mod blur_selection;
pub(crate) mod buffered_paint;
mod cache_input;
mod canvas;
mod capability_catalog;
pub mod capability_job;
mod capability_parameter_menu;
mod capability_parameters;
mod capability_selection;
pub mod capture;
mod capture_boolean_mask_delivery;
mod capture_countdown;
mod capture_crop;
mod capture_input;
mod capture_loupe_window;
mod capture_monitors;
mod capture_pixel;
mod capture_protection;
mod capture_region;
use otter_media::capture_selector_input as capture_selection;
mod capture_window_clean;
mod capture_window_meta;
use otter_media::capture_windows;
mod clipboard;
mod clipboard_bitmap;
mod clipboard_dib;
mod clipboard_editable;
mod clipboard_input;
mod clipboard_placement;
mod color_dialog;
pub mod composition;
mod composition_creation;
pub mod composition_d3d12;
#[path = "composition_d3d12_lifetime.rs"]
mod composition_lifetime;
mod composition_present_status;
mod composition_retirement;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
mod composition_software_transition_tests;
mod configuration_stamp;
mod context_menu;
mod copy_job;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod copy_smoke;
mod crop_apply;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod crop_effect_smoke;
mod crop_input;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod crop_smoke;
mod crop_window;
mod desktop_icons;
mod device_authorization_ui;
mod dialog_controls;
pub mod display_composition;
mod display_edit;
mod display_frame;
mod display_snapshot;
mod document_state;
mod document_window;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod document_window_smoke;
mod drag_input;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
mod inpaint_and_ocr_inline_tests;
mod layered_popup_surface;
mod loom_mcp_pointer_prompt;
#[cfg(test)]
mod loom_mcp_push_dialog;
mod loom_mcp_push_entry;
#[cfg(test)]
mod loom_mcp_push_options;
mod modal_message;
mod modal_shell;
mod modal_slider;
mod overlay_board;
mod overlay_board_callout;
mod overlay_board_dock;
mod overlay_board_paint;
mod overlay_board_strip;
mod overlay_board_text;
mod overlay_board_window;
mod pin_ai_spatial;
mod pin_edge_hide;
mod pin_edge_pill;
mod pin_egress_dialog;
mod pin_egress_dialog_controls;
mod pin_egress_dialog_proc;
mod pin_egress_dialog_state;
mod pin_egress_ocr;
mod pin_egress_shortcuts;
mod pin_export_zoom;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
mod pin_layer_panel;
mod pin_palette_card;
mod pin_palette_dock;
mod pin_palette_dock_paint;
mod pin_palette_source;
mod pin_palette_spotlight;
mod pin_palette_worker;
mod pin_pixel_grid_paint;
mod pin_pixel_hover;
mod pin_pixel_view_input;
mod pin_print_device;
mod pin_print_dialog;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
mod pin_print_offscreen_dc_tests;
mod pin_print_options;
mod pin_print_preview_paint;
mod pin_print_raster;
mod pin_print_spooler;
mod pin_print_work;
mod pixel_ruler_hud;
mod popup_frozen_worker;
mod quick_access_actions;
mod quick_access_card;
mod quick_access_dock;
mod quick_access_ear;
mod quick_access_icons;
mod quick_access_input;
mod quick_access_paint;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod quick_access_tests;
mod record_entry;
mod ruler_surface;
mod sop_capture_hud;
mod sop_capture_icons;
mod sop_capture_session;
mod sop_capture_worker;
mod sop_review_export;
mod sop_review_icons;
mod sop_review_window;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod sop_tests;
mod spotlight_blur_input;
mod tray_groups_flyout;
mod tray_groups_flyout_paint;
mod tray_library_flyout;
mod vault_export;
mod watermark_detector;
mod whiteboard_overlay;
use capture_input::thumbnail_display;
mod ai_clipboard_handoff;
mod art_bundled;
mod button_visual_scheme;
pub(crate) mod chrome_skin;
mod drag_batch_prepare;
pub mod drag_prepare;
pub mod drag_preview;
mod drag_stacked_preview;
pub mod drag_transport;
mod edit_extension_toolbar;
mod edit_input;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
mod edit_input_tests;
mod edit_mode;
mod edit_palette;
mod edit_properties;
mod effect_cache;
mod erase_gesture;
mod erase_input;
mod erase_preview;
mod execution_cancel;
mod execution_configuration;
mod execution_settings;
mod execution_start;
mod export;
mod export_image_autosave;
mod export_job;
mod export_naming;
mod extension_catalog;
mod extension_catalog_job;
mod extension_command_bridge;
mod extension_command_effects;
mod extension_command_flow;
mod extension_command_job;
mod extension_command_route;
mod extension_commands;
mod extension_document;
mod extension_input;
mod extension_notices;
mod extension_ocr_input;
mod extension_overlay;
mod extension_shortcuts;
mod extension_structured_input;
mod extension_visuals;
mod file_dialog;
mod file_drop;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod file_drop_smoke;
mod flip_input;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod flip_smoke;
mod frame_style_draw;
mod fullscreen_watch;
mod global_capture;
mod group_lock;
mod group_menu;
mod hit_region;
mod host_lifetime;
mod image;
mod inpaint_job;
mod installed_fonts;
mod link_catalog;
mod link_create;
mod link_menu;
#[path = "live_pin_document.rs"]
mod live_pin_document;
mod live_pin_snapshot;
pub use otter_relay_loom::live_relay_image;
mod local_ocr_inline;
mod local_ocr_job;
pub mod long_capture_source;
pub mod loom_delivery;
pub mod loom_execution_job;
pub mod loom_execution_prepare;
pub mod loom_execution_session;
pub(crate) mod loom_execution_signal;
pub mod loom_execution_tasks;
mod loom_execution_work;
pub mod loom_image_value;
pub mod loom_inline;
pub mod loom_input_job;
mod loom_input_stamp;
pub mod loom_input_tasks;
pub mod loom_output_batch;
mod loom_output_file;
pub mod loom_output_inline;
pub mod loom_output_shared;
pub mod loom_result_state;
mod marquee;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod marquee_smoke;
mod menu_transition;
mod modal_scope;
mod mosaic_cache;
mod multi_select_guides;
mod multi_selection;
mod naming_context;
mod naming_import_job;
mod naming_input;
mod naming_save_job;
mod node_menu;
mod node_settings;
mod numeric_style;
mod opacity_handle;
mod open_image;
mod open_job;
pub(crate) mod otter_cli_dispatch;
pub(crate) mod otter_cli_ipc;
pub(crate) mod paired_watermark;
mod parameter_action;
mod parameter_dialog;
mod parameter_display_value;
mod parameter_file_input;
mod parameter_file_job;
use otter_interaction::parameter_number;
mod parameter_slider;
mod parameter_value;
mod parameter_view;
mod parameter_view_values;
mod paste_input;
mod path_handles;
mod pin_anim_extract;
mod pin_anim_hud_paint;
mod pin_anim_input;
mod pin_anim_player;
mod pin_anim_replay;
pub(crate) mod pin_border_style;
mod pin_click_through;
mod pin_image_wipe;
mod pin_layer_canvas_drag;
mod pin_layer_tree_actions;
mod pin_layer_tree_paint;
mod pin_layer_tree_view;
mod pin_node_inspector_layout;
mod pin_node_inspector_model;
mod pin_node_inspector_paint;
mod pin_node_inspector_view;
mod pin_settings;
use otter_core::pin_settings_geometry;
mod pin_settings_history;
mod pin_shake_input;
#[cfg(test)]
mod pin_test_memory;
mod pin_window;
mod popup_menu;
#[cfg(test)]
mod presentation_readback_test;
mod priority_input;
mod procedure;
mod procedure_shortcut;
mod projection_edit_workspace;
mod property_panel_captions;
mod rasterize;
mod rasterize_input;
mod render_commands;
mod render_frame;
mod render_surface;
mod render_window_visibility;
mod resize_input;
mod rotate_input;
mod rotation_handle;
mod scale_handle;
mod screen_color;
use otter_interaction::scrollbar_motion;
mod selection;
mod selection_hit;
mod sensitive_review;
mod serial_input;
mod session_asset_dialog;
pub mod session_asset_root;
pub mod session_binding;
mod session_blur_resources;
pub mod session_candidate;
mod session_coordinate_dialog;
mod session_end;
pub mod session_image;
pub mod session_image_file;
pub mod session_job;
pub mod session_prepare;
mod session_projection_edit;
mod settings_startup;
pub mod shader_execution_job;
mod shader_fetch_render;
pub mod shader_image;
mod shader_invocation;
mod shader_native_image;
mod shader_native_invocation;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod shader_native_route_tests;
pub mod shader_parameters;
mod shader_payload;
pub mod shader_prepare;
mod shader_recipe_cache;
mod shape_dialog;
mod shortcut_registry;
mod silent_capture_job;
mod silent_capture_toast;
mod silent_ocr_job;
mod silent_quick_save;
mod smoke_timing;
pub mod software_surface;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
mod startup_smoke;
mod sticker_input;
mod sticker_propagation;
mod strip_theme;
mod style_input;
pub mod surface_authorized_window;
pub(crate) mod surface_capabilities;
mod surface_control_color;
mod surface_control_colors;
#[path = "surface_select_font.rs"]
mod surface_control_font;
pub mod surface_edit_control;
mod surface_edit_geometry;
mod surface_edit_messages;
mod surface_edit_mount;
pub mod surface_edit_session;
pub mod surface_host;
mod surface_scroll_input;
mod surface_scroll_repeat;
pub mod surface_select_control;
pub mod surface_slider_control;
pub mod surface_window;
pub mod surface_windows;
mod text_collation;
mod text_font;
mod text_input;
mod text_pin_builder;
mod tool_commands;
mod tool_panel;
mod tool_panel_availability;
mod transform_handle_layout;
mod transform_mode;
mod translation_bake_job;
mod translation_blocks;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod translation_edit_layout_tests;
mod translation_editor_window;
mod translation_export_bake;
mod translation_gesture;
mod translation_hud;
mod translation_inline_edit;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod translation_inline_edit_preserves_ocr_digest_and_persists_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod translation_interaction_tests;
mod translation_layer;
mod translation_layer_paint;
mod translation_menu;
mod translation_overrides;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod translation_peek_and_wysiwyg_export_tests;
mod tray;
mod window_geometry_wake;
mod window_input_event;
mod window_priority;
#[cfg(test)]
pub(crate) mod workspace_window_fixture;

// Keep the namespace inherited via `use super::*` small. Foundation exports
// thousands of names; importing all of them here multiplies rustc's visibility
// work across the desktop tree. Import specialized APIs at their owners.
mod foundation {
    #[cfg(test)]
    pub(super) use windows::Win32::Foundation::WAIT_OBJECT_0;
    pub(super) use windows::Win32::Foundation::{
        GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, E_ABORT, E_ACCESSDENIED, E_FAIL,
        E_HANDLE, E_INVALIDARG, E_OUTOFMEMORY, E_UNEXPECTED, HANDLE, HINSTANCE, HWND, LPARAM,
        LRESULT, POINT, RECT, SIZE, S_OK, WPARAM,
    };
}

use canvas::Canvas;
use foundation::*;
mod startup_entry;
use crate::win_prelude::wm_desktop::*;
use host_lifetime::{Apartment, Window};
use startup_entry::SessionStartup;
pub use startup_entry::{run, run_capture, run_session, Startup};
use std::{
    cell::{Cell, RefCell},
    path::Path,
};
use windows::core::{w, Error, Result};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

mod capture_history_ui;
#[path = "frozen_library_ui.rs"]
mod frozen_library_ui;
#[cfg(test)]
mod modal_bitmap_fixture;
mod preferences_dialog;
#[path = "reference_ui.rs"]
mod reference_ui;
mod window_state;
#[path = "workspace_profile.rs"]
mod workspace_profile;
pub(super) use window_state::State;
