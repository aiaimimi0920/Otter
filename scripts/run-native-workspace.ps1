# Expensive local workspace checks use the same lane as builds and focused runs.
# CI/candidate scripts keep their own toolchains, accounts, and gate commands.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidateSet('Check', 'Inventory', 'Full', 'Batch')][string]$Action,
    [switch]$PlanOnly,
    [switch]$LocalChanges,
    [switch]$LibrariesOnly,
    [ValidateSet('annotation', 'pin', 'pin-settings', 'toolbar', 'locale', 'menu')][string]$Flow,
    [string]$Cases,
    [switch]$Measure
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'dev/BuildLane.ps1')
. (Join-Path $PSScriptRoot 'dev/NativeMeasurement.ps1')
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$cache = if ($Action -eq 'Check') { 'native/target-nightly-check' } else { 'native/target' }

function Invoke-Step([string[]]$CargoArguments) {
    if ($PlanOnly) {
        $display = foreach ($arg in $CargoArguments) {
            if ($arg -match '\s') { "'$arg'" } else { $arg }
        }
        Write-Output "cargo $($display -join ' ')"
        return
    }
    $global:LASTEXITCODE = 0
    $clock = [Diagnostics.Stopwatch]::StartNew()
    & cargo @CargoArguments
    $step = if ($CargoArguments[0] -eq 'nextest') { "nextest $($CargoArguments[1])" }
            elseif ($CargoArguments -contains '--no-run') { 'prepare libraries' }
            elseif ($CargoArguments -contains '--doc') { 'doctests' } else { 'check' }
    Write-Host "Otter $Action (ms): $step=$($clock.ElapsedMilliseconds)"
    if ($global:LASTEXITCODE -ne 0) { throw "Workspace $Action failed: $global:LASTEXITCODE" }
}

# Copy exact rows from Nextest, never concatenate free-form expressions into
# a filter. Keep the expanded command inside the Windows argument limit.
function New-OtterInventorySelection([string]$Value) {
    if ($Value.Length -gt 6000) { throw 'Invalid inventory cases: at most 6000 characters.' }
    $rows = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $owners = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $pattern = '\A(otter-[a-z0-9-]+(?:::(?:integration|bin/[a-z0-9_-]+))?) ([A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)*)\z'
    $terms = foreach ($row in $Value.Split(',')) {
        if ($row -cnotmatch $pattern -or -not $rows.Add($row) -or $rows.Count -gt 64) {
            throw 'Invalid inventory cases: use 1-64 unique comma-separated binary and test rows.'
        }
        [void]$owners.Add($Matches[1])
        "(binary_id(=$($Matches[1])) & test(=$($Matches[2])))"
    }
    return [pscustomobject]@{ Rows = $rows; Owners = $owners; Filter = $terms -join ' | ' }
}

function Get-OtterBatchTargets($Selection) {
    if ($null -eq $Selection) { throw 'Batch requires -Cases or -Flow.' }
    foreach ($owner in $Selection.Owners) {
        if ($owner -cnotin 'otter-native', 'otter-capture-ui', 'otter-core', 'otter-desktop-kit', 'otter-interaction', 'otter-media',
                'otter-preferences-ui', 'otter-record-ui', 'otter-relay-loom', 'otter-relay-ui', 'otter-render-surface',
                'otter-runtime', 'otter-session-store', 'otter-surface-engine', 'otter-surface-ui', 'otter-ui-text', 'otter-updater',
                'otter-live-hover-hook') {
            throw "Batch accepts workspace library tests only: $owner"
        }
    }
    # Preserve the feature graph of inventory preparation for unscoped host
    # tests. A pure library batch must never pull in the host harness.
    if ($Selection.Owners.Contains('otter-native')) { '--workspace' }
    else { foreach ($owner in ($Selection.Owners | Sort-Object)) { '-p'; $owner } }
    '--lib'
}

function Get-OtterLocalFilter {
    $json = & python -B (Join-Path $PSScriptRoot 'ci_test_tier.py') --local-changes
    if ($LASTEXITCODE -ne 0) { throw 'Cannot select local inventory tier.' }
    $tier = $json | ConvertFrom-Json
    if ($tier.filter -isnot [string] -or -not (
        ($tier.tier -ceq 'full' -and $tier.filter -ceq '') -or
        ($tier.tier -ceq 'slim' -and -not [string]::IsNullOrWhiteSpace($tier.filter)))) {
        throw 'Invalid local inventory tier.'
    }
    Write-Host "Local changes vs HEAD: $($tier.tier) ($($tier.reason))"
    return $tier.filter
}

function Invoke-OtterInventory([string[]]$Options, $Selection, [string]$ListFilter) {
    $profileName = if ($Action -eq 'Batch') { 'default' } else { 'ci' }
    $list = @('nextest', 'list', '--locked', '--offline') + $Options + @('--profile', $profileName)
    if ($ListFilter) { $list += @('-E', $ListFilter) }
    if ($null -eq $Selection) { Invoke-Step $list; return }
    if ($PlanOnly) { Invoke-Step $list } else {
        # Inventory checks the whole CI tier; Batch only checks its requested
        # library rows. Neither may substitute a match from another binary.
        $missing = [Collections.Generic.HashSet[string]]::new($Selection.Rows, [StringComparer]::Ordinal)
        Invoke-Step $list | ForEach-Object {
            if ($missing.Remove($_)) { Write-Output "Selected: $_" }
        }
        if ($missing.Count) { throw "Missing exact inventory cases: $($missing -join ', ')" }
    }
    # Same lease, target and features. Cargo checks freshness; do not reuse an
    # old list, guess executable paths or build a second scoped host image.
    Invoke-Step (@('nextest', 'run', '--locked', '--offline') + $Options +
        @('--profile', 'default', '--no-tests=fail', '-E', $Selection.Filter))
}

function Invoke-OtterWorkspaceTests([string[]]$Workspace, [string[]]$Config, $Selection, [string]$ListFilter) {
    # Separate the large lib-test harness from the normal host library linked
    # into EXE/integration targets. One Cargo writer alone can schedule both.
    # Match the workspace features and target so Nextest reuses the harness.
    $prepare = @('test', '--locked')
    if ($Action -eq 'Inventory') { $prepare += '--offline' }
    Invoke-Step ($prepare + $Workspace + @('--lib', '--no-run'))
    if ($Action -eq 'Inventory') {
        Invoke-OtterInventory ($Workspace + $Config) $Selection $ListFilter
        return
    }
    Invoke-Step (@('nextest', 'run', '--locked') + $Workspace + $Config + @('--profile', 'default', '--no-tests=fail'))
    Invoke-Step (@('test', '--doc', '--locked') + $Workspace + @('--', '--test-threads=1'))
}

$selection = $null
if ($LocalChanges -and $Action -ne 'Inventory') { throw '-LocalChanges is only valid for Inventory.' }
if ($LibrariesOnly -and ($Action -ne 'Batch' -or -not $Flow)) {
    throw '-LibrariesOnly requires Batch with a named -Flow.'
}
if ($Flow -and $PSBoundParameters.ContainsKey('Cases')) { throw 'Choose either -Cases or -Flow.' }
if ($Flow -or $PSBoundParameters.ContainsKey('Cases')) {
    if ($Action -notin 'Inventory', 'Batch') { throw '-Cases and -Flow are only valid for Inventory or Batch.' }
    if ($Flow) {
        $file = Join-Path $PSScriptRoot "dev/test-flows/$Flow.txt"
        $Cases = [IO.File]::ReadAllLines($file, [Text.Encoding]::UTF8) -join ','
    }
    $selection = New-OtterInventorySelection $Cases
}
$hostTests = $Action -ne 'Check'
if ($Action -eq 'Batch') {
    $targets = @(Get-OtterBatchTargets $selection)
    if ($LibrariesOnly) {
        # Validate the entire recipe before excluding the host. Never narrow
        # hand-picked -Cases or the inventory needed to prove CI coverage.
        $localRows = @($Cases.Split(',') | Where-Object { -not $_.StartsWith('otter-native ', [StringComparison]::Ordinal) })
        $selection = New-OtterInventorySelection ($localRows -join ',')
        $targets = @(Get-OtterBatchTargets $selection)
        Write-Host "Libraries only: $($localRows.Count) cases; host tests excluded."
    }
    $hostTests = $targets -contains '--workspace'
}
$saved = @($env:CARGO_BUILD_JOBS, $env:CARGO_TARGET_DIR, $env:RUSTFLAGS)
$lease = $null
$pushed = $false
try {
    if (-not $PlanOnly) { $lease = Enter-OtterBuildLane -HostTests:$hostTests }
    Assert-OtterLocalTarget $repo $cache
    Push-Location -LiteralPath $repo
    $pushed = $true
    $env:CARGO_BUILD_JOBS = [string](Get-OtterBuildJobs)
    $env:CARGO_TARGET_DIR = $cache
    $workspace = @('--workspace', '--manifest-path', 'native/Cargo.toml')
    $config = @('--config-file', 'native/.config/nextest.toml')
    if ($PlanOnly) { Write-Output "Jobs: $env:CARGO_BUILD_JOBS; target: $cache" }
    if ($Action -eq 'Check') {
        $env:RUSTFLAGS = '-Z threads=6'
        Invoke-Step (@('+nightly', 'check', '--locked', '--offline') + $workspace + '--lib')
    } elseif ($Action -eq 'Batch') {
        $options = $targets + @('--manifest-path', 'native/Cargo.toml') + $config
        Invoke-OtterInventory $options $selection $selection.Filter
    } else {
        $listFilter = if ($LocalChanges) { Get-OtterLocalFilter } else { '' }
        Invoke-OtterWorkspaceTests $workspace $config $selection $listFilter
    }
} finally {
    try {
        $env:CARGO_BUILD_JOBS, $env:CARGO_TARGET_DIR, $env:RUSTFLAGS = $saved
        if ($pushed) { Pop-Location }
    } finally { if ($null -ne $lease) { Exit-OtterBuildLane $lease } }
}
