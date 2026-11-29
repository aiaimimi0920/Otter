//! Exercise the pin export command with only private HWNDs, an isolated profile
//! and synthetic pixels. Compare the failure receipt with the actual files.
use super::*;
use crate::desktop::{self, context_menu, State};
use std::cell::RefCell;
use windows::core::w;
thread_local! {
    static DEST:RefCell<Option<PathBuf>>=const{RefCell::new(None)};
}
unsafe extern "system" fn drive(owner: HWND, _: u32, _: usize, _: u32) {
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
        if GetWindow(hwnd, GW_OWNER).ok().map(|w| w.0 as isize) != Some(param.0)
            || !IsWindowVisible(hwnd).as_bool()
        {
            return true.into();
        }
        if GetDlgItem(Some(hwnd), CONTROL).is_err() || DEST.with_borrow(Option::is_none) {
            eprintln!(
                "synthetic split panel unavailable or rejected: {}",
                super::read_field(hwnd, 201)
            );
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        } else if let Some(dir) = DEST.take() {
            let _ = SetDlgItemTextW(hwnd, CONTROL, w!("1000"));
            let _ = SetDlgItemTextW(hwnd, 107, &HSTRING::from(dir.as_os_str()));
            let _ = SetDlgItemTextW(hwnd, 108, w!("synthetic.png"));
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(1), LPARAM(0));
        }
        false.into()
    }
    let _ = EnumThreadWindows(
        windows::Win32::System::Threading::GetCurrentThreadId(),
        Some(visit),
        LPARAM(owner.0 as isize),
    );
}
#[test]
fn pin_export_panel_splits_flat_pixels_and_reports_exact_partial_commit() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dir = workspace.join(".tmp").join(format!(
            "split-{:?}",
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        assert!(dir
            .canonicalize()
            .unwrap()
            .starts_with(workspace.canonicalize().unwrap()));
        // Nextest process isolation; restore environment for direct binary invocations as well.
        let previous = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
        std::env::set_var("OTTER_NATIVE_PROFILE_DIR", dir.join("profile"));
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Synthetic export owner"),
            WS_POPUP,
            0,
            0,
            16,
            16,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        for (horizontal, conflict) in [(false, true), (true, false)] {
            let (w, h) = if horizontal { (2501, 64) } else { (64, 2501) };
            let canvas =
                desktop::edit_properties::redaction_output_tests::fixture_sized(true, w, h);
            assert_eq!(
                export::dimensions(canvas.image.as_ref().unwrap(), Some(&canvas.editor)).unwrap(),
                (w, h)
            );
            let state = State::new(None, true).unwrap();
            *state.canvas.borrow_mut() = canvas;
            let out = dir.join(if conflict { "collision" } else { "success" });
            std::fs::create_dir(&out).unwrap();
            let part = |i| out.join(format!("synthetic_part{i:02}.png"));
            if conflict {
                std::fs::write(part(2), b"untouched").unwrap();
            }
            DEST.set(Some(out.clone()));
            let timer = SetTimer(Some(owner), 0x5350, 20, Some(drive));
            assert_ne!(timer, 0);
            context_menu::execute(owner, &state, context_menu::EXPORT).unwrap();
            KillTimer(Some(owner), timer).unwrap();
            assert!(DEST.take().is_none());
            let job = state.export.borrow_mut().take().unwrap();
            let result = job.complete();
            let _ = KillTimer(Some(owner), desktop::export_job::EXPORT_TIMER);
            assert!(!out.join("synthetic.png").exists());
            let first = Image::open(&part(1)).unwrap();
            let expected = if horizontal { (1000, 64) } else { (64, 1000) };
            assert_eq!((first.width, first.height), expected);
            let i = (16 * first.width as usize + 16) * 4;
            assert_eq!(&first.pixels[i..i + 4], &[64, 64, 64, 255]);
            assert_eq!(&first.pixels[..4], &[31, 77, 95, 255]);
            if conflict {
                let msg = result.unwrap_err();
                let expected = format(
                    "export-split-part-failed",
                    &[
                        ("count", "1".into()),
                        ("last", part(1).display().to_string().into()),
                        ("path", part(2).display().to_string().into()),
                        ("error", "SYNTHETIC_ERROR".into()),
                    ],
                );
                let (prefix, suffix) = expected.split_once("SYNTHETIC_ERROR").unwrap();
                assert!(msg.starts_with(prefix) && msg.ends_with(suffix), "{msg}");
                assert_eq!(std::fs::read(part(2)).unwrap(), b"untouched");
                assert!(!part(3).exists());
            } else {
                result.unwrap();
                let last = Image::open(&part(3)).unwrap();
                assert_eq!((last.width, last.height), (501, 64));
                assert!(!part(4).exists());
            }
        }
        DestroyWindow(owner).unwrap();
        if let Some(v) = previous {
            std::env::set_var("OTTER_NATIVE_PROFILE_DIR", v)
        } else {
            std::env::remove_var("OTTER_NATIVE_PROFILE_DIR")
        }
        std::fs::remove_dir_all(dir).unwrap();
    })
}
