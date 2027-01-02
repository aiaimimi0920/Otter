# No build, real mutex acquisition, or writes. Exercise the normal script entry
# for plans and pass its exact args to the runner with local queue/Cargo stubs.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$entry = Join-Path $PSScriptRoot '..\test-native-focused.ps1'
function Get-Process { }
function Get-CimInstance { [pscustomobject]@{ FreePhysicalMemory = 8MB } }
function cargo { throw 'A plan must not invoke Cargo.' }
function Assert-Rejected([scriptblock]$Action, [string]$Pattern) {
    try { & $Action | Out-Null } catch {
        if ($_.Exception.Message -notmatch $Pattern) { throw }
        return
    }
    throw "Expected failure matching: $Pattern"
}

$prefix = 'cargo nextest run --locked --offline --manifest-path native/Cargo.toml ' +
    '--config-file native/.config/nextest.toml --profile default --target-dir native/target -p '
foreach ($kind in 'live', 'surface', 'save', 'capture', 'loom', 'canvas') {
    $expected = $prefix + "otter-native --lib --no-tests=fail --features test-$kind --build-jobs 6"
    $plan = (& $entry -Domain $kind -PlanOnly)[1]
    if ($plan -cne $expected) { throw "Wrong scoped plan for ${kind}: $plan" }
}
foreach ($kind in 'core', 'media', 'runtime', 'session-store', 'surface-engine', 'relay-loom',
                  'desktop-kit', 'render-surface', 'preferences-ui', 'surface-ui',
                  'relay-ui', 'capture-ui', 'record-ui', 'updater', 'interaction', 'host') {
    $owner = if ($kind -eq 'host') { 'otter-native' } else { "otter-$kind" }
    $expected = $prefix + "$owner --lib --no-tests=fail --build-jobs 6"
    $plan = (& $entry -Domain $kind -PlanOnly)[1]
    if ($plan -cne $expected) { throw "Wrong package plan for ${kind}: $plan" }
}
$plan = (& $entry -Domain export -PlanOnly)[1]
$expected = $prefix + "otter-native --lib --no-tests=fail --features 'test-capture,test-save' --build-jobs 6"
if ($plan -cne $expected) { throw "Wrong export plan: $plan" }
# Named slices select a library even if the nearest host workflow uses other features.
foreach ($case in @(
    @{ name = 'ui-text'; owner = 'ui-text'; root = 'ui_text::' },
    @{ name = 'prefs-model'; owner = 'core'; root = 'preferences_model::' },
    @{ name = 'ocr-scan'; owner = 'core'; root = 'sensitive_patterns::ocr::' },
    @{ name = 'ocr-formula'; owner = 'media'; root = 'local_ocr_formula::' },
    @{ name = 'delay-input'; owner = 'interaction'; root = 'capture_delay_seconds::' },
    @{ name = 'export-layout'; owner = 'interaction'; root = '(export_panel|scrollbar_motion)::' },
    @{ name = 'beautify'; owner = 'media'; root = 'export_beautify::' },
    @{ name = 'menu-layout'; owner = 'media'; root = 'native_menu_layout::' },
    @{ name = 'field-input'; owner = 'interaction'; root = '(parameter_number|workspace_chrome_keyboard_model)::' },
    @{ name = 'capture-model'; owner = 'core'; root = 'capture_(selection|boolean_region|drag_gesture|commit_intent|last_region|loupe_layout)::' },
    @{ name = 'capture-native'; owner = 'media'; root = 'capture_(frozen|windows)::' },
    @{ name = 'pin-geometry'; owner = 'core'; root = 'pin_(geometry|settings_geometry)::' },
    @{ name = 'pin-edge'; owner = 'core'; root = 'pin_edge_hide::' },
    @{ name = 'pin-native'; owner = 'media'; root = 'pin_(edge|wheel)_window::' },
    @{ name = 'export-split'; owner = 'core'; root = 'image_smart_split::' },
    @{ name = 'export-naming'; owner = 'media'; root = 'file_naming(_settings)?::' },
    @{ name = 'toolbar-placement'; owner = 'interaction'; root = 'toolbar_placement::' },
    @{ name = 'session-vectors'; owner = 'runtime'; root = 'session_(placement|vector_write|vectors)::' },
    @{ name = 'editor-model'; owner = 'runtime'; root = '(editor|edit_history|editor_strip_vectors)::' },
    @{ name = 'annotation-input'; owner = 'runtime'; root = '(annotation_input|freehand|shape_options|tool_profiles|editor::(brush_motion|effect_rect|serial))::' },
    @{ name = 'surface-layout'; owner = 'media'; root = 'surface_(native_measure|text|text_node|text_styles|viewport)::' },
    @{ name = 'updater-client'; owner = 'updater'; root = 'app_updater' },
    @{ name = 'long-capture'; owner = 'core'; root = 'long_capture' },
    @{ name = 'record-model'; owner = 'core'; root = 'record_' },
    @{ name = 'pin-layers'; owner = 'runtime'; root = '(pin_layer|editor::(layered|scene_tree|pin_history)::)' },
    @{ name = 'session-io'; owner = 'session-store'; root = 'session_' },
    @{ name = 'shader-engine'; owner = 'surface-engine'; root = 'shader_' },
    @{ name = 'relay-protocol'; owner = 'relay-loom'; root = '(live_relay_|live_visibility_|loom_|art_|device_|projection_|tile_|surface_|native_barcode|ai_flow_|media_websocket|minified_transition|session_workflow_)' },
    @{ name = 'native-menu-ui'; owner = 'desktop-kit'; root = 'native_menu::' },
    @{ name = 'preferences-dialog'; owner = 'preferences-ui'; root = '(preferences_dialog|watermark_detector)::' },
    @{ name = 'surface-window'; owner = 'surface-ui'; root = '(surface_|tile_surface_isolation_)' },
    @{ name = 'tile-window'; owner = 'surface-ui'; root = '(tile_|surface_relay_tests::tile_host::)' },
    @{ name = 'relay-window'; owner = 'relay-ui'; root = '(composition_relay|relay_host_tests)' },
    @{ name = 'capture-selector'; owner = 'capture-ui'; root = 'capture' },
    @{ name = 'record-studio'; owner = 'record-ui'; root = 'record_entry' }
)) {
    $base = $prefix + "otter-$($case.owner) --lib --no-tests=fail -E '"
    $scope = "test(/^$($case.root)/)"
    $plan = (& $entry -Domain $case.name -PlanOnly)[1]
    if ($plan -cne ($base + $scope + "' --build-jobs 6")) { throw "Wrong library slice: $plan" }
    $query = 'test(one) | test(two)'
    $plan = (& $entry -Domain $case.name -Filter $query -PlanOnly)[1]
    if ($plan -cne ($base + "$scope & ($query)' --build-jobs 6")) { throw "Lost slice: $plan" }
}
# Stub only the Git query. The actual entry must deduplicate owners and slices,
# preserve different Rust paths, and reject the WHOLE plan on unknown impact.
function python {
    if (($args -join ' ') -cne '-B scripts/ci_change_scope.py --local-products') { throw 'Wrong Git query' }
    $global:LASTEXITCODE = $gitResult
    return $delta
}
$gitResult = 0
# An unrelated match in the same crate must not mask a missed module alias.
foreach ($row in @(
    'desktop-kit clipboard_text clipboard_text::tests::cached_full_text_is_not_truncated_at_selection_or_extension_command_limits',
    'desktop-kit modal_aa modal_shell::aa::square_outline_keeps_edges_and_preserves_the_center',
    'runtime record_capture_stream capture_wgc::recording::stream::tests::persistent_recording_driver_opens_once_drains_bursts_reuses_static_and_fails_closed',
    'relay-loom live_visibility_owner live_visibility_owner::tests::shared_source_uses_one_registration_and_last_session_restores_and_reaps',
    'relay-loom session_workflow_exchange session_workflow_exchange::tests::terminal_reply_already_read_is_not_erased_by_cancellation',
    'relay-loom minified_transition minified_transition::tests::dragged_target_and_unsaved_fallback_keep_distinct_persistence',
    'surface-ui tile_http_tests surface_relay_tests::tile_host::tile::exact_https_routes_device_nonce_and_image_digest_are_preserved'
)) {
    $owner, $stem, $test = $row.Split(' ')
    $delta = ConvertTo-Json -Compress -InputObject @("native/otter-$owner/src/$stem.rs")
    $plan = (& $entry -Domain changed -PlanOnly)[1]
    if ($plan -cnotmatch "package\(otter-$owner\) & test\(/(.*?)/\)" -or $test -cnotmatch $Matches[1]) {
        throw "Missed $test in $plan"
    }
}
$delta = '["native/otter-media/src/native_menu_layout.rs","native/otter-media/src/native_menu_panel_columns.rs","native/otter-media/src/native_menu_scrollbar.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
if ($plan -cne ($prefix + "otter-media --lib --no-tests=fail -E '((package(otter-media) & test(/^native_menu_layout::/)))' --build-jobs 6")) {
    throw "Menu geometry must share one media harness: $plan"
}
$delta = ConvertTo-Json -Compress -InputObject @(
    'native/assets/locales/en/menus.ftl', 'native/assets/locales/zh-Hans/workspace-menus.ftl',
    'native/otter-ui-text/build.rs', 'native/otter-ui-text/src/ui_text.rs',
    'native/otter-ui-text/src/ui_text_catalog.rs', 'native/otter-ui-text/src/ui_text_contract.rs',
    'native/otter-ui-text/src/ui_text_literals.rs', 'native/otter-ui-text/src/ui_text_source_tests.rs',
    'native/otter-ui-text/src/ui_text_tests.rs'
)
$plan = (& $entry -Domain changed -PlanOnly)[1]
if ($plan -cne ($prefix + "otter-ui-text --lib --no-tests=fail -E '((package(otter-ui-text) & test(/^ui_text::/)))' --build-jobs 6")) {
    throw "Locale resources and catalog code must use one library harness: $plan"
}
$delta = '["native/otter-interaction/src/toolbar_placement.rs","native/otter-interaction/src/toolbar_placement_tests.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
if ($plan -cne ($prefix + "otter-interaction --lib --no-tests=fail -E '((package(otter-interaction) & test(/^toolbar_placement::/)))' --build-jobs 6")) {
    throw "Toolbar edits must use one dependency-free library slice: $plan"
}
$delta = ConvertTo-Json -Compress -InputObject @(
    'placement', 'placement_inverse', 'vectors', 'vectors_tests', 'vector_color', 'vector_inpaint', 'vector_text',
    'vector_alpha_tests', 'vector_path_tests', 'vector_write', 'vector_write_cancel_tests', 'vector_write_frame',
    'vector_write_frame_tests', 'vector_write_inpaint', 'vector_write_mapping', 'vector_write_mapping_tests',
    'vector_write_order', 'vector_write_tests' | ForEach-Object { "native/otter-runtime/src/session_$_.rs" }
)
$plan = (& $entry -Domain changed -PlanOnly)[1]
$scope = '((package(otter-runtime) & test(/^session_(placement|vector_write|vectors)::/)))'
if ($plan -cne ($prefix + "otter-runtime --lib --no-tests=fail -E '$scope' --build-jobs 6")) {
    throw "Session import, export and geometry must share a single runtime harness: $plan"
}
$delta = '["native/otter-core/src/capture_boolean_ops.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
if ($plan -notlike '*-p otter-core --lib*package(otter-core)*capture_(selection|boolean_region|*') {
    throw "Lost single-file alias: $plan"
}
$delta = '["native/otter-media/src/capture_selector_input.rs","native/otter-media/src/capture_frozen_tests.rs","native/otter-media/src/capture_windows.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
if ($plan -cne ($prefix + "otter-media --lib --no-tests=fail -E '((package(otter-media) & test(/^capture_(frozen|windows)::/)))' --build-jobs 6")) {
    throw "Wrong capture input selection: $plan"
}
$delta = '["native/otter-core/src/pin_edge_hide_gesture.rs","native/otter-media/src/pin_edge_window.rs","native/otter-media/src/pin_wheel_window_tests.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
$union = '((package(otter-core) & test(/^pin_edge_hide::/)) | (package(otter-media) & test(/^pin_(edge|wheel)_window::/)))'
if ($plan -cne ($prefix + "otter-core -p otter-media --lib --no-tests=fail -E '$union' --build-jobs 6")) {
    throw "Wrong pin controller selection: $plan"
}
$delta = '["native/otter-runtime/src/annotation_input.rs","native/otter-runtime/src/annotation_input_tests.rs","native/otter-runtime/src/redaction_ocr_snap.rs","native/otter-runtime/src/highlighter_ocr_snap.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
$scope = '((package(otter-runtime) & test(/^(annotation_input|freehand|shape_options|tool_profiles|editor::(brush_motion|effect_rect|serial))::/)))'
if ($plan -cne ($prefix + "otter-runtime --lib --no-tests=fail -E '$scope' --build-jobs 6")) {
    throw "Wrong annotation controller selection: $plan"
}
$delta = '["native/otter-media/src/file_naming_export.rs","native/otter-core/src/image_split_page.rs","native/otter-core/src/image_smart_split.rs","native/otter-core/src/pin_wheel_geometry.rs"]'
$plan = (& $entry -Domain changed -Filter 'test(one) | test(two)' -PlanOnly)[1]
$union = '((package(otter-core) & test(/^pin_(geometry|settings_geometry)::/)) | ' +
    '(package(otter-core) & test(/^image_smart_split::/)) | (package(otter-media) & test(/^file_naming(_settings)?::/)))'
$expected = $prefix + "otter-core -p otter-media --lib --no-tests=fail -E '$union & (test(one) | test(two))' --build-jobs 6"
if ($plan -cne $expected) { throw "Wrong change selection: $plan" }
$delta = '["native/otter-updater/src/app_updater_http.rs","native/otter-core/src/long_capture_session.rs"]'
$plan = (& $entry -Domain changed -PlanOnly)[1]
$union = '((package(otter-updater) & test(/^app_updater/)) | (package(otter-core) & test(/^long_capture/)))'
if ($plan -cne ($prefix + "otter-updater -p otter-core --lib --no-tests=fail -E '$union' --build-jobs 6")) {
    throw "Wrong updater/long-capture selection: $plan"
}
foreach ($other in 'native/otter-core/src/lib.rs', 'native/src/desktop/export_split.rs', 'native/Cargo.toml',
         'native/src/native_menu_cascade_geometry.rs', 'native/otter-media/src/native_menu_panel.rs',
         'native/assets/locales/fr/menus.ftl', 'native/assets/locales/en/other/menus.ftl',
         'native/assets/locales/zh-Hans/menus.ftl.extra', 'native/otter-ui-text/src/lib.rs',
         'native/otter-runtime/src/session_parameters.rs', 'native/otter-runtime/src/session_vector_write_new.rs',
         'native/otter-media/src/image_split_page.rs', 'native/otter-core/src/image_split_page.rs.extra') {
    $delta = ConvertTo-Json -Compress -InputObject @('native/otter-core/src/image_split_page.rs', $other)
    Assert-Rejected { & $entry -Domain changed -PlanOnly } 'No local slice'
}
$delta = '[]'
Assert-Rejected { & $entry -Domain changed -PlanOnly } 'No uncommitted'
$gitResult = 1
Assert-Rejected { & $entry -Domain changed -PlanOnly } 'Cannot determine'
$global:LASTEXITCODE = 0
Assert-Rejected { & $entry -PlanOnly } 'Choose a -Domain'
Assert-Rejected { & $entry -Domain bogus -PlanOnly } 'Domain'
foreach ($bad in '', ' ', '--ignore-default-filter', 'test(a)" --no-tests=pass', "test(a)`n--profile ci") {
    Assert-Rejected { & $entry -Domain live -Filter $bad -PlanOnly } 'filterset'
}
$query = "test(silent_ocr) | test(/capture_history'case/)"
$plan = (& $entry -Domain OCR -Filter $query -Headless -Timings -PlanOnly)[1]
$expected = $prefix.Replace('profile default', 'profile headless') +
    "otter-native --lib --no-tests=fail --features 'test-capture,test-loom' " +
    "-E 'test(silent_ocr) | test(/capture_history''case/)' --timings --build-jobs 6"
if ($plan -cne $expected) { throw "Wrong OCR plan: $plan" }

. $entry -Domain ocr -Filter $query -Headless -Timings -PlanOnly | Out-Null
$script:events = [Collections.Generic.List[string]]::new()
function Enter-OtterBuildLane([switch]$HostTests, [string]$Tier = '') {
    $script:events.Add('enter')
    $script:hostReservation = $HostTests.IsPresent
    $script:tierReservation = $Tier
    return 'fixture'
}
function Get-OtterBuildJobs { $script:events.Add('jobs'); return 3 }
function Exit-OtterBuildLane([string]$Lease) {
    if ($Lease -ne 'fixture') { throw 'Wrong build lease' }
    $script:events.Add('exit')
}
function cargo {
    $script:events.Add('cargo')
    if ((Get-Location).Path -ne $repo) { throw 'Wrong directory' }
    $script:argv = @($args)
    $global:LASTEXITCODE = $script:result
}
Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -PlanOnly | Out-Null
if (($script:events -join ',') -ne 'jobs') { throw 'Plan took a lease or ran Cargo' }
$previousExitCode = Get-Variable LASTEXITCODE -Scope Global -ValueOnly -ErrorAction SilentlyContinue
Push-Location -LiteralPath $PSScriptRoot
try {
    foreach ($script:result in 4, 0) {
        $script:events.Clear()
        $run = { Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -HostTests }
        if ($script:result) { Assert-Rejected $run 'Focused Nextest run failed: 4' }
        else { & $run | Out-Null }
        if (($script:events -join ',') -ne 'enter,jobs,cargo,exit') { throw 'Broken build lease lifecycle' }
        if (-not $script:hostReservation) { throw 'Host admission was not requested' }
        if ((Get-Location).Path -ne $PSScriptRoot) { throw 'Caller location not restored' }
        if (($script:argv -join "`n") -cne (($arguments + @('--build-jobs', '3')) -join "`n")) {
            throw 'Argument splitting or stale build pressure check'
        }
        $index = [array]::IndexOf($script:argv, '-E')
        if ($index -lt 0 -or $script:argv[$index + 1] -cne $query) { throw 'Filter not preserved as one argument' }
    }
    Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -Tier Light | Out-Null
    if ($script:hostReservation -or $script:tierReservation -ne 'Light') { throw 'Light library run did not forward Light tier' }
    Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments | Out-Null
    if ($script:hostReservation) { throw 'Default library run reserved host memory' }
} finally {
    Pop-Location
    $global:LASTEXITCODE = $previousExitCode
}
Write-Output 'NATIVE_FOCUSED_TESTS_OK'
