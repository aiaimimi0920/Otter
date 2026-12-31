# Plan-only contract tests. The caller provides an isolated disposable fixture directory.
param([Parameter(Mandatory = $true)][string]$FixtureRoot)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot '..\build-native-local-fast.ps1'
$cacheRoot = [IO.Path]::Combine([Environment]::GetFolderPath('LocalApplicationData'), 'Otter', 'DevBuildCache')
function Assert-Rejected([scriptblock]$Action, [string]$Match) {
    try { & $Action | Out-Null } catch {
        if ($_.Exception.Message -notmatch $Match) { throw }
        return
    }
    throw "Expected failure matching: $Match"
}
function Get-Process { }
function Get-CimInstance { [pscustomobject]@{ FreePhysicalMemory = $memory } }
$script:memory = 5MB
$unused = Join-Path $cacheRoot ('test-' + [guid]::NewGuid().ToString('N') + '\absent')
$plan = & $script -PlanOnly -TargetDirectory $unused
if (($plan -join ' ') -notmatch '--jobs 3 ' -or (Test-Path -LiteralPath $unused)) { throw 'Low-memory plan failed' }
$script:memory = 8MB
if (((& $script -PlanOnly) -join ' ') -notmatch '--jobs 6 ') { throw 'Idle plan failed' }
$normal = (& $script -PlanOnly) -join ' '
$instant = (& $script -Profile dev-instant -Timings -PlanOnly) -join ' '
if ($normal -notmatch '--profile local-fast ' -or $normal -match 'dev-instant') { throw 'Default profile changed' }
if ($instant -notmatch '--profile dev-instant ' -or $instant -notmatch '--timings' -or
    $instant -notmatch '\\dev-instant\\otter\.exe' -or $instant -notmatch '\\dev-instant\\otter_live_hover_hook\.dll') {
    throw 'Instant hand-test must emit both artifacts in its own profile'
}
Assert-Rejected { & $script -PlanOnly -Profile release } 'BuildProfile|Profile'
function Get-Process { [pscustomobject]@{ Name = 'rustc' } }
if (((& $script -Jobs 6 -PlanOnly) -join ' ') -notmatch '--jobs 3 ') { throw 'Busy plan exceeded pressure limit' }
$spaced = Join-Path $unused "dev's cache"
$line = (& $script -PlanOnly -TargetDirectory $spaced)[1]
if (!$line.Contains("--target-dir '" + $spaced.Replace("'", "''") + "' ")) { throw 'Unsafe PowerShell display' }
foreach ($unsafe in @('C:\', 'C:', 'D:\cache', 'Z:\cache', '\\invalid\share', 'relative', $PSScriptRoot,
    "$cacheRoot-other", "$cacheRoot\..\escape", "$cacheRoot\linshi\cache", "$cacheRoot\NUL")) {
    Assert-Rejected { & $script -PlanOnly -TargetDirectory $unsafe } 'absolute local|Drive roots|dedicated|Invalid Otter'
}
Assert-Rejected { & $script -PlanOnly -RepoRoot '\\invalid\share' } 'absolute local'
# Exercise the exact path walker without creating a Cargo target or touching the real cache.
. $script -PlanOnly -Jobs 1 | Out-Null
$base = Get-LocalPath $FixtureRoot
Assert-OtterLocalBuildPath $base
if (-not (Test-Path -LiteralPath $base -PathType Container)) { throw 'Fixture directory required' }
$fixture = Join-Path $base ([guid]::NewGuid().ToString('N'))
$outside = Join-Path $fixture 'outside'
[void][IO.Directory]::CreateDirectory($outside)
if ((Get-OtterWorktreeCache $outside $cacheRoot) -ne $cacheRoot) { throw 'Primary cache changed' }
[IO.File]::WriteAllText((Join-Path $outside '.git'), 'gitdir: deliberately-not-followed')
$linked = Get-OtterWorktreeCache $outside $cacheRoot
if ($linked -eq $cacheRoot -or $linked -cne (Get-OtterWorktreeCache $outside.ToUpperInvariant() $cacheRoot) -or
    -not $linked.StartsWith("$cacheRoot\worktrees\")) { throw 'Linked tree cache is not stable and isolated' }
$redirect = Join-Path $fixture 'local-fast'
[void](New-Item -ItemType Junction -Path $redirect -Target $outside)
Assert-Rejected { Assert-OtterLocalBuildPath "$redirect\absent\otter.exe" } 'Reparse points'
Assert-Rejected { Assert-OtterLocalTarget 'D:\repo' 'native/target' } 'local C:'
Assert-Rejected { Assert-OtterLocalTarget '..\repo' 'native/target' } 'local C:'
Assert-Rejected { Assert-OtterLocalTarget 'C:\repo' '../target' } 'known local'
Assert-Rejected { Assert-OtterLocalTarget 'C:\linshi\repo' 'native/target' } 'persistent checkout'
Write-Output 'LOCAL_FAST_PLAN_TESTS_OK'
