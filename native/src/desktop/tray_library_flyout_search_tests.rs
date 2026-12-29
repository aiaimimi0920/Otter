//! Native child input and header intents on an isolated desktop. The fixture
//! disables the user's IME, so drive the composition boundary explicitly.
use super::*;
use crate::native_menu::cascade::{side_edit, SidePanel};
use windows::Win32::UI::Controls::{EM_GETLIMITTEXT, EM_GETSEL, EM_REPLACESEL, EM_SETSEL};

#[test]
fn three_headers_keep_their_own_empty_copy_and_open_intent_during_index_refresh() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = desktop::Apartment::new().unwrap();
        let state = State::new(None, false).unwrap();
        let mut panel = Panel::new(&state);
        let zh =
            |key| crate::ui_text::text_for(crate::ui_text::DisplayLanguage::SimplifiedChinese, key);
        for (lib, page, empty, cue, tip) in [
            (
                0,
                Page::History,
                "暂无历史记录",
                "搜索历史…",
                "打开完整历史窗口 (Ctrl+H)",
            ),
            (
                1,
                Page::Recycle,
                "回收站为空",
                "搜索回收站…",
                "打开完整回收站窗口",
            ),
            (
                2,
                Page::Favorites,
                "暂无收藏",
                "搜索收藏夹…",
                "打开完整收藏夹窗口",
            ),
        ] {
            assert_eq!(zh(page.empty(false)), empty);
            assert_eq!(zh(page.empty(true)), "未找到匹配项");
            assert_eq!(zh(page.search()), cue);
            assert_eq!(zh(page.open_tip()), tip);
            let mut m = Model::default();
            m.lib = lib;
            m.dpi = 144;
            let p = POINT {
                x: m.px(325),
                y: m.px(22),
            };
            assert_eq!(m.input(WM_LBUTTONDOWN, 0, p, false), None);
            m.filter();
            let hit = m.input(WM_LBUTTONUP, 0, p, false).unwrap();
            assert_eq!(hit, Hit::Header, "{page:?}");
            panel.action(&mut m, hit).unwrap();
            assert!(matches!(panel.intent.take(), Some(Intent::Open(p)) if p == page));
            assert_eq!(m.input(WM_LBUTTONUP, 0, p, false), None);
        }
    });
}

#[test]
fn search_edit_preserves_ime_candidates_caret_and_surrogates_across_library_switches() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _session = desktop::buffered_paint::Session::new().unwrap();
        let anchor = RECT {
            left: 32,
            top: 32,
            right: 232,
            bottom: 68,
        };
        let mut win = Window::new(anchor, 0, Default::default()).unwrap();
        let mut side = SidePanel::default();
        let edit = win.search.edit;
        let mut class = [0; 8];
        let len = GetClassNameW(edit, &mut class) as usize;
        assert!(String::from_utf16_lossy(&class[..len]).eq_ignore_ascii_case("EDIT"));
        assert_eq!(SendMessageW(edit, EM_GETLIMITTEXT, None, None).0, 256);
        for lib in [0, 1, 2] {
            win.retarget(anchor, lib, Default::default()).unwrap();
            assert_eq!(edit, win.search.edit);
            assert!(IsWindowVisible(edit).as_bool());
            assert_eq!(GetWindowTextLengthW(edit), 0);
            SendMessageW(edit, WM_IME_STARTCOMPOSITION, None, None);
            assert!(side_edit::composing(edit));
            SetWindowTextW(edit, w!("中文🐾")).unwrap();
            win.search.sync(&win, &mut side);
            assert!(win.model.borrow().query.is_empty(), "lib={lib}");
            SendMessageW(edit, WM_IME_ENDCOMPOSITION, None, None);
            assert!(!side_edit::composing(edit));
            assert!(win.search.sync(&win, &mut side));
            assert_eq!(win.model.borrow().query, "中文🐾");
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(2)));
            SendMessageW(
                edit,
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(w!("国").as_ptr() as isize)),
            );
            win.search.sync(&win, &mut side);
            assert_eq!(win.model.borrow().query, "中国🐾");
            SendMessageW(edit, WM_CHAR, Some(WPARAM(1)), None);
            assert_eq!(SendMessageW(edit, EM_GETSEL, None, None).0, 4 << 16);
        }
        win.retarget(anchor, GROUPS_LIB, Default::default())
            .unwrap();
        assert!(!IsWindowVisible(edit).as_bool());
        drop(win);
        assert!(!IsWindow(Some(edit)).as_bool());
    });
}
