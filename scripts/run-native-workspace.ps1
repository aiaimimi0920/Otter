# Expensive local workspace checks use the same lane as builds and focused runs.
# CI/candidate scripts keep their own toolchains, accounts, and gate commands.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidateSet('Check', 'Inventory', 'Full')][string]$Action,
    [switch]$PlanOnly,
    [string]$Cases
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'dev/BuildLane.ps1')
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
    & cargo @CargoArguments
    if ($global:LASTEXITCODE -ne 0) { throw "Workspace $Action failed: $global:LASTEXITCODE" }
}

# Copy exact rows from Nextest, never concatenate free-form expressions into
# a filter. Keep the expanded command inside the Windows argument limit.
function New-OtterInventorySelection([string]$Value) {
    if ($Value.Length -gt 6000) { throw 'Invalid inventory cases: at most 6000 characters.' }
    $rows = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $pattern = '\A(otter-[a-z0-9-]+(?:::(?:integration|bin/[a-z0-9_-]+))?) ([A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)*)\z'
    $terms = foreach ($row in $Value.Split(',')) {
        if ($row -cnotmatch $pattern -or -not $rows.Add($row) -or $rows.Count -gt 64) {
            throw 'Invalid inventory cases: use 1-64 unique comma-separated binary and test rows.'
        }
        "(binary_id(=$($Matches[1])) & test(=$($Matches[2])))"
    }
    return [pscustomobject]@{ Rows = $rows; Filter = $terms -join ' | ' }
}

function Invoke-OtterInventory([string[]]$Options, $Selection) {
    $list = @('nextest', 'list', '--locked', '--offline') + $Options + @('--profile', 'ci')
    if ($null -eq $Selection) { Invoke-Step $list; return }
    if ($PlanOnly) { Invoke-Step $list } else {
        # Stream the *unfiltered* CI list. One matching case must not mask a
        # misspelling, an ignored test, or a case belonging to a different binary.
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

function Invoke-OtterWorkspaceTests([string[]]$Workspace, [string[]]$Config, $Selection) {
    # Separate the large lib-test harness from the normal host library linked
    # into EXE/integration targets. One Cargo writer alone can schedule both.
    # Match the workspace features and target so Nextest reuses the harness.
    $prepare = @('test', '--locked')
    if ($Action -eq 'Inventory') { $prepare += '--offline' }
    Invoke-Step ($prepare + $Workspace + @('--lib', '--no-run'))
    if ($Action -eq 'Inventory') {
        Invoke-OtterInventory ($Workspace + $Config) $Selection
        return
    }
    Invoke-Step (@('nextest', 'run', '--locked') + $Workspace + $Config + @('--profile', 'default', '--no-tests=fail'))
    Invoke-Step (@('test', '--doc', '--locked') + $Workspace + @('--', '--test-threads=1'))
}

$selection = $null
if ($PSBoundParameters.ContainsKey('Cases')) {
    if ($Action -ne 'Inventory') { throw '-Cases is only valid for Inventory.' }
    $selection = New-OtterInventorySelection $Cases
}
$saved = @($env:CARGO_BUILD_JOBS, $env:CARGO_TARGET_DIR, $env:RUSTFLAGS)
$lease = $null
$pushed = $false
try {
    if (-not $PlanOnly) { $lease = Enter-OtterBuildLane -HostTests:($Action -ne 'Check') }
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
    } else {
        Invoke-OtterWorkspaceTests $workspace $config $selection
    }
} finally {
    try {
        $env:CARGO_BUILD_JOBS, $env:CARGO_TARGET_DIR, $env:RUSTFLAGS = $saved
        if ($pushed) { Pop-Location }
    } finally { if ($null -ne $lease) { Exit-OtterBuildLane $lease } }
}
