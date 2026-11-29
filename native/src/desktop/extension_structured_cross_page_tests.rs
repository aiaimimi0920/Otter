//! The fixture clicks owned controls on a non-input desktop; the only file target
//! is its own new repository-local directory, never the real folder picker.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
thread_local! {
    static CASE: Cell<u8> = const { Cell::new(0) };
    static CURRENT: Cell<bool> = const { Cell::new(true) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
    static COMMITTED: Cell<bool> = const { Cell::new(false) };
}
unsafe fn drive(h: HWND, d: &Dialog<'_>, case: u8) -> Result<()> {
    let grid = GetDlgItem(Some(h), 33)?;
    let csv = GetDlgItem(Some(h), 11)?;
    let click = |id| -> Result<()> {
        SendMessageW(GetDlgItem(Some(h), id)?, BM_CLICK, None, None);
        Ok(())
    };
    let cell = |n: i32, count: i32, msg| -> Result<()> {
        let mut b = RECT::default();
        GetClientRect(grid, &mut b)?;
        let mid = |len| (2 * n + 1) * len / (2 * count);
        let xy = mid(b.right) | (mid(b.bottom) << 16);
        SendMessageW(
            grid,
            msg,
            Some(WPARAM(usize::from(msg == WM_LBUTTONDOWN))),
            Some(LPARAM(xy as isize)),
        );
        Ok(())
    };
    let reverse = case == 1;
    if reverse {
        click(21)?;
        click(22)?;
    }
    let (start, count, end, last) = if reverse { (1, 2, 4, 6) } else { (4, 6, 1, 2) };
    cell(start, count, WM_LBUTTONDOWN)?;
    cell(start, count, WM_LBUTTONUP)?;
    click(25)?;
    click(22)?;
    click(21)?;
    PENDING.set(
        d.sheet.get().corner == Some(if reverse { [7, 7] } else { [4, 4] })
            && !d.sheet.get().ready()
            && !IsWindowEnabled(csv).as_bool(),
    );
    if case == 2 {
        click(2)?;
    } else if case == 3 {
        CURRENT.set(false);
        cell(end, last, WM_LBUTTONDOWN)?;
    } else if case == 4 {
        click(20)?;
        click(20)?;
        if d.sheet.get().corner.is_some()
            || d.sheet.get().range.is_some()
            || d.sheet.get().offset != [0, 0]
        {
            return Err(stale());
        }
        click(2)?;
    } else {
        cell(end, last, WM_LBUTTONDOWN)?;
        let held = !IsWindowEnabled(csv).as_bool();
        cell(end, last, WM_LBUTTONUP)?;
        COMMITTED.set(
            held && IsWindowEnabled(csv).as_bool() && d.sheet.get().range == Some([4, 4, 8, 8]),
        );
        if case == 5 {
            click(2)?;
        } else {
            click(11)?;
        }
    }
    Ok(())
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    let result = proc(h, msg, w, l);
    if msg == WM_INITDIALOG {
        let d = &*(l.0 as *const Dialog);
        if drive(h, d, CASE.get()).is_err() {
            let _ = EndDialog(h, -2);
        }
        let _ = PostMessageW(Some(h), WM_APP, WPARAM(0), LPARAM(0));
    } else if msg == WM_APP {
        let _ = EndDialog(h, -2);
    }
    result
}
#[test]
fn cross_page_corners_commit_identical_csv_only_after_explicit_export() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut g = crate::structured_ocr_export::Grid::new(8, 8).unwrap();
        for r in 0..8 {
            for c in 0..8 {
                g.place(r, c, 1, 1, &format!("={r}:{c}")).unwrap();
            }
        }
        let blocks = [Block::Table(g), Block::Formula("$x$".into())];
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let root = project.join(".tmp").join(format!(
            "f14-corners-{:?}",
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        // Match the folder picker's local drive spelling. The canonical path
        // is for containment checks, not a device-namespace grant request.
        let owned = root.canonicalize().unwrap();
        assert!(owned.starts_with(project.canonicalize().unwrap()));
        for case in [2, 3, 4, 5, 0, 1] {
            CASE.set(case);
            CURRENT.set(true);
            PENDING.set(false);
            COMMITTED.set(false);
            let d = Dialog {
                blocks: &blocks,
                current: &|| CURRENT.get(),
                index: Cell::new(0),
                sheet: Default::default(),
                error: Default::default(),
            };
            let code = DialogBoxIndirectParamW(
                None,
                template().as_ptr().cast(),
                None,
                Some(dialog),
                LPARAM(&d as *const _ as isize),
            );
            assert!(
                PENDING.get(),
                "case {case}: anchor lost or premature export"
            );
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
            if case >= 2 {
                assert_eq!(code, 0);
                assert!(d.sheet.get().range.is_none() && !d.sheet.get().ready());
                assert_eq!(
                    d.error.take().map(|e| e.code()),
                    (case == 3).then_some(E_ABORT)
                );
                assert_eq!(COMMITTED.get(), case == 5);
                continue;
            }
            assert!(COMMITTED.get() && d.error.take().is_none());
            assert_eq!(code, 11);
            publish(
                &blocks[d.index.get()],
                FORMATS[code as usize - 10],
                d.sheet.get().range,
                &root,
                || CURRENT.get(),
            )
            .unwrap();
            let files = std::fs::read_dir(&root)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect::<Vec<_>>();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].extension().unwrap(), "csv");
            let expected="\"'=4:4\",\"'=4:5\",\"'=4:6\",\"'=4:7\"\r\n\"'=5:4\",\"'=5:5\",\"'=5:6\",\"'=5:7\"\r\n\"'=6:4\",\"'=6:5\",\"'=6:6\",\"'=6:7\"\r\n\"'=7:4\",\"'=7:5\",\"'=7:6\",\"'=7:7\"";
            assert_eq!(std::fs::read(&files[0]).unwrap(), expected.as_bytes());
            assert_eq!(
                files[0].canonicalize().unwrap().parent(),
                Some(owned.as_path())
            );
            std::fs::remove_file(&files[0]).unwrap();
        }
        assert_eq!(root.canonicalize().unwrap(), owned);
        std::fs::remove_dir(&root).unwrap();
    });
}
