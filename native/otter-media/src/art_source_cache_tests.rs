use super::*;
const CHILD_DONE: &str = "cache-child-completed";
struct Fixture {
    base: PathBuf,
    path: PathBuf,
}
impl std::ops::Deref for Fixture {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Ok(path) = self.path.canonicalize() {
            if path.parent() == Some(self.base.as_path()) && path == self.path {
                let result = std::fs::remove_dir_all(path);
                if !std::thread::panicking() {
                    result.expect("remove owned Art cache fixture");
                }
            }
        }
    }
}
fn root() -> Fixture {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
    let native = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap();
    // Keep disposable fixtures in this checkout, independent of developer-machine paths.
    let base = native
        .join("target")
        .join("test-fixtures")
        .join("otter-art-source-cache-tests");
    std::fs::create_dir_all(&base).unwrap();
    assert_eq!(base.canonicalize().unwrap(), base);
    let path = base.join(format!("store-{id:?}"));
    std::fs::create_dir(&path).unwrap();
    Fixture { base, path }
}
#[test]
fn cache_reopens_exact_bytes_without_grant_or_credentials() {
    let root = root();
    let store = Store::new(&root);
    assert!(store.load(&[1; 32]).unwrap().is_none());
    store.put(&[1; 32], b"let value=42;", &|| false).unwrap();
    let cached = Store::new(&root).load(&[1; 32]).unwrap().unwrap();
    assert_eq!(cached.source, b"let value=42;");
    assert_eq!(
        cached.digest,
        format!("{:x}", Sha256::digest(b"let value=42;"))
    );
    assert!(Store::new(&root).load(&[2; 32]).unwrap().is_none());
    assert_eq!(
        std::fs::read_dir(root.join("art-source-cache"))
            .unwrap()
            .count(),
        2
    );
}
#[test]
fn cache_rejects_invalid_source_and_replaces_corruption_atomically() {
    let root = root();
    let store = Store::new(&root);
    for invalid in [vec![], vec![0], vec![255], vec![b'a'; MAX_SOURCE + 1]] {
        assert!(store.put(&[1; 32], &invalid, &|| false).is_err());
    }
    store.put(&[1; 32], b"old;", &|| false).unwrap();
    let file = root.join("art-source-cache").join(name(&[1; 32]));
    for invalid in [vec![], vec![0], vec![255], vec![b'a'; MAX_SOURCE + 1]] {
        std::fs::write(&file, invalid).unwrap();
        assert!(store.load(&[1; 32]).is_err());
    }
    store.put(&[1; 32], b"repaired;", &|| false).unwrap();
    assert_eq!(store.load(&[1; 32]).unwrap().unwrap().source, b"repaired;");
}
#[test]
fn unknown_disk_bytes_and_abandoned_staging_count_against_capacity() {
    let root = root();
    let store = Store::new(&root);
    store.put(&[1; 32], b"keep;", &|| false).unwrap();
    let unknown = root.join("art-source-cache/.abandoned.tmp");
    let file = File::create(&unknown).unwrap();
    file.set_len(MAX_BYTES).unwrap();
    drop(file);
    assert_eq!(
        store.put(&[2; 32], b"new;", &|| false).unwrap_err().kind(),
        io::ErrorKind::OutOfMemory
    );
    assert!(store.load(&[2; 32]).unwrap().is_none());
    assert_eq!(std::fs::metadata(unknown).unwrap().len(), MAX_BYTES);
    assert_eq!(store.load(&[1; 32]).unwrap().unwrap().source, b"keep;");
}
#[test]
fn cache_capacity_lock_and_path_failures_never_evict_existing_content() {
    let root = root();
    let store = Store::new(&root);
    for i in 0..MAX_ENTRIES {
        store.put(&[i as u8; 32], b"0", &|| false).unwrap();
    }
    assert_eq!(
        store.put(&[100; 32], b"1", &|| false).unwrap_err().kind(),
        io::ErrorKind::OutOfMemory
    );
    assert!(store.load(&[100; 32]).unwrap().is_none());
    assert_eq!(store.load(&[1; 32]).unwrap().unwrap().source, b"0");
    store.put(&[0; 32], b"replacement;", &|| false).unwrap();
    assert_eq!(
        store.load(&[0; 32]).unwrap().unwrap().source,
        b"replacement;"
    );
    let (_, lock) = store.lock(false).unwrap();
    assert!(store.load(&[0; 32]).is_err());
    drop(lock);
    assert!(Store::new(Path::new("relative"))
        .put(&[1; 32], b"0", &|| false)
        .is_err());
    let file = root.join("not-a-profile");
    std::fs::write(&file, b"keep").unwrap();
    assert!(Store::new(&file).put(&[1; 32], b"0", &|| false).is_err());
    assert_eq!(std::fs::read(file).unwrap(), b"keep");
}
#[test]
fn cache_cancelled_staging_preserves_old_source_and_cleans_owned_temp() {
    let root = root();
    let store = Store::new(&root);
    store.put(&[1; 32], b"old;", &|| false).unwrap();
    let directory = root.join("art-source-cache");
    let sentinel = directory.join("unrelated");
    std::fs::write(&sentinel, b"keep").unwrap();
    let names = || {
        let mut entries: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort_unstable();
        entries
    };
    let original = names();
    assert_eq!(original.len(), 3);
    let observed = std::cell::Cell::new(false);
    let stopped = || {
        let staged = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap())
            .find(|entry| entry.file_name().to_string_lossy().starts_with(".source-"));
        let Some(staged) = staged else { return false };
        assert_eq!(std::fs::read(staged.path()).unwrap(), b"new;");
        assert_eq!(
            std::fs::read(directory.join(name(&[1; 32]))).unwrap(),
            b"old;"
        );
        observed.set(true);
        true
    };
    let failure = store.put(&[1; 32], b"new;", &stopped).unwrap_err();
    assert_eq!(failure.kind(), io::ErrorKind::Interrupted);
    assert!(observed.get());
    assert_eq!(store.load(&[1; 32]).unwrap().unwrap().source, b"old;");
    assert_eq!(names(), original);
    assert_eq!(std::fs::read(sentinel).unwrap(), b"keep");
}
#[test]
fn cache_persists_into_an_independent_process() {
    let root = root();
    Store::new(&root)
        .put(&[7; 32], b"independent;", &|| false)
        .unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "art_source_cache::tests::cache_child_reader",
            "--exact",
            "--ignored",
            "--test-threads=1",
        ])
        .env("OTTER_ART_CACHE_TEST_ROOT", &root.path)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            assert_eq!(
                std::fs::read(root.join(CHILD_DONE)).unwrap(),
                b"independent;"
            );
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cache child timeout");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
#[test]
#[ignore = "private independent-process cache reader; invoked by parent gate"]
fn cache_child_reader() {
    let root = PathBuf::from(std::env::var_os("OTTER_ART_CACHE_TEST_ROOT").unwrap());
    let source = Store::new(&root).load(&[7; 32]).unwrap().unwrap().source;
    assert_eq!(source, b"independent;");
    std::fs::write(root.join(CHILD_DONE), source).unwrap();
}
