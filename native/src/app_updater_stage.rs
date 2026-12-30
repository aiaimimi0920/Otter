//! Stage only the two executable payloads. Never interpret an archive name as a destination.
use std::{
    ffi::OsString,
    fs,
    io::Read,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::Win32::System::{Com::CoCreateGuid, SystemInformation::GetSystemDirectoryW};

pub(super) fn powershell(script: &str) -> Result<Command, String> {
    let mut dir = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
    if len == 0 || len >= dir.len() {
        return Err("Missing system directory".into());
    }
    let dir = PathBuf::from(OsString::from_wide(&dir[..len]));
    let mut command = Command::new(dir.join(r"WindowsPowerShell\v1.0\powershell.exe"));
    command
        .current_dir(dir)
        .creation_flags(super::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args(["-NoProfile", "-NonInteractive", "-Command", script]);
    Ok(command)
}

// The fixed helpers emit at most one bounded proxy URI or two SHA-256 digests.
// Never detach a resolver or extractor when its preferences window goes away.
pub(super) fn wait_child(
    child: &mut Child,
    alive: &AtomicBool,
    timeout: Duration,
) -> Result<(), String> {
    let start = Instant::now();
    let error = loop {
        if !alive.load(Ordering::Acquire) {
            break "Update cancelled";
        }
        if start.elapsed() >= timeout {
            break "Update helper timed out";
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("Update helper failed".into()),
            Err(_) => break "Cannot wait for update helper",
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
        }
    };
    let _ = child.kill();
    child.wait().map_err(|_| "Cannot reap update helper")?;
    Err(error.into())
}

pub(crate) struct Staged {
    dir: PathBuf,
    handed_off: bool,
    hashes: Option<(String, String)>,
    // Keep the lock while the UI saves edits or waits for the user to confirm exit.
    guard: Option<fs::File>,
}

// Preferences compare the identity of the unique stage, not OS handles.
impl PartialEq for Staged {
    fn eq(&self, other: &Self) -> bool {
        self.dir == other.dir
    }
}
impl Eq for Staged {}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.handed_off {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

impl Staged {
    fn create(parent: &Path) -> Result<Self, String> {
        let id = unsafe { CoCreateGuid() }.map_err(|e| e.to_string())?;
        let dir = parent.join(format!(".otter-update-{id:?}"));
        fs::create_dir(&dir).map_err(|_| "Cannot create update directory")?;
        Ok(Self {
            dir,
            handed_off: false,
            hashes: None,
            guard: None,
        })
    }

    pub(super) fn retain_lock(mut self, guard: fs::File) -> Self {
        self.guard = Some(guard);
        self
    }

    #[cfg(test)]
    pub(crate) fn fixture() -> (Self, PathBuf) {
        let stage = Self::create(&std::env::temp_dir()).unwrap();
        let path = stage.dir.clone();
        (stage, path)
    }

    #[cfg(test)]
    pub(super) fn prepare(
        bytes: &[u8],
        expected: &str,
        alive: &AtomicBool,
    ) -> Result<Self, String> {
        Self::prepare_catalog(bytes, expected, alive, "")
    }

    pub(super) fn prepare_catalog(
        bytes: &[u8],
        expected: &str,
        alive: &AtomicBool,
        version: &str,
    ) -> Result<Self, String> {
        #[cfg(not(test))]
        let mut stage = {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            Self::create(exe.parent().ok_or("Invalid installation path")?)?
        };
        #[cfg(test)]
        let mut stage = Self::create(&std::env::temp_dir())?;
        fs::File::create_new(stage.dir.join("release.zip"))
            .and_then(|mut f| std::io::Write::write_all(&mut f, bytes))
            .map_err(|e| e.to_string())?;
        stage.hashes = Some(stage.extract(expected, alive, version)?);
        Ok(stage)
    }

    fn extract(
        &self,
        expected: &str,
        alive: &AtomicBool,
        version: &str,
    ) -> Result<(String, String), String> {
        let mut child = powershell(EXTRACT)?
            .stdout(Stdio::piped())
            .env("OTTER_CATALOG_VERSION", version)
            .env("OTTER_ARCHIVE_SHA", expected)
            .env("OTTER_STAGE", &self.dir)
            .spawn()
            .map_err(|e| e.to_string())?;
        wait_child(&mut child, alive, Duration::from_secs(60))?;
        // Keep payload identities in memory, outside the writable staging directory.
        let mut hashes = String::new();
        child
            .stdout
            .take()
            .ok_or("Missing payload hashes")?
            .take(129)
            .read_to_string(&mut hashes)
            .map_err(|_| "Missing payload hashes")?;
        if hashes.len() != 128 || !hashes.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid payload hashes".into());
        }
        Ok((hashes[..64].into(), hashes[64..].into()))
    }

    pub(crate) fn launch(mut self) -> Result<(), String> {
        if self.guard.is_none() {
            return Err("Missing Otter update lock".into());
        }
        let owner = super::owner::Owner::local()?;
        owner.standalone()?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let (exe_hash, dll_hash) = self.hashes.as_ref().ok_or("Missing payload hashes")?;
        powershell(APPLY)?
            .env("OTTER_OWNER_ROOT", &owner.root)
            .env(
                "OTTER_OWNER_PATHS",
                serde_json::to_string(&owner.paths).map_err(|_| "Invalid Loom path")?,
            )
            .env("OTTER_EXE_SHA", exe_hash)
            .env("OTTER_DLL_SHA", dll_hash)
            .env("OTTER_STAGE", &self.dir)
            .env("OTTER_EXE", exe)
            .env("OTTER_PARENT", std::process::id().to_string())
            .spawn()
            .map_err(|e| e.to_string())?;
        self.handed_off = true;
        Ok(())
    }
}

const EXTRACT: &str = concat!(
    include_str!("app_updater_catalog.ps1"),
    r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$dir = $env:OTTER_STAGE
Add-Type -AssemblyName System.IO.Compression
$sha = [Security.Cryptography.SHA256]::Create()
$zip = [IO.File]::OpenRead([IO.Path]::Combine($dir, 'release.zip'))
try {
    if ($zip.Length -gt 256MB -or [BitConverter]::ToString($sha.ComputeHash($zip)).Replace('-','') -ne $env:OTTER_ARCHIVE_SHA) { throw 'archive changed' }
    $zip.Position = 0
    $archive = [IO.Compression.ZipArchive]::new($zip, [IO.Compression.ZipArchiveMode]::Read)
    if ($archive.Entries.Count -gt 4096) { throw 'entry count' }
    $seen = @{}
    $total = 0L
    $required = @('otter.exe','otter_live_hover_hook.dll')
    foreach ($entry in $archive.Entries) {
        $name = $entry.FullName
        if ($name -match '[\\:\x00-\x1f]|(^|/)(\.{1,2}|[^/]*[ .]|)(/|$)' -or $seen.ContainsKey($name)) { throw 'unsafe name' }
        if (!$env:OTTER_CATALOG_VERSION -and $name -cnotin $required -and $name -cnotin @('README.txt','build-provenance.json','package-manifest.json') -and !$name.StartsWith('licenses/')) { throw 'unknown entry' }
        $seen[$name] = $entry
        if ($entry.Length -gt 64MB) { throw 'entry size' }
        $total += $entry.Length
        if ($total -gt 128MB) { throw 'expanded size' }
    }
    $buffer = New-Object byte[] 65536
    if ($env:OTTER_CATALOG_VERSION) { Verify-Catalog }
    foreach ($name in $required) {
        $entry = $seen[$name]
        if (!$entry -or $entry.Length -le 0) { throw 'missing payload' }
        $source = $entry.Open()
        try {
            $dest = [IO.File]::Open([IO.Path]::Combine($dir,$name),[IO.FileMode]::CreateNew)
            try {
                while (($n = $source.Read($buffer,0,$buffer.Length)) -gt 0) {
                    if ($dest.Length + $n -gt $entry.Length) { throw 'exceeded declared size' }
                    $dest.Write($buffer,0,$n)
                }
                if ($dest.Length -ne $entry.Length) { throw 'short payload' }
                $dest.Position = 0
                [Console]::Write([BitConverter]::ToString($sha.ComputeHash($dest)).Replace('-',''))
            } finally { $dest.Dispose() }
        } finally { $source.Dispose() }
    }
} finally { if ($archive) { $archive.Dispose() }; $zip.Dispose(); $sha.Dispose() }
"#
);

// Keep each rename on the installation volume. If the EXE cannot be replaced, restore the DLL.
const APPLY: &str = concat!(
    include_str!("app_updater_owner.ps1"),
    r#"
$ErrorActionPreference = 'Stop'
$dir = $env:OTTER_STAGE
$exe = $env:OTTER_EXE
function Payload-Hash($path) {
    if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) { throw 'unsafe payload' }
    $stream = [IO.File]::OpenRead($path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        if ($stream.Length -gt 64MB) { throw 'payload too large' }
        return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','')
    } finally { $stream.Dispose(); $sha.Dispose() }
}
function Check-Payload($path, $expected) {
    if ((Payload-Hash $path) -ne $expected) { throw 'payload changed' }
}
function Start-Otter {
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $exe
    $start.WorkingDirectory = [IO.Path]::GetDirectoryName($exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    if (![Diagnostics.Process]::Start($start)) { throw 'restart failed' }
}
$cleanup = $false
try {
    $parent = Get-Process -Id $env:OTTER_PARENT -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(60000)) { throw 'shutdown timeout' }
    if ([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint) { $cleanup = $false; throw 'unsafe stage' }
    $cleanup = $true
    try {
        $guard = [IO.File]::Open([IO.Path]::Combine($env:OTTER_OWNER_ROOT,'otter.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
        Check-Owner
    } catch {
        Start-Otter
        throw
    }
    $dll = 'otter_live_hover_hook.dll'
    $target = [IO.Path]::Combine([IO.Path]::GetDirectoryName($exe),$dll)
    $source = [IO.Path]::Combine($dir,$dll)
    $backup = [IO.Path]::Combine($dir,'old.dll')
    $newExe = [IO.Path]::Combine($dir,'otter.exe')
    $oldExe = [IO.Path]::Combine($dir,'old.exe')
    Check-Payload $newExe $env:OTTER_EXE_SHA
    Check-Payload $source $env:OTTER_DLL_SHA
    $existed = [IO.File]::Exists($target)
    $previousExe = Payload-Hash $exe
    if ($existed) { $previousDll = Payload-Hash $target }
    $cleanup = $false
    if ($existed) { [IO.File]::Replace($source,$target,$backup) }
    else { [IO.File]::Move($source,$target) }
    $installed = $false
    try {
        [IO.File]::Replace($newExe,$exe,$oldExe)
        $installed = $true
        # Check what was actually installed, after the parent exit wait and both renames.
        Check-Payload $exe $env:OTTER_EXE_SHA
        Check-Payload $target $env:OTTER_DLL_SHA
        Start-Otter
        $cleanup = $true
    } catch {
        # A loader failure is a failed update, too. Preserve backups if restoration itself fails.
        $cleanup = $false
        if ($installed) {
            Check-Payload $oldExe $previousExe
            [IO.File]::Replace($oldExe,$exe,$newExe)
        }
        elseif ([IO.File]::Exists($oldExe)) { throw 'incomplete exe replacement; backups retained' }
        if ($existed) {
            Check-Payload $backup $previousDll
            [IO.File]::Replace($backup,$target,$source)
            Check-Payload $target $previousDll
        }
        else { [IO.File]::Move($target,$source) }
        Check-Payload $exe $previousExe
        $cleanup = $true
        if ($installed) { Start-Otter }
        throw
    }
} finally {
    if ($guard) { $guard.Dispose() }
    if ($cleanup) {
        try { [IO.Directory]::Delete($dir,$true) }
        catch { [Console]::Error.WriteLine('Update stage cleanup deferred') }
    }
}
"#
);

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    fn digest(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    #[test]
    fn update_apply_restores_both_files_on_replace_or_loader_failure_and_launches_local_fixture() {
        let parent = Staged::create(&std::env::temp_dir()).unwrap();
        let special = parent.dir.join("Otter ' & $ 脱机");
        fs::create_dir(&special).unwrap();
        let exe = special.join("installed.exe");
        let dll = special.join("otter_live_hover_hook.dll");
        let system = powershell("")
            .unwrap()
            .get_current_dir()
            .unwrap()
            .join("where.exe");
        for (payload, had_dll, tampered) in [
            (None, true, ""),
            (Some(false), true, ""),
            (Some(false), false, ""),
            (Some(true), true, "exe"),
            (Some(true), true, "dll"),
            (Some(true), true, ""),
        ] {
            let stage = Staged::create(&special).unwrap();
            fs::write(&exe, b"original exe").unwrap();
            if had_dll {
                fs::write(&dll, b"original dll").unwrap();
            } else {
                fs::remove_file(&dll).unwrap();
            }
            fs::write(stage.dir.join("otter_live_hover_hook.dll"), b"new dll").unwrap();
            let source = stage.dir.join("otter.exe");
            match payload {
                Some(true) => {
                    fs::copy(&system, &source).unwrap();
                }
                Some(false) => fs::write(&source, b"invalid exe").unwrap(),
                None => (),
            }
            let exe_sha = digest(&fs::read(&source).unwrap_or_default());
            let dll_sha = digest(b"new dll");
            if tampered == "exe" {
                fs::write(&source, b"altered").unwrap();
            }
            if tampered == "dll" {
                fs::write(stage.dir.join("otter_live_hover_hook.dll"), b"altered").unwrap();
            }
            let status = powershell(APPLY)
                .unwrap()
                .env("OTTER_OWNER_ROOT", &parent.dir)
                .env("OTTER_OWNER_PATHS", "[]")
                .env("OTTER_EXE_SHA", exe_sha)
                .env("OTTER_DLL_SHA", dll_sha)
                .env("OTTER_STAGE", &stage.dir)
                .env("OTTER_EXE", &exe)
                .env("OTTER_PARENT", "2147483647")
                .status()
                .unwrap();
            assert_eq!(
                status.success(),
                payload == Some(true) && tampered.is_empty()
            );
            assert!(!stage.dir.exists());
            if status.success() {
                assert_eq!(fs::read(&exe).unwrap(), fs::read(&system).unwrap());
                assert_eq!(fs::read(&dll).unwrap(), b"new dll");
            } else {
                assert_eq!(fs::read(&exe).unwrap(), b"original exe");
                assert_eq!(dll.exists(), had_dll);
                if had_dll {
                    assert_eq!(fs::read(&dll).unwrap(), b"original dll");
                }
            }
        }
    }

    #[test]
    fn archive_rejects_escape_duplicates_and_missing_dll_and_cleans_cancelled_stage() {
        const BUILD: &str = r#"
        $ErrorActionPreference='Stop'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip=[IO.Compression.ZipFile]::Open([IO.Path]::Combine($env:OTTER_STAGE,'release.zip'),'Create')
        try {
            foreach ($name in @('otter.exe',$env:OTTER_ENTRY,'licenses/x/LICENSE')) {
                $s=$zip.CreateEntry($name).Open()
                $s.WriteByte(42)
                $s.Dispose()
            }
        } finally { $zip.Dispose() }
        "#;
        let parent = Staged::create(&std::env::temp_dir()).unwrap();
        let special = parent.dir.join("Otter ' & $ 脱机");
        fs::create_dir(&special).unwrap();
        for (entry, ok) in [
            ("../escape", false),
            ("otter.exe", false),
            ("otter-native.exe", false),
            ("README.txt", false),
            ("otter_live_hover_hook.dll", true),
        ] {
            let stage = Staged::create(&special).unwrap();
            let path = stage.dir.clone();
            assert!(powershell(BUILD)
                .unwrap()
                .env("OTTER_STAGE", &path)
                .env("OTTER_ENTRY", entry)
                .status()
                .unwrap()
                .success());
            let hash = digest(&fs::read(path.join("release.zip")).unwrap());
            if ok {
                assert!(stage
                    .extract(&digest(b"wrong"), &AtomicBool::new(true), "")
                    .is_err());
                assert!(!path.join(entry).exists());
            }
            let result = stage.extract(&hash, &AtomicBool::new(true), "");
            assert_eq!(result.is_ok(), ok, "{entry}");
            if ok {
                let (exe, dll) = result.unwrap();
                assert_eq!(exe.to_lowercase(), digest(&[42]));
                assert_eq!(exe, dll);
            }
            if ok {
                assert_eq!(fs::read(path.join("otter.exe")).unwrap(), [42]);
                assert_eq!(fs::read(path.join(entry)).unwrap(), [42]);
            }
            assert!(!special.join("escape").exists());
            drop(stage);
            assert!(!path.exists());
        }
    }
}
