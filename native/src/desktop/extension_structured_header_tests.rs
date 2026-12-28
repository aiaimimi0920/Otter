//! Drive only owned controls on a private desktop; no input injection or screen readback.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled, SetFocus, VK_SPACE};

unsafe fn label(h: HWND, id: i32) -> String {
    let mut buf = [0; 160];
    let n = GetDlgItemTextW(h, id, &mut buf);
    String::from_utf16(&buf[..n as usize]).unwrap()
}
unsafe fn box_of(h: HWND) -> RECT {
    let mut r = RECT::default();
    GetWindowRect(h, &mut r).unwrap();
    r
}
unsafe fn verify_theme(h: HWND, d: &Dialog<'_>, header: HWND) {
    use crate::desktop::{modal_bitmap_fixture, modal_shell, strip_theme};
    use neuro_mini_ui::theme::{Graphite, Preference};
    let grid = GetDlgItem(Some(h), 33).unwrap();
    let bounds = box_of(grid);
    let _ = SetFocus(Some(header));
    assert_eq!(GetFocus(), header);
    for (preference, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        strip_theme::publish(preference);
        protected(h).unwrap();
        assert_eq!(modal_shell::theme(grid), Some(theme));
        assert_eq!(GetFocus(), header);
        assert_eq!(box_of(grid), bounds);
        assert_eq!(d.sheet.get().range, Some([0, 1, 7, 2]));
        assert!((10..=13).all(|id| IsWindowEnabled(GetDlgItem(Some(h), id).unwrap()).as_bool()));
        let c = theme.colors();
        let (r, rgb) = modal_bitmap_fixture::client_rgb(grid);
        let count = |color: u32| {
            rgb.chunks_exact(3)
                .filter(|p| *p == &color.to_be_bytes()[1..])
                .count()
        };
        assert!(count(c.panel) > rgb.len() / 6, "{suffix}: unselected cells");
        assert!(
            count(c.accent) >= 2 * r.bottom as usize,
            "{suffix}: range outline"
        );
        let tint = modal_shell::aa::mix(c.panel, c.accent, 14, 100);
        assert!(count(tint) > rgb.len() / 36, "{suffix}: selected column");
        modal_bitmap_fixture::print(h, &format!("structured-table-{suffix}"));
    }
}
#[test]
fn logical_headers_select_exact_column_by_mouse_and_space_without_page_bleed() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = crate::desktop::modal_bitmap_fixture::access_language();
        let mut g = crate::structured_ocr_export::Grid::new(7, 8).unwrap();
        for (r, row) in [
            ["项目", "数量", "单位", "单价", "金额", "备注"],
            ["Paper", "10", "包", "12.00", "120.00", "A4"],
            ["Pencil", "8", "支", "2.50", "20.00", "B&W"],
            ["Folder", "5", "个", "5.00", "25.00", "蓝色"],
            ["Tape", "2", "卷", "7.50", "15.00", "透明"],
            ["Total", "25", "", "", "180.00", "合成"],
        ]
        .into_iter()
        .enumerate()
        {
            for (c, text) in row.into_iter().enumerate() {
                if !text.is_empty() {
                    g.place(r, c, 1, 1, text).unwrap();
                }
            }
        }
        g.place(0, 7, 1, 1, "=Synthetic").unwrap();
        g.place(6, 7, 1, 1, "合成").unwrap();
        let blocks = [Block::Table(g), Block::Formula("$$x$$".into())];
        let current = Cell::new(true);
        let d = Dialog {
            blocks: &blocks,
            current: &|| current.get(),
            index: Cell::new(0),
            sheet: Default::default(),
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
        let _ = ShowWindow(h, SW_SHOWNA);
        let child = |id| GetDlgItem(Some(h), id).unwrap();
        let visible = |id| IsWindowVisible(child(id)).as_bool();
        let click = |id| SendMessageW(child(id), BM_CLICK, None, None);
        let header = |col: i64| {
            crate::ui_text::format("ocr-grid-column", &[("column", col.into())]).to_string()
        };
        let grid = box_of(child(33));
        for i in 0..6 {
            let r = box_of(child(40 + i));
            assert!(visible(40 + i) && r.bottom <= grid.top && r.right > r.left);
            assert_eq!(label(h, 40 + i), header(i64::from(i + 1)));
            let middle = (r.left + r.right) / 2;
            assert_eq!((middle - grid.left) * 6 / (grid.right - grid.left), i);
        }
        let b = child(41);
        SendMessageW(b, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(LPARAM(0x30003)));
        assert!(d.sheet.get().range.is_none());
        SendMessageW(b, WM_LBUTTONUP, None, Some(LPARAM(0x30003)));
        assert_eq!(d.sheet.get().range, Some([0, 1, 7, 2]));
        assert!(label(h, 34).contains("1–7 × 2–2"));
        verify_theme(h, &d, b);
        for id in 20..=23 {
            for sender in [None, Some(LPARAM(b.0 as isize))] {
                SendMessageW(h, WM_COMMAND, Some(WPARAM(id)), sender);
                assert_eq!(d.index.get(), 0, "attachment changed for command {id}");
                assert_eq!(d.sheet.get().offset, [0, 0]);
                assert_eq!(d.sheet.get().range, Some([0, 1, 7, 2]));
            }
        }
        click(21);
        click(22);
        assert_eq!(d.sheet.get().range, Some([6, 6, 7, 8]));
        assert_eq!(label(h, 41), header(8));
        assert!(!visible(42));
        let last = box_of(b);
        assert!((last.right - grid.right).abs() <= 1);
        SendMessageW(child(42), BM_CLICK, None, None);
        SendMessageW(h, WM_COMMAND, Some(WPARAM(41)), None); // not from an owned button
        assert_eq!(d.sheet.get().range, Some([6, 6, 7, 8]));
        SetFocus(Some(b)).unwrap();
        SendMessageW(b, WM_KEYDOWN, Some(WPARAM(VK_SPACE.0 as usize)), None);
        SendMessageW(b, WM_KEYUP, Some(WPARAM(VK_SPACE.0 as usize)), None);
        assert_eq!(d.sheet.get().range, Some([0, 7, 7, 8]));
        let Block::Table(g) = &blocks[0] else {
            unreachable!()
        };
        assert_eq!(
            g.render(Format::Tsv, d.sheet.get().range.unwrap()).unwrap(),
            "'=Synthetic\n\n\n\n\n\n合成"
        );
        click(20);
        assert!(!visible(40) && !visible(41));
        SendMessageW(b, BM_CLICK, None, None);
        assert!(d.sheet.get().range.is_none());
        click(20);
        assert_eq!(label(h, 41), header(2));
        assert!(d.sheet.get().range.is_none());
        current.set(false);
        SendMessageW(b, BM_CLICK, None, None);
        assert_eq!(d.error.take().unwrap().code(), E_ABORT);
        assert!(d.sheet.get().range.is_none());
    });
}

unsafe extern "system" fn cancel_after_select(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let r = proc(h, msg, wp, lp);
    if msg == WM_INITDIALOG {
        if let Ok(b) = GetDlgItem(Some(h), 40) {
            SendMessageW(b, BM_CLICK, None, None);
        }
        let d = &*(lp.0 as *const Dialog);
        if d.sheet.get().range == Some([0, 0, 3, 1]) {
            SendMessageW(h, WM_COMMAND, Some(WPARAM(2)), None);
        } else {
            let _ = EndDialog(h, -2);
        }
    }
    r
}
#[test]
fn cancel_after_header_activation_returns_no_export_format() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let blocks = [Block::Table(
            crate::structured_ocr_export::Grid::new(3, 2).unwrap(),
        )];
        let d = Dialog {
            blocks: &blocks,
            current: &|| true,
            index: Cell::new(0),
            sheet: Default::default(),
            error: Default::default(),
        };
        let code = DialogBoxIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(cancel_after_select),
            LPARAM(&d as *const _ as isize),
        );
        assert!(d.error.take().is_none());
        assert!(d.sheet.get().range.is_none() && !d.sheet.get().ready());
        assert_eq!(code, 0);
    });
}
