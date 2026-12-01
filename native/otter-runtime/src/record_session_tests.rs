//! All callbacks use in-memory pixels. A child exits without Rust destructors
//! to distinguish kernel handle cleanup from ordinary Session::drop.
use super::*;
use std::{fs, io::Read, path::PathBuf, process::Command};
use windows::Win32::System::Com::CoCreateGuid;
#[test]
fn early_or_late_record_worker_wake_targets_the_next_slot_not_another_interval() {
    let dir = Directory::new();
    let stop = AtomicBool::new(false);
    for (fps, cases) in [
        (30, [(0, 34), (33, 1), (34, 33), (85, 15)]),
        (60, [(0, 17), (16, 1), (17, 17), (85, 15)]),
    ] {
        let mut s = Session::start(&dir.0, [1, 1], fps, 1000, 65536, 0, &stop).unwrap();
        for (now, wait) in cases {
            s = s
                .tick(now, || Ok(vec![now as u8, 0, 0, 255].into()))
                .unwrap();
            assert_eq!(s.next_wake_ms(), wait, "fps={fps} at {now}");
        }
    }
}
pub(super) struct Directory(pub PathBuf, Vec<fs::File>);
impl Directory {
    pub fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let leases = crate::install_file_leases::shared_directories(root).unwrap();
        let id = unsafe { CoCreateGuid() }.unwrap();
        let path = root.join(format!("record-fixture-{id:?}"));
        fs::create_dir(&path).unwrap();
        Self(path, leases)
    }
    pub fn count(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        // Remove only our empty direct child; never recurse or clean unknown files.
        assert!(!self.1.is_empty());
        fs::remove_dir(&self.0).unwrap();
    }
}
fn color(r: u8) -> io::Result<Pixels> {
    Ok(vec![17, 31, r, 255].into())
}
#[test]
fn worker_skips_before_readback_excludes_pause_and_preserves_delayed_slots() {
    let dir = Directory::new();
    let stop = AtomicBool::new(false);
    for fps in [15, 30, 60] {
        let mut s = Session::start(&dir.0, [1, 1], fps, 1000, 4096, 5000, &stop).unwrap();
        s = s.tick(5000, || color(1)).unwrap();
        s = s.tick(5001, || panic!("throttled producer")).unwrap();
        s = s.tick_if(5090, || Ok(None)).unwrap(); // pause arrived during readback
        assert_eq!(s.admitted_frames(), 1);
        s = s.pause(5100, true).unwrap();
        s = s.tick(5300, || panic!("paused producer")).unwrap();
        s = s.pause(5400, false).unwrap();
        s = s.tick(5500, || color(2)).unwrap();
        assert!(s.staged_bytes() > 44 && s.staged_bytes() < 4096);
        s = s.tick(8000, || panic!("past deadline")).unwrap();
        assert!(s.at_limit());
        assert_eq!((s.admitted_frames(), s.elapsed_ms()), (2, 1000));
        let mut preview = s.finish(8000).unwrap();
        let mut bytes = Vec::new();
        preview.read_to_end(&mut bytes).unwrap();
        assert_eq!(&bytes[8..12], b"WEBP");
        let mut holds = Vec::new();
        let mut pos = 12;
        while pos < bytes.len() {
            let n = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            if &bytes[pos..pos + 4] == b"ANMF" {
                let p = pos + 20;
                holds.push(u32::from_le_bytes([
                    bytes[p],
                    bytes[p + 1],
                    bytes[p + 2],
                    0,
                ]));
            }
            pos += 8 + n + n % 2;
        }
        assert_eq!(holds, [200, 800]);
        assert_eq!(dir.count(), 1);
        drop(preview);
        assert_eq!(dir.count(), 0);
    }
}
#[test]
fn cancellation_bad_surface_clock_and_disk_quota_leave_no_artifact() {
    let dir = Directory::new();
    let stop = AtomicBool::new(false);
    let start = |q| Session::start(&dir.0, [1, 1], 30, 2000, q, 100, &stop);
    assert!(start(stage::MAX_BYTES + 1).is_err());
    assert!(start(20).is_err());
    assert!(start(1024).unwrap().tick(99, || panic!("clock")).is_err());
    assert!(start(1024)
        .unwrap()
        .tick(100, || Ok(vec![8, 4, 3, 0].into()))
        .is_err());
    assert!(start(44)
        .unwrap()
        .tick(100, || color(1))
        .unwrap()
        .finish(120)
        .is_err());
    assert!(start(1024).unwrap().finish(100).is_err());
    let s = start(1024).unwrap().tick(100, || color(3)).unwrap();
    stop.store(true, Ordering::Release);
    assert!(s.tick(140, || panic!("cancelled producer")).is_err());
    assert_eq!(dir.count(), 0);
}
#[test]
fn process_exit_without_drop_reclaims_exclusive_recording_file() {
    const CHILD: &str = "OTTER_F11_EXIT_FIXTURE";
    if let Some(name) = std::env::var_os(CHILD) {
        let name = name.to_str().unwrap();
        let id = name.strip_prefix("record-fixture-").unwrap();
        assert_eq!(id.len(), 36);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        let stop = AtomicBool::new(false);
        let _live = Session::start(&path, [1, 1], 30, 2000, 4096, 0, &stop)
            .unwrap()
            .tick(0, || color(9))
            .unwrap();
        let leaf = fs::read_dir(&path).unwrap().next().unwrap().unwrap().path();
        assert!(fs::File::open(leaf).is_err());
        std::process::exit(73);
    }
    let dir = Directory::new();
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "record_session::tests::process_exit_without_drop_reclaims_exclusive_recording_file",
            "--nocapture",
        ])
        .env(CHILD, dir.0.file_name().unwrap())
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(73),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(dir.count(), 0);
}
