# Embedded in the detached apply helper. Recheck after parent exit while holding otter.lock.
function Check-LoomPath([string] $path) {
    if ($path -notmatch '^[a-z]:\\' -or $path -match '[\x00\r\n]' -or [IO.Path]::GetFileName($path) -ne 'Loom.exe') { throw 'invalid owner' }
    try { [void][IO.File]::GetAttributes($path) }
    catch [IO.FileNotFoundException] { return }
    catch [IO.DirectoryNotFoundException] { return }
    throw 'Loom manages Otter'
}
function Check-Owner {
    foreach ($path in (ConvertFrom-Json -InputObject $env:OTTER_OWNER_PATHS)) { Check-LoomPath $path }
    $count = 0
    foreach ($file in [IO.Directory]::EnumerateFileSystemEntries($env:OTTER_OWNER_ROOT)) {
        if (++$count -gt 256) { throw 'owner limit' }
        if ([IO.Path]::GetFileName($file) -notlike 'loom-*.path') { continue }
        if ([IO.File]::GetAttributes($file) -band [IO.FileAttributes]::ReparsePoint) { throw 'invalid record' }
        $record = [IO.File]::OpenRead($file)
        try {
            if ($record.Length -gt 4096) { throw 'invalid owner length' }
            $reader = [IO.StreamReader]::new($record, [Text.UTF8Encoding]::new($false,$true), $false)
            Check-LoomPath ($reader.ReadToEnd())
        } finally { $record.Dispose() }
    }
}
