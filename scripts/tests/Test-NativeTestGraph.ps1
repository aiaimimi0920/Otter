# Compare the resolved test graphs, not just manifest text. A changed windows
# dependency overwrites the hover-hook's unversioned rlib in debug/deps and can
# invalidate both host targets. This probe reads the lock only; it never builds.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function Get-HookGraph([string]$Owner) {
    # Include actual transitive features (notably the Windows derive macros),
    # not unrelated packages or the manifest versions alone. Expand (*) aliases
    # so an earlier path to the binding cannot hide a dependency change.
    $tree = & cargo tree --locked --offline --manifest-path native/Cargo.toml -p $Owner -e normal,dev --prefix depth --no-dedupe --format '{p}|{f}'
    if ($LASTEXITCODE -ne 0) { throw "Failed to resolve $Owner test graph" }
    $inside = $false
    $graph = foreach ($line in $tree) {
        if ($line -cmatch '^1otter-live-hover-hook v') { $inside = $true; continue }
        if (-not $inside) { continue }
        if ($line -cmatch '^[01]\D') { break }
        $line
    }
    if (-not ($graph -cmatch '^2windows v')) { throw "Missing hover-hook binding in $Owner" }
    return $graph | Sort-Object -Unique
}
Push-Location -LiteralPath (Join-Path $PSScriptRoot '../..')
try {
    $expected = Get-HookGraph 'otter-native'
    foreach ($owner in 'otter-media', 'otter-runtime') {
        $actual = Get-HookGraph $owner
        $delta = Compare-Object $expected $actual -CaseSensitive
        if ($delta) {
            $packages = $delta | ForEach-Object { ($_.InputObject -split '\|')[0] -replace '^\d+', '' } | Sort-Object -Unique
            throw "Hover-hook cache mismatch for $owner vs host: $($packages -join ', ')"
        }
    }
} finally { Pop-Location }
Write-Output 'NATIVE_TEST_GRAPH_OK'
