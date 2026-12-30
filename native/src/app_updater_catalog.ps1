# Embedded in the archive helper. Read metadata and hash entries without using ZIP names as paths.
function Read-CatalogEntry($item, [bool]$json) {
    if (!$item -or ($json -and $item.Length -gt 65536)) { throw 'invalid entry' }
    $inputStream = $item.Open()
    $hash = [Security.Cryptography.SHA256]::Create()
    if ($json) { $data = [IO.MemoryStream]::new() }
    try {
        $length = 0L
        while (($n = $inputStream.Read($buffer,0,$buffer.Length)) -gt 0) {
            $length += $n
            if ($length -gt $item.Length) { throw 'oversized entry' }
            if ($json) { $data.Write($buffer,0,$n) }
            [void]$hash.TransformBlock($buffer,0,$n,$buffer,0)
        }
        if ($length -ne $item.Length) { throw 'truncated entry' }
        [void]$hash.TransformFinalBlock($buffer,0,0)
        if ($json) {
            $text = [Text.UTF8Encoding]::new($false,$true).GetString($data.ToArray())
            return (ConvertFrom-Json -InputObject $text)
        }
        return [BitConverter]::ToString($hash.Hash).Replace('-','').ToLowerInvariant()
    } finally {
        $hash.Dispose()
        $inputStream.Dispose()
        if ($json) { $data.Dispose() }
    }
}
function Verify-Catalog {
    if ($seen.Count -gt 65 -or $seen['manifest.json'].FullName -cne 'manifest.json') { throw 'invalid manifest' }
    $manifest = Read-CatalogEntry $seen['manifest.json'] $true
    if ($manifest.schema -cne 'neuro-software-package-v1' -or $manifest.kind -cne 'application' -or $manifest.files -isnot [array]) { throw 'invalid application manifest' }
    $bound = @{'manifest.json'=$true}
    foreach ($file in $manifest.files) {
        $path = $file.path
        if ($path -isnot [string] -or $bound.ContainsKey($path) -or $seen[$path].FullName -cne $path) { throw 'invalid binding' }
        $bound[$path] = $true
        if ($file.size -isnot [int] -and $file.size -isnot [long]) { throw 'invalid size' }
        if ($file.size -ne $seen[$path].Length -or (Read-CatalogEntry $seen[$path] $false) -cne $file.sha256) { throw 'digest mismatch' }
    }
    if ($bound.Count -ne $seen.Count) { throw 'unlisted files' }
    foreach ($name in @('application.json','otter.exe','otter_live_hover_hook.dll')) {
        if ($seen[$name].FullName -cne $name) { throw 'missing payload' }
        if ($name -ne 'application.json') {
            $stream = $seen[$name].Open()
            try { if ($stream.ReadByte() -ne 77 -or $stream.ReadByte() -ne 90) { throw 'invalid executable' } }
            finally { $stream.Dispose() }
        }
    }
    $app = Read-CatalogEntry $seen['application.json'] $true
    if ($app.schemaVersion -ne 1 -or $app.entry -cne 'otter.exe' -or $app.platform -cne 'windows-x86_64' -or $app.version -cne ($env:OTTER_CATALOG_VERSION + '+windows.x64.stable')) { throw 'application mismatch' }
}
