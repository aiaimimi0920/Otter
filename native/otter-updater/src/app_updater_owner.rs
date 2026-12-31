//! The local desktop owns Otter updates even when Loom's daemon is offline.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf, Prefix},
};

const UNAVAILABLE: &str = "Cannot verify Loom installation";

fn disk(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
}

pub(super) struct Owner {
    pub root: PathBuf,
    pub paths: Vec<PathBuf>,
}

impl Owner {
    pub fn local() -> Result<Self, String> {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(UNAVAILABLE)?);
        if !disk(&local) {
            return Err(UNAVAILABLE.into());
        }
        let mut paths = vec![local.join(r"Programs\Loom\Loom.exe")];
        if let Some(dir) = std::env::var_os("ProgramFiles") {
            paths.push(PathBuf::from(dir).join(r"Loom\Loom.exe"));
        }
        if let Some(exe) = std::env::var_os("LOOM_DESKTOP_EXE") {
            paths.push(PathBuf::from(exe));
        }
        Ok(Self {
            root: local.join(r"Neuro\updates"),
            paths,
        })
    }

    pub fn managed(&self) -> Result<bool, String> {
        self.probe().map_err(|_| UNAVAILABLE.to_string())
    }

    fn probe(&self) -> io::Result<bool> {
        for path in &self.paths {
            if installed(path)? {
                return Ok(true);
            }
        }
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        for (index, entry) in entries.enumerate() {
            if index >= 256 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with("loom-") || !name.ends_with(".path") {
                continue;
            }
            if !entry.file_type()?.is_file() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut text = String::new();
            File::open(entry.path())?
                .take(4097)
                .read_to_string(&mut text)?;
            if text.len() > 4096 || text.contains(['\r', '\n', '\0']) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if installed(Path::new(&text))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn standalone(&self) -> Result<(), String> {
        if self.managed()? {
            return Err("Update managed by Loom".into());
        }
        Ok(())
    }

    pub fn lock(&self) -> Result<File, String> {
        fs::create_dir_all(&self.root).map_err(|_| UNAVAILABLE)?;
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(self.root.join("otter.lock"))
            .map_err(|e| {
                if e.raw_os_error() == Some(32) {
                    "Another Otter update is in progress"
                } else {
                    UNAVAILABLE
                }
            })?;
        self.standalone()?;
        Ok(guard)
    }
}

fn installed(path: &Path) -> io::Result<bool> {
    if !disk(path)
        || !path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Loom.exe"))
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[test]
fn portable_loom_owns_updates_while_stopped_and_releases_after_uninstall() {
    let (_stage, root) = super::Staged::fixture();
    let owner = Owner {
        root: root.clone(),
        paths: vec![],
    };
    let (pending, _) = super::Staged::fixture();
    let guard = pending.retain_lock(owner.lock().unwrap());
    assert!(owner.lock().is_err());
    let record = root.join("loom-a.path");
    let exe = root.join("Loom.exe");
    fs::write(&record, exe.to_str().unwrap()).unwrap();
    assert!(!owner.managed().unwrap());
    fs::write(&exe, b"not running").unwrap();
    assert!(owner.standalone().is_err());
    drop(guard);
    assert!(owner.lock().is_err());
    fs::remove_file(&exe).unwrap();
    drop(owner.lock().unwrap());
    for invalid in [
        "",
        r"relative\Loom.exe",
        r"\\invalid\share\Loom.exe",
        "C:\\other.exe",
    ] {
        fs::write(&record, invalid).unwrap();
        assert!(owner.managed().is_err());
    }
}

#[test]
fn detached_helper_rechecks_registration_before_replacement() {
    let (_stage, root) = super::Staged::fixture();
    let exe = root.join("Loom.exe");
    fs::write(root.join("loom-a.path"), exe.to_str().unwrap()).unwrap();
    let check = || {
        super::stage::powershell(concat!(
            include_str!("app_updater_owner.ps1"),
            "\n$ErrorActionPreference='Stop'; Check-Owner"
        ))
        .unwrap()
        .env("OTTER_OWNER_ROOT", &root)
        .env(
            "OTTER_OWNER_PATHS",
            serde_json::to_string(&[root.join(r"missing\Loom.exe")]).unwrap(),
        )
        .status()
        .unwrap()
        .success()
    };
    assert!(check());
    fs::write(exe, b"not started").unwrap();
    assert!(!check());
}
