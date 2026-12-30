//! Synthetic catalog only. Show the real modal on a private desktop and print its own HWNDs.
use super::*;
use crate::desktop::{
    modal_bitmap_fixture::{access_language, client_rgb, dialog_pair},
    modal_shell::px,
    strip_theme::modeless,
    workspace_window_fixture, Window,
};
use windows::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};

#[derive(Clone, Copy, PartialEq)]
enum CatalogState {
    Ready,
    Loading,
    Failed,
    Missing,
}

fn catalog() -> Rc<Loaded> {
    super::super::super::tests::catalog(|raw| {
        let arts = raw["capabilities"]["artDefinitions"]
            .as_array_mut()
            .unwrap();
        let base = arts[0].clone();
        arts.clear();
        for (index, label) in [
            "Soft light",
            "Film grain",
            "Color balance",
            "Studio lighting",
            "Illustration",
            "Portrait",
            "Watercolor",
            "Line drawing",
            "Landscape",
            "Oil painting",
            "Sketch",
            "Paper texture",
        ]
        .into_iter()
        .enumerate()
        {
            let mut art = base.clone();
            art["id"] = format!("sample-photo-{index:02}").into();
            art["label"] = label.into();
            art["enabled"] = (index != 1).into();
            arts.push(art);
        }
    })
}

unsafe fn sample(state: CatalogState, action: impl FnOnce(HWND) + 'static) -> Outcome {
    let owner = Window(
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            300,
            200,
            400,
            300,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    );
    let session_end = Rc::new(desktop::session_end::Control::default());
    use desktop::capability_catalog::CatalogError;
    let starts = Cell::new(0);
    let seen = Rc::new(Cell::new(HWND::default()));
    let handle = seen.clone();
    READY.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move |h| {
            handle.set(h);
            let mut affinity = 0;
            GetWindowDisplayAffinity(h, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            assert_region(h);
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetFocus(Some(GetDlgItem(Some(h), SEARCH).unwrap()));
            action(h);
        }))
    });
    let result = show_with(
        owner.0,
        Context {
            initial: Frame {
                catalog: (state == CatalogState::Ready).then(catalog),
                loading: state == CatalogState::Loading,
                failure: (state == CatalogState::Failed).then_some(CatalogError::ConnectionFailed),
            },
            step: &|start| {
                if start {
                    starts.set(starts.get() + 1);
                }
                if start || state == CatalogState::Loading {
                    Frame {
                        loading: true,
                        ..Frame::default()
                    }
                } else if state == CatalogState::Missing {
                    Frame {
                        failure: Some(CatalogError::LoomNotRunning),
                        ..Frame::default()
                    }
                } else {
                    Frame {
                        catalog: Some(catalog()),
                        ..Frame::default()
                    }
                }
            },
            origin: None,
            allowed: &|index| !matches!(index, 1 | 5),
            session_end: &session_end,
            protected: true,
        },
    );
    check_hook();
    assert_eq!(
        starts.get(),
        i32::from(matches!(
            state,
            CatalogState::Missing | CatalogState::Failed
        ))
    );
    let h = seen.get();
    assert!(!IsWindow(Some(h)).as_bool() && !modeless::tracks(h));
    result.unwrap()
}

pub(super) unsafe fn assert_region(h: HWND) {
    let mut bounds = RECT::default();
    GetClientRect(h, &mut bounds).unwrap();
    let d = px(h, 16);
    let expected = CreateRoundRectRgn(0, 0, bounds.right + 1, bounds.bottom + 1, d, d);
    let actual = CreateRectRgn(0, 0, 0, 0);
    let matches = GetWindowRgn(h, actual) != RGN_ERROR && EqualRgn(actual, expected).as_bool();
    let _ = DeleteObject(actual.into());
    let _ = DeleteObject(expected.into());
    assert!(matches, "picker lost the rounded window region");
}

unsafe fn press(h: HWND, edit: HWND, key: VIRTUAL_KEY) {
    assert!(IsDialogMessageW(
        h,
        &MSG {
            hwnd: edit,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        }
    )
    .as_bool());
}

/// Verify the selected state on the composed frame, not only LB_GETCURSEL.
unsafe fn assert_marker(h: HWND, list: HWND, row: usize, disabled: bool) {
    let mut r = RECT::default();
    assert_ne!(
        SendMessageW(
            list,
            LB_GETITEMRECT,
            Some(WPARAM(row)),
            Some(LPARAM(&mut r as *mut _ as isize))
        )
        .0,
        LB_ERR as isize
    );
    let mut point = [POINT {
        x: r.left + px(list, 3),
        y: (r.top + r.bottom) / 2,
    }];
    let _ = MapWindowPoints(Some(list), Some(h), &mut point);
    let (bounds, rgb) = client_rgb(h);
    let i = (point[0].y * bounds.right + point[0].x) as usize * 3;
    let c = desktop::strip_theme::current().colors();
    let ink = if disabled { c.dim } else { c.accent };
    assert_eq!(rgb[i..i + 3], ink.to_be_bytes()[1..]);
}

#[test]
fn art_picker_graphite_keeps_region_scroll_ime_and_selection() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = access_language();
        let result = sample(CatalogState::Ready, |h| {
            let [edit, list, clear, close, status] = [SEARCH, LIST, CLEAR, IDCANCEL.0, STATUS]
                .map(|id| GetDlgItem(Some(h), id).unwrap());
            assert_eq!(text(clear), crate::ui_text::text("art-picker-clear-search"));
            assert_eq!(text(close), crate::ui_text::text("art-picker-close"));
            assert_eq!(SendMessageW(list, LB_GETCOUNT, None, None).0, 12);
            dialog_pair(h, "art-picker-catalog");
            assert_region(h);
            assert_marker(h, list, 0, false);
            SetWindowTextW(edit, w!("sample-photo")).unwrap();
            assert_eq!(
                SendMessageW(list, LB_GETITEMHEIGHT, None, None).0,
                px(list, 44) as isize
            );
            assert_eq!(selected(h), Some(0));
            press(h, edit, VK_DOWN);
            assert_eq!(GetFocus(), edit);
            assert_eq!(selected(h), Some(1));
            command(h, IDOK.0);
            assert!(matches!(*ui(h).result.borrow(), Outcome::Cancel));
            let _ = SetFocus(Some(list));
            dialog_pair(h, "art-picker-disabled");
            assert_eq!(GetFocus(), list);
            assert_eq!(selected(h), Some(1));
            assert_marker(h, list, 1, true);
            let glyph = LPARAM(((px(h, 22) << 16) | px(h, 24)) as isize);
            SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(glyph));
            assert_eq!(GetFocus(), edit);
            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(7)), None);
            SendMessageW(list, LB_SETTOPINDEX, Some(WPARAM(4)), None);
            SendMessageW(edit, WM_IME_STARTCOMPOSITION, None, None);
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(3)));
            dialog_pair(h, "art-picker-search");
            assert_eq!(GetDlgItem(Some(h), LIST).unwrap(), list);
            assert_eq!(GetFocus(), edit);
            assert_eq!(text(edit), "sample-photo");
            assert_eq!(SendMessageW(edit, EM_GETSEL, None, None).0, 1 | (3 << 16));
            assert_eq!(SendMessageW(list, LB_GETTOPINDEX, None, None).0, 4);
            assert_eq!(selected(h), Some(7));
            assert_eq!(ui(h).composing.get(), 1);
            assert_region(h);
            SendMessageW(edit, WM_IME_ENDCOMPOSITION, None, None);
            SendMessageW(edit, WM_KEYUP, Some(WPARAM(VK_RETURN.0 as usize)), None);
            SetWindowTextW(edit, w!("no match")).unwrap();
            assert_eq!(text(status), crate::ui_text::text("art-picker-empty"));
            assert!(IsWindowVisible(status).as_bool() && !IsWindowVisible(list).as_bool());
            dialog_pair(h, "art-picker-empty");
            SendMessageW(clear, BM_CLICK, None, None);
            assert_eq!(GetFocus(), edit);
            assert_eq!(text(edit), "");
            assert!(IsWindowVisible(list).as_bool() && !IsWindowVisible(clear).as_bool());
            assert_eq!(
                SendMessageW(list, LB_GETITEMHEIGHT, None, None).0,
                px(list, 30) as isize
            );
            SetWindowTextW(edit, w!("sample-photo-07")).unwrap();
            assert_eq!(selected(h), Some(7));
            press(h, edit, VK_RETURN);
        });
        assert!(matches!(result, Outcome::Select(7)));
    });
}

#[test]
fn art_picker_graphite_loading_missing_and_failure_actions() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = access_language();
        for (state, name) in [
            (CatalogState::Loading, "art-picker-loading"),
            (CatalogState::Missing, "art-picker-no-loom"),
            (CatalogState::Failed, "art-picker-failed"),
        ] {
            let result = sample(state, move |h| {
                let [status, refresh, close, list] =
                    [STATUS, REFRESH, IDCANCEL.0, LIST].map(|id| GetDlgItem(Some(h), id).unwrap());
                let settings = GetDlgItem(Some(h), SETTINGS).unwrap();
                let tick = || {
                    SendMessageW(h, WM_TIMER, Some(WPARAM(loading::TIMER)), None);
                };
                if state == CatalogState::Missing {
                    assert_eq!(text(status), crate::ui_text::text("art-picker-loading"));
                    assert!(!IsWindowEnabled(refresh).as_bool());
                    tick();
                    tick();
                }
                assert_eq!(text(status), crate::ui_text::text(name));
                assert!(IsWindowVisible(status).as_bool() && !IsWindowVisible(list).as_bool());
                assert!(IsWindowVisible(refresh).as_bool());
                assert_eq!(
                    IsWindowEnabled(refresh).as_bool(),
                    state != CatalogState::Loading
                );
                assert_eq!(
                    IsWindowVisible(settings).as_bool(),
                    state != CatalogState::Loading
                );
                let button = match state {
                    CatalogState::Missing => settings,
                    CatalogState::Failed => refresh,
                    _ => close,
                };
                let _ = SetFocus(Some(button));
                dialog_pair(h, name);
                assert_region(h);
                assert_eq!(GetFocus(), button);
                SendMessageW(button, BM_CLICK, None, None);
                if state == CatalogState::Failed {
                    assert!(IsWindowVisible(h).as_bool() && !IsWindowEnabled(refresh).as_bool());
                    assert_eq!(text(status), crate::ui_text::text("art-picker-loading"));
                    command(h, REFRESH);
                    tick();
                    assert!(
                        IsWindowVisible(list).as_bool() && !IsWindowVisible(settings).as_bool()
                    );
                    assert_eq!(SendMessageW(list, LB_GETCOUNT, None, None).0, 12);
                    command(h, IDOK.0);
                }
                assert!(!IsWindowVisible(h).as_bool(), "{name}");
            });
            assert!(
                matches!(
                    (state, result),
                    (CatalogState::Failed, Outcome::Updated(0, _))
                        | (CatalogState::Loading, Outcome::Cancel)
                        | (CatalogState::Missing, Outcome::Settings)
                ),
                "{name}"
            );
        }
    });
}
