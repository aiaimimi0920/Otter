//! Isolated native preview, selection and clipboard seam.
use super::*;
#[path = "extension_structured_cross_page_tests.rs"]
mod cross_page;
#[path = "extension_structured_header_tests.rs"]
mod headers;
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
#[test]
fn private_grid_resizes_drags_and_exports_only_committed_ranges() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut grid = crate::structured_ocr_export::Grid::new(7, 9).unwrap();
        grid.place(6, 8, 1, 1, "=合成").unwrap();
        let blocks = [Block::Table(grid), Block::Formula("$$合成$$".into())];
        let d = Dialog {
            blocks: &blocks,
            current: &|| true,
            sheet: Default::default(),
            index: Cell::new(0),
            error: Default::default(),
        };
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&d as *const _ as isize),
        )
        .unwrap();
        let _window = Window(h);
        assert!(d.error.take().is_none());
        let child = GetDlgItem(Some(h), 33).unwrap();
        let send = |msg, held, x, y| {
            SendMessageW(child, msg, Some(WPARAM(held)), Some(LPARAM(x | (y << 16))));
        };
        let command = |id| {
            SendMessageW(GetDlgItem(Some(h), id).unwrap(), BM_CLICK, None, None);
        };
        let enabled = || {
            windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                GetDlgItem(Some(h), 11).unwrap(),
            )
            .as_bool()
        };
        use neuro_mini_ui::theme::Preference;
        for (w, height, mode) in [(137, 79, Preference::Light), (253, 149, Preference::Dark)] {
            SetWindowPos(
                child,
                None,
                0,
                0,
                w,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            let (x, y) = ((w - 1) as isize, (height - 1) as isize);
            send(WM_LBUTTONDOWN, 1, x, y);
            assert!(!enabled());
            crate::desktop::strip_theme::publish(mode);
            assert!(!enabled() && !d.sheet.get().ready());
            assert_eq!(d.sheet.get().range, Some([5, 5, 6, 6]));
            send(WM_MOUSEMOVE, 1, 0, 0);
            send(WM_LBUTTONUP, 0, 0, 0);
            assert_eq!(d.sheet.get().range, Some([0, 0, 6, 6]));
            assert!(enabled());
            send(WM_LBUTTONDOWN, 1, 0, 0);
            send(WM_LBUTTONUP, 0, x + 1, y);
            assert!(!enabled());
            command(23);
            assert_eq!(d.sheet.get().range, None);
            assert!(enabled());
            send(WM_LBUTTONDOWN, 1, 0, 0);
            send(windows::Win32::UI::Controls::WM_MOUSELEAVE, 0, 0, 0);
            send(WM_LBUTTONUP, 0, 0, 0);
            assert!(!enabled());
        }
        command(26);
        command(27);
        assert_eq!(d.sheet.get().offset, [6, 6]);
        command(26);
        command(27);
        assert_eq!(d.sheet.get().offset, [0, 0]);
        command(21);
        command(22);
        send(WM_LBUTTONDOWN, 1, 252, 148);
        send(WM_LBUTTONUP, 0, 252, 148);
        assert_eq!(d.sheet.get().range, Some([6, 8, 7, 9]));
        let Block::Table(g) = &blocks[0] else {
            unreachable!()
        };
        assert_eq!(
            g.render(Format::Csv, d.sheet.get().range.unwrap()).unwrap(),
            "\"'=合成\""
        );
        let captured = crate::desktop::clipboard::capture_extension_copy(|| {
            let button = GetDlgItem(Some(h), 24).unwrap();
            let click = || {
                SendMessageW(
                    h,
                    WM_COMMAND,
                    Some(WPARAM(24)),
                    Some(LPARAM(button.0 as isize)),
                );
            };
            click(); // Table has no formula action.
            command(20);
            command(19);
            assert_eq!(d.index.get(), 0);
            command(20);
            assert_eq!(d.sheet.get().range, None);
            SendMessageW(GetDlgItem(Some(h), 32).unwrap(), WM_MOUSEMOVE, None, None);
            SendMessageW(h, WM_COMMAND, Some(WPARAM(24)), None); // No owned button source.
        });
        assert!(captured.is_empty());
        let captured = crate::desktop::clipboard::capture_extension_copy(|| {
            SendMessageW(GetDlgItem(Some(h), 24).unwrap(), BM_CLICK, None, None);
        });
        assert_eq!(
            captured,
            vec!["$$合成$$\0".encode_utf16().collect::<Vec<_>>()]
        );
    });
}
#[test]
fn protected_private_preview_displays_literal_source_and_rejects_revoked_export() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use crate::desktop::modal_bitmap_fixture;
        let _language = modal_bitmap_fixture::access_language();
        let block = [
            Block::Formula("$A&B=合成$".into()),
            Block::Plain("=合成&text".into()),
        ];
        let allowed = Cell::new(true);
        let current = || allowed.get();
        let d = Dialog {
            blocks: &block,
            index: Cell::new(0),
            sheet: Default::default(),
            error: Default::default(),
            current: &current,
        };
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&d as *const _ as isize),
        )
        .unwrap();
        let _window = Window(h);
        assert!(
            d.error.take().is_none(),
            "private preview must confirm display affinity"
        );
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let _ = ShowWindow(h, SW_SHOWNA);
        modal_bitmap_fixture::dialog_pair(h, "structured-formula");
        protected(h).unwrap();
        let mut buf = [0; 64];
        let n = GetDlgItemTextW(h, 32, &mut buf);
        assert_eq!(
            String::from_utf16(&buf[..n as usize]).unwrap(),
            "$A&B=合成$"
        );
        assert!(
            !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                GetDlgItem(Some(h), 11).unwrap()
            )
            .as_bool()
        );
        SendMessageW(GetDlgItem(Some(h), 20).unwrap(), BM_CLICK, None, None);
        modal_bitmap_fixture::dialog_pair(h, "structured-plain");
        protected(h).unwrap();
        let n = GetDlgItemTextW(h, 32, &mut buf);
        assert_eq!(
            String::from_utf16(&buf[..n as usize]).unwrap(),
            "=合成&text"
        );
        for id in [24, 33, 40] {
            assert_eq!(
                GetWindowLongW(GetDlgItem(Some(h), id).unwrap(), GWL_STYLE) as u32 & WS_VISIBLE.0,
                0
            );
        }
        for id in 10..14 {
            assert_eq!(
                windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                    GetDlgItem(Some(h), id).unwrap()
                )
                .as_bool(),
                id == 10
            );
        }
        let disabled_csv = GetDlgItem(Some(h), 11).unwrap();
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(11)),
            Some(LPARAM(disabled_csv.0 as isize)),
        );
        assert!(IsWindow(Some(h)).as_bool() && d.error.take().is_none());
        allowed.set(false);
        SendMessageW(h, WM_COMMAND, Some(WPARAM(10)), None);
        assert_eq!(d.error.take().unwrap().code(), E_ABORT);
        drop(_window);
        assert!(!IsWindow(Some(h)).as_bool());
        assert!(!crate::desktop::strip_theme::modeless::tracks(h));
    })
}
