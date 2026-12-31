# One cooperative heavy build per interactive Windows user, across worktrees.
# No process is killed. Raw external builds may not participate in the mutex.
function Get-OtterBuildLaneName {
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    return "Local\Otter.NativeBuild.v1.$sid"
}

# Walk from the volume, not the checkout: an ancestor can itself be a junction.
function Assert-OtterLocalBuildPath([string]$Value) {
    if ($Value -notmatch '^C:\\' -or $Value -ne [IO.Path]::GetFullPath($Value)) {
        throw 'Expected a canonical local C: build path.'
    }
    $parent = 'C:\'
    foreach ($part in $Value.Substring(3).Split('\')) {
        $parent = [IO.Path]::Combine($parent, $part)
        try { $attrs = [IO.File]::GetAttributes($parent) }
        catch [IO.FileNotFoundException] { break }
        catch [IO.DirectoryNotFoundException] { break }
        if ($attrs -band [IO.FileAttributes]::ReparsePoint) { throw 'Reparse points are not allowed in local build paths.' }
    }
}

function Assert-OtterLocalTarget([string]$Repo, [string]$Target) {
    if ($Repo -notmatch '^C:\\' -or $Repo -ne [IO.Path]::GetFullPath($Repo)) {
        throw 'Use a canonical local C: checkout.'
    }
    if ($Repo -match '\\linshi(\\|$)' -or $Target -notin 'native/target', 'native/target-nightly-check') {
        throw 'Use a persistent checkout with a known local Cargo target.'
    }
    Assert-OtterLocalBuildPath ([IO.Path]::GetFullPath([IO.Path]::Combine($Repo, $Target)))
}

function Get-OtterFreeKiB {
    try { return (Get-CimInstance Win32_OperatingSystem -ErrorAction Stop).FreePhysicalMemory }
    catch { Write-Warning 'Free memory unavailable; using conservative concurrency.'; return $null }
}

# Only transfer ownership of the process handle when a wait is necessary.
function Get-OtterBlockingCompiler([int]$MinimumGiB) {
    $compiler = Get-Process -Name rustc,lld-link -ErrorAction SilentlyContinue |
        Where-Object { $_.PrivateMemorySize64 -ge 4GB } | Select-Object -First 1
    if (-not $compiler) { return }
    $blocked = $false
    try {
        $free = Get-OtterFreeKiB
        $blocked = $null -ne $free -and $free -lt $MinimumGiB * 1024 * 1024
        if ($blocked) { return $compiler }
    } finally { if (-not $blocked) { $compiler.Dispose() } }
}

function Enter-OtterBuildLane {
    param([ValidateRange(0, 7200)][int]$TimeoutSeconds = 1800, [switch]$HostTests)
    # The first workspace test run peaked at 16.86 GiB. Smaller library
    # builds should not need that much headroom against an external writer.
    $minimumGiB = if ($HostTests) { 18 } else { 6 }
    $lane = [Threading.Mutex]::new($false, (Get-OtterBuildLaneName))
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $mutexMs = 0L
    $acquired = $false
    $admitted = $false
    $reportedBusy = $false
    $reportedPressure = $false
    try {
        while ($true) {
            $queuedAt = $timer.ElapsedMilliseconds
            try {
                $acquired = $lane.WaitOne(0)
                while (-not $acquired) {
                    if (-not $reportedBusy) {
                        Write-Host "Native build lane busy; waiting up to $TimeoutSeconds seconds."
                        $reportedBusy = $true
                    }
                    $remaining = [long]$TimeoutSeconds * 1000 - $timer.ElapsedMilliseconds
                    if ($remaining -le 0) { throw 'Native build lane timed out; no build started.' }
                    $acquired = $lane.WaitOne([int][Math]::Min(1000L, $remaining))
                }
            } catch [Threading.AbandonedMutexException] {
                # Windows grants ownership to this waiter when the former owner dies.
                $acquired = $true
                Write-Warning 'Recovered an abandoned native build lane. Cargo still owns its target lock.'
            }
            $mutexMs += $timer.ElapsedMilliseconds - $queuedAt
            $compiler = Get-OtterBlockingCompiler $minimumGiB
            if (-not $compiler) { break }
            try {
                # Never park a host holding an idle lane. A library may fit now.
                # Every wakeup must reacquire the mutex AND recheck capacity.
                $lane.ReleaseMutex()
                $acquired = $false
                if (-not $reportedPressure) {
                    Write-Host "External compiler under memory pressure; waiting for $minimumGiB GiB available or compiler exit."
                    $reportedPressure = $true
                }
                $remaining = [long]$TimeoutSeconds * 1000 - $timer.ElapsedMilliseconds
                if ($remaining -le 0) { throw 'Compiler capacity timed out; no build started.' }
                try { [void]$compiler.WaitForExit([int][Math]::Min(3000L, $remaining)) }
                catch [InvalidOperationException] { if (-not $compiler.HasExited) { throw } }
            } finally { $compiler.Dispose() }
        }
        # Keep timings off the success stream: callers must receive only the mutex.
        $capacityMs = $timer.ElapsedMilliseconds - $mutexMs
        Write-Host "Otter admission (ms): mutex=$mutexMs capacity=$capacityMs"
        $admitted = $true
        return $lane
    } finally {
        if (-not $admitted) {
            if ($acquired) { Exit-OtterBuildLane $lane } else { $lane.Dispose() }
        }
    }
}

function Exit-OtterBuildLane([Threading.Mutex]$Lease) {
    try { $Lease.ReleaseMutex() } finally { $Lease.Dispose() }
}

function Get-OtterBuildJobs {
    # Another project may not use this lane. Recheck pressure AFTER admission;
    # an idle cargo wrapper is not itself a memory-heavy compiler.
    $busy = Get-Process -Name rustc,lld-link,cl,link -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -notin 'cl','link' -or $_.Path -match '\\VC\\Tools\\MSVC\\' } | Select-Object -First 1
    $freeKiB = Get-OtterFreeKiB
    if ($busy -or $freeKiB -lt (6 * 1024 * 1024)) { return 3 }
    return 6
}

function Get-OtterWorktreeCache([string]$Repo, [string]$Cache) {
    # Keep the primary checkout's warm cache. Linked trees have .git files;
    # key them on their canonical path, never user-controlled branch text.
    if (-not (Test-Path -LiteralPath (Join-Path $Repo '.git') -PathType Leaf)) { return $Cache }
    $hash = [Security.Cryptography.SHA256]::Create()
    try {
        $key = $hash.ComputeHash([Text.Encoding]::UTF8.GetBytes($Repo.ToUpperInvariant()))
        $suffix = [BitConverter]::ToString($key, 0, 12).Replace('-', '').ToLowerInvariant()
        return [IO.Path]::Combine($Cache, 'worktrees', $suffix)
    } finally { $hash.Dispose() }
}
