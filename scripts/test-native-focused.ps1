# Inner-loop library tests only. Let Cargo validate its own fingerprints for each
# run; a new Nextest filter is not a compiler input. Never guess a test EXE by mtime.
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('live', 'surface', 'save', 'capture', 'loom', 'canvas', 'ocr', 'export', 'host',
                 'core', 'media', 'runtime', 'session-store', 'surface-engine', 'relay-loom',
                 'desktop-kit', 'render-surface', 'preferences-ui', 'surface-ui',
                 'relay-ui', 'capture-ui', 'record-ui', 'updater', 'interaction',
                 'prefs-model', 'ocr-scan', 'ocr-formula',
                 'delay-input', 'export-layout', 'beautify', 'surface-layout', 'menu-layout', 'field-input',
                 'capture-model', 'capture-native', 'pin-geometry', 'pin-native', 'pin-edge', 'export-split', 'export-naming',
                 'ui-text', 'session-vectors', 'editor-model', 'annotation-input', 'toolbar-placement',
                 'updater-client', 'long-capture', 'inpaint-core', 'record-model', 'anim-model', 'translation-model',
                 'palette-contrast', 'record-media', 'anim-media', 'record-runtime', 'pin-layers',
                 'session-io', 'settings-doc', 'capture-history', 'clipboard-store',
                 'shader-engine', 'surface-workers', 'relay-protocol',
                 'native-menu-ui', 'desktop-chrome', 'render-surface-gpu', 'preferences-dialog', 'surface-window', 'tile-window',
                 'relay-window', 'capture-selector', 'record-studio',
                 'changed')]
    [string]$Domain,
    [string]$Filter,
    [switch]$Headless,
    [switch]$Timings,
    [switch]$PlanOnly
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not $Domain) { throw 'Choose a -Domain. Use host explicitly only for unscoped host library tests.' }
# Keep a filter one argv entry even under Windows PowerShell's legacy quoting.
if ($PSBoundParameters.ContainsKey('Filter') -and ([string]::IsNullOrWhiteSpace($Filter) -or
    $Filter.Length -gt 8192 -or $Filter -match '[\x00-\x1f"]|^\s*-')) {
    throw 'Expected a single nonempty Nextest filterset without control characters or double quotes.'
}
$lane = Join-Path $PSScriptRoot 'dev\BuildLane.ps1'
if (-not (Test-Path -LiteralPath $lane -PathType Leaf)) { throw 'Missing scripts/dev/BuildLane.ps1.' }
. $lane

function Invoke-OtterFocusedRun([string]$Root, [string[]]$CargoArgs, [switch]$PlanOnly, [switch]$HostTests, [string]$Tier = '') {
    $lease = $null
    try {
        if (-not $PlanOnly) {
            if ($HostTests) { $lease = Enter-OtterBuildLane -HostTests }
            elseif ($Tier) { $lease = Enter-OtterBuildLane -Tier $Tier }
            else { $lease = Enter-OtterBuildLane }
        }
        Assert-OtterLocalTarget $Root 'native/target'
        # Nextest --jobs would override the test thread count, not Cargo jobs.
        $CargoArgs += @('--build-jobs', "$(Get-OtterBuildJobs)")
        $display = foreach ($arg in $CargoArgs) {
            if ($arg -match '^[a-zA-Z0-9_./:=\-]+$') { $arg }
            else { "'" + $arg.Replace("'", "''") + "'" }
        }
        Write-Output "Focused library tests only. From $Root run:"
        Write-Output "cargo $($display -join ' ')"
        if ($PlanOnly) { return }

        Push-Location -LiteralPath $Root
        try {
            $global:LASTEXITCODE = 0
            & cargo @CargoArgs
            if ($global:LASTEXITCODE -ne 0) { throw "Focused Nextest run failed: $global:LASTEXITCODE" }
        } finally { Pop-Location }
    } finally {
        if ($null -ne $lease) { Exit-OtterBuildLane $lease }
    }
}

$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))

$name = $Domain.ToLowerInvariant()
$package = 'otter-native'
$features = $null
. (Join-Path $PSScriptRoot 'dev/FocusedDomains.ps1')
if ($name -eq 'changed' -or $slices.Contains($name)) {
    $keys = if ($name -eq 'changed') { Get-OtterChangedSlices $repo } else { $name }
    $package = @()
    $clauses = foreach ($key in $keys) {
        $owner, $moduleName, $stem = $slices[$key]
        if ($owner -notin $package) { $package += $owner }
        if ($name -eq 'changed') { "(package($owner) & test(/^$moduleName/))" }
        else { "test(/^$moduleName/)" }
    }
    $scope = if ($name -eq 'changed') { '(' + ($clauses -join ' | ') + ')' } else { $clauses }
    $Filter = if ($Filter) { "$scope & ($Filter)" } else { $scope }
} elseif ($name -in 'core', 'media', 'runtime', 'session-store', 'surface-engine', 'relay-loom',
                     'desktop-kit', 'render-surface', 'preferences-ui', 'surface-ui',
                     'relay-ui', 'capture-ui', 'record-ui', 'updater', 'interaction') { $package = "otter-$name" }
elseif ($name -eq 'export') { $features = 'test-capture,test-save' }
elseif ($name -eq 'ocr') {
    # Silent/local OCR fixtures use test-loom; capture history and the silent
    # capture branch additionally require test-capture. Core OCR is -Domain core.
    $features = 'test-capture,test-loom'
} elseif ($name -ne 'host') { $features = "test-$name" }

$profileName = if ($Headless) { 'headless' } else { 'default' }
$arguments = @(
    'nextest', 'run', '--locked', '--offline', '--manifest-path', 'native/Cargo.toml',
    '--config-file', 'native/.config/nextest.toml', '--profile', $profileName,
    '--target-dir', 'native/target'
)
foreach ($owner in $package) { $arguments += @('-p', $owner) }
$arguments += @('--lib', '--no-tests=fail')
if ($features) { $arguments += @('--features', $features) }
if ($Filter) { $arguments += @('-E', $Filter) }
if ($Timings) { $arguments += '--timings' }
$isHost = $package -contains 'otter-native'
$tier = if ($isHost) { 'HeavyHost' }
        elseif (($package -contains 'otter-media') -or ($package -contains 'otter-runtime') -or
                ($package -contains 'otter-session-store') -or ($package -contains 'otter-surface-engine') -or
                ($package -contains 'otter-relay-loom') -or ($package -contains 'otter-desktop-kit') -or
                ($package -contains 'otter-render-surface') -or ($package -contains 'otter-preferences-ui') -or
                ($package -contains 'otter-surface-ui') -or ($package -contains 'otter-relay-ui') -or
                ($package -contains 'otter-capture-ui') -or ($package -contains 'otter-record-ui')) { 'Medium' }
        else { 'Light' }
Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -PlanOnly:$PlanOnly -HostTests:$isHost -Tier $tier
