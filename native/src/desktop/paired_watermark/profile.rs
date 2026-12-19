//! The only remote write target is the existing same-user export preference.
use super::{Mark, Snapshot};
use crate::desktop::export_job::ExportPreference;
use ring::hmac::{Context, Key};
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Storage::FileSystem::{
            MoveFileExW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        },
        System::Com::CoCreateGuid,
    },
};

const POLICY: &str = "static-export-policy.json";
const LOCK: &str = ".loom-watermark.lock"; // Same deny-share writer lock as Loom's local Tauri command.
const LIMIT: usize = 4096;

pub(crate) fn root() -> Option<PathBuf> {
    let profile = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
    let local = std::env::var_os("LOCALAPPDATA");
    crate::settings_profile::select(None, profile.as_deref(), local.as_deref(), false)
        .ok()??
        .path
        .parent()
        .map(Path::to_owned)
}

fn validate(root: &Path) -> io::Result<()> {
    if root.is_absolute()
        && root.file_name().is_some()
        && matches!(root.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(disk) if disk.eq_ignore_ascii_case(&b'C')))
    {
        Ok(())
    } else {
        Err(io::Error::other(
            "Watermark profile requires the local C: drive",
        ))
    }
}

fn regular(file: &File) -> io::Result<fs::Metadata> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(io::Error::other("Watermark policy is not a regular file"));
    }
    Ok(meta)
}

struct Observation {
    preference: ExportPreference,
    revision: String,
    present: bool,
}

impl Observation {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            revision: self.revision.clone(),
            mark: Mark::from(&self.preference.mark),
        }
    }
}

fn inspect(path: Option<&Path>, revision_key: &Key) -> io::Result<Observation> {
    // The local key also hides information about non-wire policy fields.
    let mut digest = Context::with_key(revision_key);
    let mut bytes = None;
    if let Some(path) = path {
        let opened = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path);
        match opened {
            Ok(file) => {
                let meta = regular(&file)?;
                let mut data = Vec::new();
                file.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
                if data.len() > LIMIT {
                    return Err(io::Error::other("Watermark policy exceeds its limit"));
                }
                digest.update(&[1]);
                digest.update(&meta.creation_time().to_le_bytes());
                digest.update(&meta.last_write_time().to_le_bytes());
                digest.update(&data);
                bytes = Some(data);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    if bytes.is_none() {
        digest.update(&[0]);
    }
    Ok(Observation {
        preference: ExportPreference::decode(bytes.as_deref()).map_err(io::Error::other)?,
        revision: digest
            .sign()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        present: bytes.is_some(),
    })
}

pub(crate) fn read(root: &Path, revision_key: &Key) -> io::Result<Snapshot> {
    validate(root)?;
    let _pins = match crate::profile_directory::pin_existing(root) {
        Ok(pins) => pins,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok(inspect(None, revision_key)?.snapshot())
        }
        Err(e) => return Err(e),
    };
    Ok(inspect(Some(&root.join(POLICY)), revision_key)?.snapshot())
}

#[derive(Debug)]
pub(crate) enum Failure {
    Conflict,
    Rejected,
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        if matches!(error.raw_os_error(), Some(32 | 33)) {
            Self::Conflict
        } else {
            Self::Rejected
        }
    }
}

pub(crate) fn write(
    root: &Path,
    revision_key: &Key,
    expected: &str,
    desired: Mark,
    authorize: impl Fn() -> bool,
) -> Result<Snapshot, Failure> {
    if !desired.valid() || !authorize() {
        return Err(Failure::Rejected);
    }
    validate(root)?;
    let _pins = crate::profile_directory::pin(root)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(root.join(LOCK))?;
    regular(&lock)?;
    let path = root.join(POLICY);
    let before = inspect(Some(&path), revision_key)?;
    if before.revision != expected || before.snapshot().mark == desired {
        return Err(Failure::Conflict);
    }

    struct Template {
        mark: Mark,
        invisible: Option<otter_core::invisible_watermark::Config>,
    }
    impl Serialize for Template {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeStruct;
            let len = 8 + usize::from(self.invisible.is_some());
            let mut s = serializer.serialize_struct("Template", len)?;
            s.serialize_field("enabled", &self.mark.enabled)?;
            s.serialize_field("pattern", &self.mark.pattern)?;
            s.serialize_field("position", &self.mark.position)?;
            s.serialize_field("angle", &self.mark.angle)?;
            s.serialize_field("step", &self.mark.step)?;
            s.serialize_field("size", &self.mark.size)?;
            s.serialize_field("rgb", &self.mark.rgb)?;
            s.serialize_field("opacity", &self.mark.opacity)?;
            if let Some(invisible) = &self.invisible {
                s.serialize_field("invisible", invisible)?;
            }
            s.end()
        }
    }
    #[derive(Serialize)]
    struct Policy {
        watermark: bool,
        template: Template,
    }
    let invisible = before.preference.mark.invisible;
    let mut mark = desired.clone();
    let watermark = std::mem::take(&mut mark.enabled);
    let bytes = otter_core::json_utf8::to_vec(&Policy {
        watermark,
        template: Template {
            mark,
            invisible: (invisible != Default::default()).then_some(invisible),
        },
    })
    .map_err(|_| Failure::Rejected)?;
    let staged = Temp::prepare(root, &bytes)?;
    if inspect(Some(&path), revision_key)?.revision != expected {
        return Err(Failure::Conflict);
    }
    if !authorize() {
        return Err(Failure::Rejected);
    }
    staged.publish(&path, before.present)?;
    let after = inspect(Some(&path), revision_key)?.snapshot();
    if after.mark != desired || after.revision == expected {
        return Err(Failure::Rejected);
    }
    Ok(after)
}

struct Temp(Option<PathBuf>);
impl Temp {
    fn prepare(root: &Path, bytes: &[u8]) -> io::Result<Self> {
        let id = unsafe { CoCreateGuid() }.map_err(io::Error::other)?;
        let path = root.join(format!(".otter-watermark-{id:?}.tmp"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&path)?;
        let stage = Self(Some(path));
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        result?;
        Ok(stage)
    }
    fn publish(mut self, target: &Path, exists: bool) -> io::Result<()> {
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let from = wide(self.0.as_deref().expect("staged watermark"));
        let to = wide(target);
        let mut flags = MOVEFILE_WRITE_THROUGH;
        if exists {
            flags |= MOVEFILE_REPLACE_EXISTING;
        }
        unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), flags) }
            .map_err(|error| io::Error::from_raw_os_error(error.code().0 & 0xffff))?;
        // The name is no longer ours after publication.
        self.0 = None;
        Ok(())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}
