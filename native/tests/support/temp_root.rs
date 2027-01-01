//! Shared scratch directory for the host and integration fixtures.
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Component, PathBuf, Prefix},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub(crate) fn test_temp_root() -> PathBuf {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = if manifest.file_name().and_then(|n| n.to_str()) == Some("native") {
        manifest.parent().expect("repository root")
    } else {
        manifest
            .parent()
            .and_then(|parent| parent.parent())
            .expect("repository root")
    };
    let root = repo_root.join(".tmp");
    // Create only the leaf; never follow an existing .tmp junction into another tree.
    match fs::create_dir(&root) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
            panic!("cannot create repository .tmp: {error}")
        }
        _ => {}
    }
    let entry = fs::symlink_metadata(&root).expect("inspect repository .tmp");
    assert!(
        entry.is_dir() && entry.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "repository .tmp must be an ordinary directory"
    );
    root
}

/// A base for tests of product paths that admit only the local C: drive.
pub(crate) fn local_c_temp_root() -> PathBuf {
    // The disposable hosted runner can check out sources on D:.
    let root = if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("OTTER_CI_RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
    {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("runner local app data")).join("Temp")
    } else {
        test_temp_root()
    };
    assert!(
        root.is_absolute()
            && matches!(root.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(disk) if disk.eq_ignore_ascii_case(&b'C'))),
        "fixture requires an absolute C: path"
    );
    root
}

/// Check the resolved destination, then return an ordinary path accepted by the profile CLI.
pub(crate) fn fixture_directory(path: &std::path::Path) -> PathBuf {
    assert!(path.is_absolute());
    let base = test_temp_root();
    let directory = path.canonicalize().expect("resolve fixture directory");
    let relative = directory
        .strip_prefix(base.canonicalize().expect("resolve repository .tmp"))
        .expect("fixture must be under repository .tmp");
    assert!(!relative.as_os_str().is_empty() && directory.is_dir());
    base.join(relative)
}
