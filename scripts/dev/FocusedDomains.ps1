# A slice binds an owner, a Nextest module regex and an allowlist of source
# stems. #[path] aliases mean the module regex is NOT derived from filenames.
$slices = [ordered]@{
    'ui-text' = @('otter-ui-text', 'ui_text::', 'ui_text(_(catalog|contract|literals|source_tests|tests))?')
    'prefs-model' = @('otter-core', 'preferences_model::', 'preferences_model')
    'ocr-scan' = @('otter-core', 'sensitive_patterns::ocr::', 'sensitive_patterns_ocr')
    'capture-model' = @('otter-core', 'capture_(selection|boolean_region|drag_gesture|commit_intent|last_region|loupe_layout)::',
        'capture_(selection|boolean_ops|boolean_region(_tests)?|drag_gesture|commit_intent|last_region|loupe_layout)')
    'pin-geometry' = @('otter-core', 'pin_(geometry|settings_geometry)::', 'pin_(geometry|settings_geometry|wheel_geometry)')
    'pin-edge' = @('otter-core', 'pin_edge_hide::', 'pin_edge_hide(_(gesture|tests))?')
    'pin-native' = @('otter-media', 'pin_(edge|wheel)_window::', 'pin_(edge|wheel)_window(_tests)?')
    'export-split' = @('otter-core', 'image_smart_split::', 'image_(smart_split|split_page)')
    'capture-native' = @('otter-media', 'capture_(frozen|windows)::', 'capture_(frozen(_tests)?|selector_input|windows)')
    'ocr-formula' = @('otter-media', 'local_ocr_formula::', 'local_ocr_(formula(_retain)?|fraction|math(_(fraction|glyph|line|parts|recover|regions))?)')
    'export-naming' = @('otter-media', 'file_naming(_settings)?::', 'file_naming(_(allocate(_tests)?|export|sanitize|settings|tests))?')
    'beautify' = @('otter-media', 'export_beautify::', 'export_beautify(_(adaptive_tests|header|style|tests))?')
    'menu-layout' = @('otter-media', 'native_menu_layout::', 'native_menu_(layout|panel_columns|scrollbar)')
    'surface-layout' = @('otter-media', 'surface_(native_measure|text|text_node|text_styles|viewport)::',
        'surface_(native_measure|text(_(families|frame|line_edge|node|overflow|selection|styles|vertical|word(_icu)?))?|viewport)(_tests)?')
    'delay-input' = @('otter-interaction', 'capture_delay_seconds::', 'capture_delay_seconds')
    'toolbar-placement' = @('otter-interaction', 'toolbar_placement::', 'toolbar_placement(_tests)?')
    'export-layout' = @('otter-interaction', '(export_panel|scrollbar_motion)::', 'export_panel|scrollbar_motion')
    'field-input' = @('otter-interaction', '(parameter_number|workspace_chrome_keyboard_model)::', 'parameter_number|workspace_chrome_keyboard_model')
    'annotation-input' = @('otter-runtime', '(annotation_input|freehand|shape_options|tool_profiles|editor::(brush_motion|effect_rect|serial))::',
        'annotation_input(_tests)?|(redaction|highlighter)_ocr_snap|freehand|shape_options|tool_profiles')
    'session-vectors' = @('otter-runtime', 'session_(placement|vector_write|vectors)::',
        'session_(placement(_inverse)?|vectors(_tests)?|vector_(alpha_tests|color|inpaint|path_tests|text|write(_(frame(_tests)?|inpaint|mapping(_tests)?|order|cancel_tests|tests))?))')
    'editor-model' = @('otter-runtime', '(editor|edit_history|editor_strip_vectors)::', 'editor(_[a-z0-9_]+)?|edit_history(_(source|tests))?')
    'updater-client' = @('otter-updater', 'app_updater', 'app_updater(_[a-z0-9_]+)?')
    'long-capture' = @('otter-core', 'long_capture', 'long_capture(_[a-z0-9_]+)?')
    'inpaint-core' = @('otter-core', '(magic_inpaint|ui_simplify)', '(magic_inpaint|ui_simplify)(_[a-z0-9_]+)?')
    'record-model' = @('otter-core', 'record_', 'record_[a-z0-9_]+')
    'anim-model' = @('otter-core', 'anim_', 'anim_[a-z0-9_]+')
    'translation-model' = @('otter-core', 'translation_', 'translation_[a-z0-9_]+')
    'palette-contrast' = @('otter-core', '(palette_oklab|wcag_contrast|color_format|pin_palette_layout)::', '(palette_oklab|wcag_contrast|color_format|pin_palette_layout)(_[a-z0-9_]+)?')
    'record-media' = @('otter-media', 'record_', 'record_[a-z0-9_]+')
    'anim-media' = @('otter-media', 'anim_', 'anim_[a-z0-9_]+')
    'record-runtime' = @('otter-runtime', 'record_', 'record_[a-z0-9_]+')
    'pin-layers' = @('otter-runtime', '(pin_layer|editor_pin_layers|editor_scene)', '(pin_layer|editor_pin_layers|editor_scene)[a-z0-9_]*')
    'session-io' = @('otter-session-store', 'session_', 'session_[a-z0-9_]+')
    'settings-doc' = @('otter-session-store', '(app_settings|settings_|unit_node_settings)', '(app_settings|settings_|unit_node_settings)[a-z0-9_]*')
    'capture-history' = @('otter-session-store', '(capture_history|capture_file)', '(capture_history|capture_file)[a-z0-9_]*')
    'clipboard-store' = @('otter-session-store', '(clipboard_|cache_policy)', '(clipboard_|cache_policy)[a-z0-9_]*')
    'shader-engine' = @('otter-surface-engine', 'shader_', 'shader_[a-z0-9_]+')
    'surface-workers' = @('otter-surface-engine', '(surface_|image_decode|software_dib)', '(surface_|image_decode|software_bitmap)[a-z0-9_]*')
    'relay-protocol' = @('otter-relay-loom', '(live_relay_|loom_|art_|device_|projection_|tile_|surface_|native_barcode|ai_flow_)', '(live_relay_|live_visibility_|loom_|art_|device_|projection_|tile_|surface_|native_barcode|ai_flow_|media_websocket|minified_transition|session_workflow_)[a-z0-9_]*')
    'native-menu-ui' = @('otter-desktop-kit', 'native_menu::', 'native_menu(_[a-z0-9_]+)?')
    'desktop-chrome' = @('otter-desktop-kit', '(buffered_paint|chrome_skin|clipboard_|color_dialog|dialog_controls|export_archive_|file_dialog|modal_|popup_frozen_worker|preview_dib|render_frame|session_end|shell_path|smoke_timing|strip_theme|thumbnail_display|tool_panel_font|unit_id|window_input_event)::', '(buffered_paint|chrome_skin|clipboard_|color_dialog|color_picker_|d2d_dc|dialog_controls|export_archive_|export_dialog_|file_dialog|folder_dialog|modal_|modeless_theme|panel_theme_tests|popup_frozen_worker|preview_dib|render_frame|session_end|shell_path|smoke_timing|strip_theme|thumbnail_display|tool_panel_font|unit_id|window_input_event)[a-z0-9_]*')
    'render-surface-gpu' = @('otter-render-surface', '(composition|render_surface|render_window_visibility|ruler_surface|software_surface)', '(click_through_styles|composition|pin_click_composition|presentation_readback|render_software|render_surface|render_window_visibility|ruler_surface|software_)[a-z0-9_]*')
    'preferences-dialog' = @('otter-preferences-ui', '(preferences_dialog|watermark_detector)::', '(preferences_|watermark_)[a-z0-9_]*')
    'surface-window' = @('otter-surface-ui', '(surface_|tile_surface_isolation_)', '(surface_|tile_surface_isolation_)[a-z0-9_]+')
    'tile-window' = @('otter-surface-ui', 'tile_', 'tile_[a-z0-9_]+')
    'relay-window' = @('otter-relay-ui', '(composition_relay|relay_host_tests)', '(composition_relay|composition_projection_inbox|live_relay_|relay_host_tests|surface_)[a-z0-9_]*')
    'capture-selector' = @('otter-capture-ui', 'capture', 'capture(_[a-z0-9_]+)?')
    'record-studio' = @('otter-record-ui', 'record_entry', '(record_|presentation_input_hud|private_export_process)[a-z0-9_]*')
}

function Get-OtterChangedSlices([string]$Root) {
    Push-Location -LiteralPath $Root
    try {
        $json = & python -B scripts/ci_change_scope.py --local-products
        if ($LASTEXITCODE -ne 0) { throw 'Cannot determine local changes against HEAD.' }
        $paths = ConvertFrom-Json -InputObject $json
    } finally { Pop-Location }
    $selected = @{}
    foreach ($path in $paths) {
        # Only immediate Fluent files in the two embedded directories are build inputs.
        if ($path -ceq 'native/otter-ui-text/build.rs' -or
            $path -cmatch '^native/assets/locales/(en|zh-Hans)/[a-z0-9_-]+\.ftl\z') {
            $selected['ui-text'] = $true
            continue
        }
        $found = $false
        foreach ($key in $slices.Keys) {
            $owner, $modulePattern, $stem = $slices[$key]
            if ($path -cmatch "^native/$owner/src/($stem)\.rs\z") {
                $selected[$key] = $true
                $found = $true
            }
        }
        if (-not $found) {
            throw "No local slice for '$path'. Choose test:focused explicitly or use test:inventory for shared changes."
        }
    }
    if (-not $selected.Count) { throw 'No uncommitted product changes against HEAD.' }
    # Scope each branch to its package before combining; never pass paths to Cargo.
    foreach ($key in $slices.Keys) { if ($selected[$key]) { $key } }
}
