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
        (
            30,
            [
                (0, 34, 1),
                (33, 1, 1),
                (34, 33, 2),
                (85, 15, 3),
                (185, 15, 4),
            ],
        ),
        (
            60,
            [
                (0, 17, 1),
                (16, 1, 1),
                (17, 17, 2),
                (85, 15, 3),
                (185, 15, 4),
            ],
        ),
    ] {
        let mut s = Session::start(&dir.0, [1, 1], fps, 1000, 65536, 0, &stop).unwrap();
        let mut observed = Vec::new();
        for (now, wait, admitted) in cases {
            s = s
                .tick(now, || {
                    observed.push(now);
                    color(now as u8)
                })
                .unwrap();
            assert_eq!(s.next_wake_ms(), wait, "fps={fps} at {now}");
            assert_eq!(s.admitted_frames(), admitted, "fps={fps} at {now}");
        }
        assert_eq!(observed, [0, cases[2].0, 85, 185], "fps={fps}");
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
#[test]
fn direct_mp4_enforces_quota_cancellation_pause_and_odd_dimensions_with_zero_leftover_files() {
    let dir = Directory::new();
    let stop = AtomicBool::new(false);
    let odd_frame = |r: u8| -> io::Result<Pixels> { Ok([12, 34, r, 255].repeat(63 * 61).into()) };

    // Tiny quota must fail closed and leave no temporary stage file behind.
    let tiny = Session::direct_mp4(&dir.0, [64, 64], 1024, 0, &stop)
        .unwrap()
        .tick(0, || Ok([40, 60, 80, 255].repeat(64 * 64).into()))
        .unwrap();
    assert!(tiny.finish(20).is_err());
    assert_eq!(dir.count(), 0);

    // Pre-cancelled token must reject session creation before staging anything.
    stop.store(true, Ordering::Release);
    assert!(Session::direct_mp4(&dir.0, [63, 61], 1 << 20, 0, &stop).is_err());
    assert_eq!(dir.count(), 0);
    stop.store(false, Ordering::Release);

    // Odd region dimensions and pause/resume exclusion must finalize valid MP4 and clean up on drop.
    let mut s = Session::direct_mp4(&dir.0, [63, 61], 4 << 20, 1000, &stop).unwrap();
    s = s.tick(1000, || odd_frame(10)).unwrap();
    s = s.pause(1020, true).unwrap();
    s = s
        .tick(1300, || panic!("paused direct mp4 producer"))
        .unwrap();
    s = s.pause(1520, false).unwrap();
    s = s.tick(1540, || odd_frame(20)).unwrap();
    s = s.tick(1560, || odd_frame(30)).unwrap();
    assert_eq!((s.admitted_frames(), s.elapsed_ms()), (3, 60));
    let mut preview = s.finish(1560).unwrap();
    assert!(preview.direct_mp4());
    assert!(preview.encoded_len() > 0);
    let mut bytes = Vec::new();
    preview.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes.len() as u64, preview.encoded_len());
    assert_eq!(&bytes[4..8], b"ftyp");
    let mut atoms = Vec::new();
    let mut rest = bytes.as_slice();
    while !rest.is_empty() {
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        assert!((8..=rest.len()).contains(&len));
        atoms.push(&rest[4..8]);
        rest = &rest[len..];
    }
    assert!(atoms.contains(&b"moov".as_slice()) && atoms.contains(&b"mdat".as_slice()));
    assert_eq!(dir.count(), 1);
    drop(preview);
    assert_eq!(dir.count(), 0);
}

#[test]
fn direct_mp4_discards_active_stage_on_cancel_or_nonopaque_frame() {
    for case in ["cancel", "nonopaque"] {
        let dir = Directory::new();
        let stop = AtomicBool::new(false);
        let frame = || [40, 60, 80, 255].repeat(64 * 64).into();
        let session = Session::direct_mp4(&dir.0, [64, 64], 1 << 20, 0, &stop)
            .unwrap()
            .tick(0, || Ok(frame()))
            .unwrap()
            .tick(17, || Ok(frame()))
            .unwrap();
        assert_eq!(session.admitted_frames(), 2, "{case}");
        assert_eq!(dir.count(), 1, "{case}: expected an active stage");
        let (error, expected) = if case == "cancel" {
            stop.store(true, Ordering::Release);
            (session.finish(33).err(), "recording cancelled")
        } else {
            (
                session
                    .tick(34, || Ok([80, 60, 40, 0].repeat(64 * 64).into()))
                    .err(),
                "expected flattened opaque recording surface",
            )
        };
        assert_eq!(error.unwrap().to_string(), expected, "{case}");
        assert_eq!(dir.count(), 0, "{case}: stage must be reclaimed");
    }
}
