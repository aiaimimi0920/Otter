# Report facts from the same archive handle. Only Rust parses package JSON.
function Read-CatalogEntry($item) {
    $name = $item.FullName
    $path = [Text.UTF8Encoding]::new($false,$true).GetBytes($name)
    if ($path.Length -gt 512) { throw 'invalid path' }
    $json = $name -cin @('manifest.json','application.json','publisher.json')
    if (($json -and $item.Length -gt 65536) -or ($name -ceq 'publisher.json' -and $item.Length -gt 2048)) { throw 'invalid entry' }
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
        $digest = [BitConverter]::ToString($hash.Hash).Replace('-','').ToLowerInvariant()
        $body = if ($json) { [Convert]::ToBase64String($data.ToArray()) } else { '' }
        [Console]::WriteLine(('{0}:{1}:{2}:{3}' -f [Convert]::ToBase64String($path),$length,$digest,$body))
    } finally {
        $hash.Dispose()
        $inputStream.Dispose()
        if ($json) { $data.Dispose() }
    }
}
function Verify-Catalog {
    if ($seen.Count -gt 65 -or $seen['manifest.json'].FullName -cne 'manifest.json') { throw 'invalid manifest' }
    if ($seen.ContainsKey('publisher.json') -and $seen['publisher.json'].FullName -cne 'publisher.json') { throw 'invalid signature path' }
    foreach ($name in @('application.json','otter.exe','otter_live_hover_hook.dll')) {
        if ($seen[$name].FullName -cne $name) { throw 'missing payload' }
        if ($name -ne 'application.json') {
            $stream = $seen[$name].Open()
            try { if ($stream.ReadByte() -ne 77 -or $stream.ReadByte() -ne 90) { throw 'invalid executable' } }
            finally { $stream.Dispose() }
        }
    }
    foreach ($item in $archive.Entries) { Read-CatalogEntry $item }
}
