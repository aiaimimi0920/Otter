//! Fresh test process, explicit pinned scratch profile, no desktop switch.
use super::*;
use crate::{capture_history as history, session_library::MAX_ENTRIES};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

const CHILD: &str = "OTTER_F05_FULL_PROFILE";
const CASE: &str = "desktop::popup_menu::frozen::search::full_profile::full_indices_reopen_in_a_fresh_process_and_filter_twice";
struct Scratch(PathBuf);
pub(in super::super) unsafe fn first_virtual_label(list: HWND) -> Option<String> {
    use windows::Win32::UI::Controls::*;
    let mut label = [0u16; 64];
    let mut item = LVITEMW {
        mask: LVIF_TEXT,
        pszText: windows::core::PWSTR(label.as_mut_ptr()),
        cchTextMax: label.len() as i32,
        ..Default::default()
    };
    let read = SendMessageW(
        list,
        LVM_GETITEMW,
        None,
        Some(LPARAM(&mut item as *mut _ as isize)),
    )
    .0;
    (read != 0).then(|| {
        String::from_utf16_lossy(
            &label[..label.iter().position(|v| *v == 0).unwrap_or(label.len())],
        )
    })
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .canonicalize()
            .unwrap();
        let root = self.0.canonicalize().unwrap();
        assert_eq!(root.parent(), Some(base.as_path()));
        for name in ["history.json", "history.lock", "session.json"] {
            let path = self.0.join(name);
            if path.exists() {
                assert_eq!(path.canonicalize().unwrap().parent(), Some(root.as_path()));
                fs::remove_file(path).unwrap();
            }
        }
        let originals = history::originals::dir(&self.0);
        if originals.exists() {
            let original_root = originals.canonicalize().unwrap();
            assert_eq!(original_root, root.join("history-images"));
            for entry in fs::read_dir(&originals).unwrap() {
                let entry = entry.unwrap();
                assert!(entry.file_type().unwrap().is_file());
                assert_eq!(
                    entry.path().canonicalize().unwrap().parent(),
                    Some(&*original_root)
                );
                fs::remove_file(entry.path()).unwrap();
            }
            fs::remove_dir(originals).unwrap();
        }
        fs::remove_dir(&self.0).unwrap();
    }
}
fn seed(root: &Path) {
    let (mut store, mut data) = history::store::Store::open(root).unwrap();
    let image = crate::image_decode::Image {
        width: 2,
        height: 1,
        pixels: vec![0, 1, 2, 255, 100, 90, 80, 255].into(),
    };
    for i in 0..history::LIMIT {
        data.color(crate::stroke_style::Color(i as u8, 1, 2), 0);
        data.screenshot(history::image::capture(format!("fixture-{i}"), &image, 0).unwrap());
    }
    // Fill the independent byte cap with an inert preserved extension.
    data.extra.insert("pad".into(), "".into());
    let padding = history::MAX_BYTES - serde_json::to_vec(&data).unwrap().len();
    data.extra.insert("pad".into(), "x".repeat(padding).into());
    store.save(&data).unwrap();
    assert_eq!(
        fs::metadata(root.join("history.json")).unwrap().len(),
        history::MAX_BYTES as u64
    );
    let entries: Vec<_> = (0..MAX_ENTRIES).map(|i| {
        let id=format!("source-{i}");
        serde_json::json!({"entryId":format!("entry-{i}"),"sourceStickerId":id,"createdAt":"2026-11-30","snapshot":{"id":id,"x":0,"y":0,"w":240,"h":120,"params":{"note":format!("样本-{i:04}")}}})
    }).collect();
    let bytes = serde_json::to_vec(
        &serde_json::json!({"stickers":[],"links":[],"referenceLibrary":entries}),
    )
    .unwrap();
    crate::session_file_write::Staged::prepare_bytes(
        &root.join("session.json"),
        bytes.into(),
        &AtomicBool::new(false),
    )
    .unwrap()
    .commit_new(&AtomicBool::new(false))
    .unwrap();
}
fn observe(root: &Path, pass: u32) {
    let start = Instant::now();
    let (_store, data) = history::store::Store::open(root).unwrap();
    let history_open = start.elapsed();
    assert_eq!(
        (data.colors.len(), data.screenshots.len()),
        (history::LIMIT, history::LIMIT)
    );
    let (mut colors, mut shots) = (Vec::new(), Vec::new());
    let start = Instant::now();
    for _ in 0..2 {
        data.filter(&Query::new("fixture-23 2×1"), &mut colors, &mut shots);
        assert_eq!((&colors[..], &shots[..]), (&[][..], &[0][..]));
        assert_eq!(data.screenshots[shots[0]].id, "fixture-23");
        data.filter(&Query::new("#170102"), &mut colors, &mut shots);
        assert_eq!((&colors[..], &shots[..]), (&[0][..], &[][..]));
    }
    let history_filters = start.elapsed();
    let start = Instant::now();
    let source = fs::read(root.join("session.json")).unwrap().into();
    let slot = Default::default();
    let mut job = super::super::index::Job::start(&slot, source, None)
        .unwrap()
        .unwrap();
    let [recycle, favorites] = loop {
        if let Some(result) = job.poll() {
            break result;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::yield_now();
    };
    let index_open = start.elapsed();
    assert!(recycle.unwrap().is_empty());
    let entries = favorites.unwrap();
    assert_eq!(entries.len(), MAX_ENTRIES);
    unsafe {
        let h = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Synthetic"),
            WS_OVERLAPPED,
            0,
            0,
            500,
            300,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        controls(h).unwrap();
        let list = GetDlgItem(Some(h), LIST).unwrap();
        let picker = Picker::new(&entries);
        for (text, count, slot) in [
            ("", MAX_ENTRIES, 0),
            ("样本-4095 240", 1, 4095),
            ("missing", 0, 0),
            ("", MAX_ENTRIES, 0),
            ("样本-4095 240", 1, 4095),
        ] {
            SetDlgItemTextW(h, EDIT, &HSTRING::from(text)).unwrap();
            let start = Instant::now();
            picker.refresh(h).unwrap();
            let elapsed = start.elapsed();
            assert_eq!(
                SendMessageW(
                    list,
                    windows::Win32::UI::Controls::LVM_GETITEMCOUNT,
                    None,
                    None
                )
                .0,
                count as isize
            );
            if count != 0 {
                let found = picker.selected(h).unwrap();
                assert_eq!(found, slot);
                assert_eq!(entries[found].id, format!("entry-{slot}"));
            }
            eprintln!(
                "pass={pass} rows={count} refresh_us={}",
                elapsed.as_micros()
            );
        }
        DestroyWindow(h).unwrap();
    }
    eprintln!(
        "pass={pass} history_open_us={} four_history_filters_us={} favorite_read_index_us={}",
        history_open.as_micros(),
        history_filters.as_micros(),
        index_open.as_micros()
    );
}
#[test]
fn full_indices_reopen_in_a_fresh_process_and_filter_twice() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Ok(token) = std::env::var(CHILD) {
        assert_eq!(token.len(), 36);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
        let root = base.join(format!("f05-{token}"));
        let _pins = crate::profile_directory::pin(&root).unwrap();
        crate::desktop::workspace_window_fixture::with_private_input_desktop(move || {
            let _com = crate::desktop::Apartment::new().unwrap();
            for pass in 1..=2 {
                observe(&root, pass);
            }
        });
        return;
    }
    let token = format!("{:?}", unsafe {
        windows::Win32::System::Com::CoCreateGuid().unwrap()
    });
    let path = base.join(format!("f05-{token}"));
    fs::create_dir(&path).unwrap();
    let root = Scratch(path);
    let _pins = crate::profile_directory::pin(&root.0).unwrap();
    seed(&root.0);
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CASE, "--nocapture"])
        .env(CHILD, token)
        .output()
        .unwrap();
    let receipt = String::from_utf8(result.stderr).unwrap();
    eprint!("{receipt}");
    assert!(result.status.success() && receipt.contains("pass=2 history_open_us="));
}
