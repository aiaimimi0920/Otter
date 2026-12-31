# Inner-loop library tests only. Let Cargo validate its own fingerprints for each
# run; a new Nextest filter is not a compiler input. Never guess a test EXE by mtime.
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('live', 'surface', 'save', 'capture', 'loom', 'canvas', 'ocr', 'export', 'host',
                 'core', 'media', 'runtime', 'updater', 'prefs-model', 'ocr-scan', 'beautify', 'surface-layout')]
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

function Invoke-OtterFocusedRun([string]$Root, [string[]]$CargoArgs, [switch]$PlanOnly, [switch]$HostTests) {
    $lease = $null
    try {
        if (-not $PlanOnly) { $lease = Enter-OtterBuildLane -HostTests:$HostTests }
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
# Module paths, not filenames. A library slice must never select its host adapter.
$slices = @{
    'prefs-model' = @('otter-core', 'preferences_model::')
    'ocr-scan' = @('otter-core', 'sensitive_patterns::ocr::')
    'beautify' = @('otter-media', 'export_beautify::')
    'surface-layout' = @('otter-media', 'surface_(native_measure|text|text_node|text_styles|viewport)::')
}
if ($slices.ContainsKey($name)) {
    $package, $moduleName = $slices[$name]
    $scope = "test(/^$moduleName/)"
    $Filter = if ($Filter) { "$scope & ($Filter)" } else { $scope }
} elseif ($name -in 'core', 'media', 'runtime', 'updater') { $package = "otter-$name" }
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
    '--target-dir', 'native/target', '-p', $package, '--lib', '--no-tests=fail'
)
if ($features) { $arguments += @('--features', $features) }
if ($Filter) { $arguments += @('-E', $Filter) }
if ($Timings) { $arguments += '--timings' }
Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -PlanOnly:$PlanOnly -HostTests:($package -eq 'otter-native')
