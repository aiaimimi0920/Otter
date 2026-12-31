//! Exact-name image publication under cancellation, replacement and competing writes.
use super::super::{swap_extension, validate_target, worker::Preview, Choice, Format, Source};
use super::*;
use crate::desktop::{export_job::ExportJob, image::Image};
use std::fs;

const NAME: &str = "photo.png";
const OLD: &[u8] = b"earlier export";

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let id = unsafe { CoCreateGuid() }.unwrap();
        let dir = crate::test_temp_root().join(format!("export-overwrite-{id:?}"));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join(NAME)
    }

    fn choice(&self, overwrite: bool) -> Choice {
        let (path, replace) = validate_target(
            self.0.to_str().unwrap(),
            NAME,
            Format::Png,
            false,
            overwrite,
        )
        .unwrap();
        let preview = Preview::new(Source {
            image: Image {
                width: 2,
                height: 2,
                pixels: [32, 76, 255, 255].repeat(4).into(),
            },
            editor: Default::default(),
            style: Default::default(),
            opacity: 1.0,
        });
        Choice {
            split: None,
            replace,
            format: preview.desired,
            draft: preview.draft(),
            path,
        }
    }

    fn only(&self, expected: &[u8]) {
        assert_eq!(fs::read(self.path()).unwrap(), expected);
        assert_eq!(fs::read_dir(&self.0).unwrap().count(), 1);
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(crate::temp_root::fixture_directory(&self.0)).unwrap();
    }
}

#[test]
fn collisions_preserve_the_requested_name_and_never_authorize_pages() {
    let dir = Folder::new();
    fs::write(dir.path(), OLD).unwrap();
    for (name, ext, expected) in [
        ("photo.jpg", "png", NAME),
        (NAME, "png", NAME),
        ("photo.JPEG", "jpg", "photo.JPEG"),
    ] {
        assert_eq!(
            swap_extension(name, ext, &dir.0, "fallback"),
            expected,
            "{name}"
        );
    }
    let select =
        |split, allow| validate_target(dir.0.to_str().unwrap(), "photo", Format::Png, split, allow);
    assert_eq!(
        select(false, false).err(),
        Some(text("export-overwrite-exists"))
    );
    for allow in [false, true] {
        let (base, replace) = select(true, allow).unwrap();
        assert_eq!(base, dir.path());
        assert!(replace.is_none(), "split overwrite={allow}");
    }
    dir.only(OLD);
}

#[test]
fn explicit_overwrite_locks_the_original_and_commits_the_exact_draft() {
    for old in [OLD, b"".as_slice()] {
        let dir = Folder::new();
        fs::write(dir.path(), old).unwrap();
        let choice = dir.choice(true);
        assert!(fs::write(dir.path(), b"changed").is_err());
        assert!(fs::rename(dir.path(), dir.0.join("moved.png")).is_err());
        dir.only(old);
        let expected = choice.draft.encode(&AtomicBool::new(false)).unwrap();
        assert!(
            matches!(choice.commit().unwrap(), Outcome::Published(path, (2,2), false) if path == dir.path())
        );
        dir.only(&expected);
    }
}

#[test]
fn absent_at_confirmation_never_replaces_a_late_writer() {
    for overwrite in [false, true] {
        for competing in [false, true] {
            let dir = Folder::new();
            let choice = dir.choice(overwrite);
            let encoded = choice.draft.encode(&AtomicBool::new(false)).unwrap();
            if competing {
                fs::write(dir.path(), OLD).unwrap();
            }
            assert_eq!(
                choice.commit().is_err(),
                competing,
                "overwrite={overwrite} competing={competing}"
            );
            dir.only(if competing { OLD } else { &encoded });
        }
    }
}

#[test]
fn overwrite_rejects_invalid_names_active_writers_and_linked_files() {
    let dir = Folder::new();
    fs::write(dir.path(), OLD).unwrap();
    for name in [
        "../photo.png",
        "photo:stream.png",
        "NUL.png",
        "photo.jpg",
        " photo.png",
    ] {
        assert!(
            validate_target(dir.0.to_str().unwrap(), name, Format::Png, false, true).is_err(),
            "{name}"
        );
    }
    let writer = OpenOptions::new().write(true).open(dir.path()).unwrap();
    assert!(Overwrite::capture(&dir.path()).is_err());
    drop(writer);
    // Exercise exactly the production handle-information predicate even when a
    // restricted worker is not allowed to create a second NTFS directory entry.
    for (links, accepted) in [(0, false), (1, true), (2, false), (u32::MAX, false)] {
        let info = BY_HANDLE_FILE_INFORMATION {
            nNumberOfLinks: links,
            ..Default::default()
        };
        assert_eq!(single_writable_file(&info), accepted, "links={links}");
    }
    let alias = dir.0.join("other.png");
    match fs::hard_link(dir.path(), &alias) {
        Ok(()) => {
            assert!(Overwrite::capture(&dir.path()).is_err());
            assert_eq!(fs::read(alias).unwrap(), OLD);
        }
        Err(e) if e.raw_os_error() == Some(5) => {
            eprintln!("Native hard-link fixture blocked by access policy: {e}");
            assert!(!alias.exists());
            assert!(Overwrite::capture(&dir.path()).is_ok());
        }
        Err(e) => panic!("Cannot prepare hard-link fixture: {e}"),
    }
    assert_eq!(fs::read(dir.path()).unwrap(), OLD);
}

#[test]
fn cancellation_or_changed_destination_keeps_the_original_and_cleans_staging() {
    let dir = Folder::new();
    fs::write(dir.path(), OLD).unwrap();
    for (path, cancelled) in [(dir.path(), true), (dir.0.join("other.png"), false)] {
        let selected = Overwrite::capture(&dir.path()).unwrap();
        assert!(selected
            .publish(&path, b"new", &AtomicBool::new(cancelled))
            .is_err());
        dir.only(OLD);
    }
    let file = lock_original(&dir.path()).unwrap().unwrap();
    let result = replace(&file, &dir.path(), &dir.0.join("recovery.png"), || {
        assert!(!dir.path().exists());
        Err(io::ErrorKind::Interrupted.into())
    });
    assert!(result.is_err());
    drop(file);
    dir.only(OLD);
}

#[test]
fn competing_publish_preserves_both_files_and_reports_the_recovery_path() {
    let dir = Folder::new();
    fs::write(dir.path(), OLD).unwrap();
    let selected = Overwrite::capture(&dir.path()).unwrap();
    let stage = selected
        .target
        .begin_file()
        .unwrap()
        .stage_bytes(b"ours", &false.into())
        .unwrap();
    let recovery = dir.0.join("recovery.png");
    let error = replace(
        selected.original.as_ref().unwrap(),
        &dir.path(),
        &recovery,
        || {
            fs::write(dir.path(), b"competitor")?;
            stage.commit_exact(Path::new(NAME))
        },
    )
    .unwrap_err();
    drop(selected);
    assert!(error.contains(recovery.to_str().unwrap()), "{error}");
    assert_eq!(fs::read(&recovery).unwrap(), OLD);
    assert_eq!(fs::read(dir.path()).unwrap(), b"competitor");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn retained_backup_warns_once_without_reporting_a_failed_export() {
    let dir = Folder::new();
    fs::write(dir.path(), OLD).unwrap();
    let permissions = fs::metadata(dir.path()).unwrap().permissions();
    let file = lock_original(&dir.path()).unwrap().unwrap();
    let recovery = dir.0.join("recovery.png");
    let outcome = replace(&file, &dir.path(), &recovery, || {
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&recovery, readonly)?;
        fs::write(dir.path(), b"published")
    });
    drop(file);
    fs::set_permissions(&recovery, permissions).unwrap();
    let job = ExportJob::start_with_outcome(move || outcome).unwrap();
    let mut warnings = Vec::new();
    job.complete_with(|msg| warnings.push(msg.to_owned()))
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains(recovery.to_str().unwrap()));
    assert_eq!(fs::read(&recovery).unwrap(), OLD);
    assert_eq!(fs::read(dir.path()).unwrap(), b"published");
}
