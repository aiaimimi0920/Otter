# Compare the resolved test graphs, not just manifest text. A changed windows
# dependency overwrites the hover-hook's unversioned rlib in debug/deps and can
# invalidate both host targets. This probe reads the lock only; it never builds.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function ConvertTo-HookGraph([string[]]$Tree) {
    # Cargo may expand windows under an unrelated sibling first. Resolve (*)
    # by package AND features; expanding every path in the workspace is exponential.
    $edges = [hashtable]::new([StringComparer]::Ordinal)
    $parents = [Collections.Generic.List[string]]::new()
    $hook = $null
    foreach ($line in $Tree) {
        if ($line -cnotmatch '^(\d+)\|(.+\|.*)$') { throw 'Malformed Cargo tree row' }
        $depth = [int]$Matches[1]
        $node = $Matches[2] -creplace ' \(\*\)$', ''
        if ($depth -gt $parents.Count) { throw 'Missing Cargo tree parent' }
        $parents.RemoveRange($depth, $parents.Count - $depth)
        if ($depth) { [void]$edges[$parents[$depth - 1]].Add($node) }
        $parents.Add($node)
        if (!$edges.ContainsKey($node)) {
            if ($line.EndsWith(' (*)')) { throw 'Unresolved Cargo tree alias' }
            $edges[$node] = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
        }
        if ($node.StartsWith('otter-live-hover-hook v')) {
            if ($hook -and $node -cne $hook) { throw 'Ambiguous hover-hook graph' }
            $hook = $node
        }
    }
    if (!$hook -or !(@($edges[$hook]) -cmatch '^windows v')) { throw 'Missing hover-hook binding' }
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $pending = [Collections.Generic.Stack[string]]::new()
    $pending.Push($hook)
    $graph = while ($pending.Count) {
        $parent = $pending.Pop()
        if (!$seen.Add($parent)) { continue }
        foreach ($child in $edges[$parent]) {
            "$child <- $parent"
            $pending.Push($child)
        }
    }
    return $graph | Sort-Object -CaseSensitive
}

function Get-HookGraph([string]$Owner) {
    $tree = & cargo tree --locked --offline --manifest-path native/Cargo.toml -p $Owner -e normal,dev --prefix depth --format '|{p}|{f}'
    if ($LASTEXITCODE -ne 0) { throw "Failed to resolve $Owner test graph" }
    return ConvertTo-HookGraph $tree
}

$sample = @('0|host v1|', '1|windows v1|ui', '2|syn v2|derive', '1|otter-live-hover-hook v1|', '2|windows v1|ui (*)')
$probe = @(ConvertTo-HookGraph $sample)
if ($probe.Count -ne 2 -or $probe -cnotcontains 'syn v2|derive <- windows v1|ui') { throw 'Lost transitive macro edge' }
Push-Location -LiteralPath (Join-Path $PSScriptRoot '../..')
try {
    # Direct and transitive UI dependencies must respect the host's feature choice.
    foreach ($defaults in $true, $false) {
        $options = @()
        if (-not $defaults) { $options += '--no-default-features' }
        $tree = & cargo tree --locked --offline --manifest-path native/Cargo.toml -p otter-native -e normal,build --prefix none --format '{p}|{f}' @options
        if ($LASTEXITCODE -ne 0) { throw 'Failed to resolve host barcode graph' }
        foreach ($package in 'otter-relay-loom', 'rxing') {
            $lines = @($tree -cmatch "^$package v")
            if (!$lines.Count) { throw "Missing $package in host graph" }
            $features = (($lines[0] -split '\|')[1] -split ',')
            $expected = if ($package -eq 'rxing') { 'datamatrix', 'pdf417', 'multi_barcode_readers' } else { 'barcode-multiple' }
            foreach ($feature in $expected) {
                if (($features -ccontains $feature) -ne $defaults) { throw "Wrong $package feature $feature (defaults=$defaults)" }
            }
        }
    }
    $expected = Get-HookGraph 'otter-native'
    foreach ($owner in 'otter-media', 'otter-runtime', 'otter-session-store', 'otter-surface-engine',
                        'otter-relay-loom', 'otter-desktop-kit', 'otter-render-surface',
                        'otter-preferences-ui', 'otter-surface-ui', 'otter-relay-ui',
                        'otter-capture-ui', 'otter-record-ui') {
        $actual = Get-HookGraph $owner
        $delta = Compare-Object $expected $actual -CaseSensitive
        if ($delta) {
            $packages = $delta | ForEach-Object { ($_.InputObject -split '\|')[0] -replace '^\d+', '' } | Sort-Object -Unique
            throw "Hover-hook cache mismatch for $owner vs host: $($packages -join ', ')"
        }
    }
} finally { Pop-Location }
Write-Output 'NATIVE_TEST_GRAPH_OK'
