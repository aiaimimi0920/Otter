# Opt-in Cargo receipt helpers. Store no source text, build log or credentials.
Set-StrictMode -Version Latest

function Get-OtterMeasurementGit([string]$Root, [string[]]$Arguments) {
    $hadExit = Test-Path variable:global:LASTEXITCODE
    $savedExit = if ($hadExit) { $global:LASTEXITCODE } else { $null }
    try {
        $value = & git --no-optional-locks @Arguments 2>$null
        if ($global:LASTEXITCODE -ne 0) { return $null }
        return ,@($value)
    } catch { return $null }
    finally { if ($hadExit) { $global:LASTEXITCODE = $savedExit } else { Remove-Variable LASTEXITCODE -Scope Global -ErrorAction SilentlyContinue } }
}

function Get-OtterNativeSourceScope([string]$Root) {
    $headRows = Get-OtterMeasurementGit $Root @('rev-parse', 'HEAD')
    $diffRows = Get-OtterMeasurementGit $Root @('diff', '--raw', '--no-renames', 'HEAD', '--', 'native')
    $pathRows = Get-OtterMeasurementGit $Root @('diff', '--name-only', '--no-renames', 'HEAD', '--', 'native')
    $untrackedRows = Get-OtterMeasurementGit $Root @('ls-files', '--others', '--exclude-standard', '--', 'native')
    if ($null -eq $headRows -or $null -eq $diffRows -or $null -eq $pathRows -or $null -eq $untrackedRows) {
        return [pscustomobject]@{ status = 'unknown'; head = $null; changedPathCount = $null; paths = @(); sha256 = $null }
    }
    $head = [string]$headRows[0]
    $paths = [Collections.Generic.SortedSet[string]]::new([StringComparer]::Ordinal)
    foreach ($row in @($pathRows) + @($untrackedRows)) {
        $path = [string]$row
        if ($path -and $path.StartsWith('native/', [StringComparison]::Ordinal)) { [void]$paths.Add($path) }
    }
    $untrackedHashes = foreach ($path in $untrackedRows) {
        $relative = [string]$path
        if (-not $relative.StartsWith('native/', [StringComparison]::Ordinal)) { continue }
        $full = [IO.Path]::GetFullPath((Join-Path $Root ($relative.Replace('/', [IO.Path]::DirectorySeparatorChar))))
        $nativeRoot = [IO.Path]::GetFullPath((Join-Path $Root 'native')) + [IO.Path]::DirectorySeparatorChar
        if (-not $full.StartsWith($nativeRoot, [StringComparison]::OrdinalIgnoreCase) -or -not [IO.File]::Exists($full) -or
            ([IO.File]::GetAttributes($full) -band [IO.FileAttributes]::ReparsePoint)) {
            return [pscustomobject]@{ status = 'unknown'; head = $head; changedPathCount = $paths.Count; paths = @($paths); sha256 = $null }
        }
        $hash = (Get-FileHash -LiteralPath $full -Algorithm SHA256).Hash.ToLowerInvariant()
        "$relative=$hash"
    }
    $input = @($head, (@($diffRows) -join "`n"), (@($untrackedHashes) -join "`n")) -join "`n---`n"
    $hasher = [Security.Cryptography.SHA256]::Create()
    try { $sha = [BitConverter]::ToString($hasher.ComputeHash([Text.Encoding]::UTF8.GetBytes($input))).Replace('-', '').ToLowerInvariant() }
    finally { $hasher.Dispose() }
    [pscustomobject]@{ status = if ($paths.Count) { 'dirty' } else { 'clean' }; head = $head; changedPathCount = $paths.Count; paths = @($paths); sha256 = $sha }
}

function New-OtterNativeMeasurement([string]$Root, [string]$Action, [string[]]$SelectionRows) {
    [pscustomobject]@{
        schemaVersion = 1; runId = [guid]::NewGuid().ToString('D'); status = 'running'
        startedUtc = [DateTimeOffset]::UtcNow.ToString('o'); endedUtc = $null; action = $Action
        sourceScope = Get-OtterNativeSourceScope $Root
        cargoVersion = $null; rustcVersion = $null; cargoJobs = $null
        admission = [pscustomobject]@{ status = 'unknown'; mutexMs = $null; capacityMs = $null }
        requestedRows = @($SelectionRows); selectedRows = [Collections.Generic.List[string]]::new()
        steps = [Collections.Generic.List[object]]::new(); errorType = $null; receiptPath = $null
    }
}

function Set-OtterMeasurementToolchain($Measurement, [string]$CargoVersion, [string]$RustcVersion, [string]$Jobs) {
    $Measurement.cargoVersion = $CargoVersion.Trim(); $Measurement.rustcVersion = $RustcVersion.Trim(); $Measurement.cargoJobs = $Jobs
}

function Add-OtterMeasurementSelected($Measurement, [string]$Row) {
    if ($Measurement -and -not $Measurement.selectedRows.Contains($Row)) { $Measurement.selectedRows.Add($Row) }
}

function Add-OtterMeasurementOutput($Step, [string]$Line) {
    if ($Line -match 'Nextest run ID\s+(?<id>[0-9a-fA-F-]{36})') { $Step.nextestRunId = $Matches.id }
    if ($Line -match 'Summary\s+\[\s*(?<seconds>[0-9]+(?:\.[0-9]+)?)s\]\s+(?<run>\d+)\s+tests? run:\s*(?<counts>.*)$') {
        $counts = $Matches.counts
        $parsed = [ordered]@{ testExecutionSeconds = [double]::Parse($Matches.seconds, [Globalization.CultureInfo]::InvariantCulture); run = [int]$Matches.run; passed = $null; failed = $null; skipped = $null }
        foreach ($name in 'passed', 'failed', 'skipped') { if ($counts -match "(?<n>\d+) $name") { $parsed[$name] = [int]$Matches.n } }
        $Step.testSummary = [pscustomobject]$parsed
    }
}
function Get-OtterCargoTimingSnapshot([string]$TargetRoot) {
    $directory = Join-Path $TargetRoot 'cargo-timings'
    if (-not [IO.Directory]::Exists($directory)) { return @() }
    @(Get-ChildItem -LiteralPath $directory -File -Filter 'cargo-timing-*.html' -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
}

function ConvertFrom-OtterCargoTiming([string]$Path, [DateTimeOffset]$StartedUtc, [DateTimeOffset]$FinishedUtc) {
    if (-not [IO.File]::Exists($Path)) { return [pscustomobject]@{ status = 'unknown'; reason = 'missing-report' } }
    $item = Get-Item -LiteralPath $Path
    $html = [IO.File]::ReadAllText($Path, [Text.Encoding]::UTF8)
    $text = [System.Net.WebUtility]::HtmlDecode([regex]::Replace($html, '<[^>]*>', ' '))
    $field = { param($label) if ($text -match "(?s)$label\s*:\s*(?<value>.*?)(?=\s+[A-Za-z][^:]{0,40}:|\z)") { $Matches.value.Trim() } else { $null } }
    $target = & $field 'Targets?'; $profile = & $field 'Profile'; $dirty = & $field 'Dirty units'; $total = & $field 'Total units'
    $concurrency = & $field 'Max concurrency'; $started = & $field 'Build start'; $elapsed = & $field 'Total time'; $rustc = & $field 'rustc'
    $buildStart = [DateTimeOffset]::MinValue
    $timeOk = [DateTimeOffset]::TryParse([string]$started, [Globalization.CultureInfo]::InvariantCulture, [Globalization.DateTimeStyles]::AssumeUniversal, [ref]$buildStart)
    if (-not $timeOk -or $buildStart -lt $StartedUtc.AddSeconds(-2) -or $buildStart -gt $FinishedUtc.AddSeconds(5)) {
        return [pscustomobject]@{ status = 'unknown'; reason = 'build-start-outside-step' }
    }
    $unitRows = [Collections.Generic.List[object]]::new(); $hasPhases = $html -match '<th>Frontend</th>' -and $html -match '<th>Codegen</th>'
    foreach ($row in [regex]::Matches($html, '(?s)<tr>\s*<td>\d+\.</td>(?<body>.*?)</tr>')) {
        $cells = @([regex]::Matches($row.Groups['body'].Value, '(?s)<td[^>]*>(.*?)</td>') | ForEach-Object { [System.Net.WebUtility]::HtmlDecode([regex]::Replace($_.Groups[1].Value, '<[^>]*>', ' ')).Trim() })
        if ($cells.Count -lt 2 -or $cells[0] -notmatch ' v[0-9]' -or $cells[1] -notmatch '^(?<s>[0-9]+(?:\.[0-9]+)?)s$') { continue }
        $seconds = [double]::Parse($Matches.s, [Globalization.CultureInfo]::InvariantCulture)
        if ($seconds -le 0) { continue }
        $unit = [ordered]@{ name = $cells[0]; totalSeconds = $seconds; frontendSeconds = $null; codegenSeconds = $null }
        if ($hasPhases -and $cells.Count -ge 5) {
            foreach ($pair in @(@('frontendSeconds', 2), @('codegenSeconds', 3))) {
                $cell = $cells[[int]$pair[1]]
                if ($cell -match '^(?<s>[0-9]+(?:\.[0-9]+)?)s(?:\s|$)') { $unit[[string]$pair[0]] = [double]::Parse($Matches.s, [Globalization.CultureInfo]::InvariantCulture) }
            }
        }
        $unitRows.Add([pscustomobject]$unit)
    }
    $sha = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
    [pscustomobject]@{
        status = 'verified'; path = $Path; sha256 = $sha; reportWriteUtc = $item.LastWriteTimeUtc.ToString('o')
        buildStartUtc = $buildStart.ToString('o'); target = $target; cargoProfile = $profile
        dirtyUnitCount = if ($dirty -match '^\d+') { [int]$Matches[0] } else { $null }
        totalUnitCount = if ($total -match '^\d+') { [int]$Matches[0] } else { $null }
        maxConcurrency = $concurrency; cargoElapsed = $elapsed; rustc = $rustc; timedUnits = @($unitRows)
        linkSeconds = $null; missingStages = @('link-separate-time')
    }
}

function New-OtterMeasurementStep([string[]]$CargoArguments, [DateTimeOffset]$StartedUtc, [string[]]$TimingBefore) {
    $profile = 'unknown'
    for ($i = 0; $i -lt $CargoArguments.Count - 1; $i++) {
        if ($CargoArguments[$i] -eq '--profile') { $profile = $CargoArguments[$i + 1]; break }
    }
    if ($profile -eq 'unknown' -and $CargoArguments[0] -eq 'nextest') { $profile = 'default' }
    if ($profile -eq 'unknown' -and $CargoArguments[0] -eq 'test') { $profile = 'test' }
    [pscustomobject]@{
        argv = @('cargo') + @($CargoArguments); cargoProfile = $profile; explicitFeatures = $null
        startedUtc = $StartedUtc.ToString('o'); endedUtc = $null; elapsedMs = $null; exitCode = $null
        nextestRunId = $null; testSummary = $null; timingBefore = @($TimingBefore)
        timing = [pscustomobject]@{ status = 'unknown'; reason = 'not-finished' }
    }
}

function Save-OtterNativeMeasurement($Measurement, [string]$Directory) {
    $Measurement.endedUtc = [DateTimeOffset]::UtcNow.ToString('o')
    $path = Join-Path $Directory ($Measurement.runId + '.json'); [void][IO.Directory]::CreateDirectory($Directory)
    $json = ConvertTo-Json -InputObject $Measurement -Depth 10; $encoding = [Text.UTF8Encoding]::new($false)
    $stream = [IO.FileStream]::new($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
    try { $bytes = $encoding.GetBytes($json + "`n"); $stream.Write($bytes, 0, $bytes.Length); $stream.Flush($true) }
    finally { $stream.Dispose() }
    $Measurement.receiptPath = $path; return $path
}
function Invoke-OtterMeasuredCommand($Measurement, [string[]]$CargoArguments, [string]$TargetRoot) {
    $timed = ($CargoArguments[0] -eq 'test' -and $CargoArguments -contains '--no-run') -or
             ($CargoArguments[0] -eq 'nextest' -and $CargoArguments[1] -eq 'run')
    if ($timed -and $CargoArguments -notcontains '--timings') { $CargoArguments += '--timings' }
    $started = [DateTimeOffset]::UtcNow
    $before = if ($timed) { @(Get-OtterCargoTimingSnapshot $TargetRoot) } else { @() }
    $step = New-OtterMeasurementStep $CargoArguments $started $before
    $Measurement.steps.Add($step)
    $global:LASTEXITCODE = 0
    try {
        & cargo @CargoArguments 2>&1 | ForEach-Object {
            Add-OtterMeasurementOutput $step ([string]$_)
            Write-Output $_
        }
        $step.exitCode = $global:LASTEXITCODE
    } catch {
        $step.exitCode = $global:LASTEXITCODE
        $step.errorType = $_.Exception.GetType().Name
        throw
    } finally {
        $finished = [DateTimeOffset]::UtcNow
        $step.endedUtc = $finished.ToString('o')
        $step.elapsedMs = [long]($finished - $started).TotalMilliseconds
        if ($timed) {
            $after = @(Get-OtterCargoTimingSnapshot $TargetRoot)
            $newReports = @($after | Where-Object { $_ -notin $before })
            if ($newReports.Count -eq 1) {
                $reportPath = Join-Path (Join-Path $TargetRoot 'cargo-timings') $newReports[0]
                $step.timing = ConvertFrom-OtterCargoTiming $reportPath $started $finished
            } elseif ($newReports.Count -gt 1) {
                $step.timing = [pscustomobject]@{ status = 'unknown'; reason = 'multiple-reports-in-step' }
            } else { $step.timing = [pscustomobject]@{ status = 'unknown'; reason = 'no-new-timestamped-report' } }
        } else { $step.timing = [pscustomobject]@{ status = 'not-requested'; reason = 'non-compiling-step' } }
    }
}