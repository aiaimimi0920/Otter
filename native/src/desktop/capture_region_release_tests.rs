//! Owned hidden-HWND regressions for live selection; no desktop capture or system input.
use super::*;

fn screen() -> RECT {
    RECT {
        left: -300,
        top: -100,
        right: 0,
        bottom: 100,
    }
}
fn at(x: isize, y: isize) -> Option<LPARAM> {
    Some(LPARAM(x | (y << 16)))
}
unsafe fn state(hwnd: HWND) -> &'static Selection {
    &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection)
}
unsafe fn cancel(hwnd: HWND) {
    SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
}

#[test]
fn restored_region_is_adjustable_until_enter_and_escape_discards_it() {
    unsafe {
        let monitors = crate::desktop::capture_monitors::snapshot().unwrap();
        let [l, t, r, b] = monitors[0];
        let rect = [l + 10, t + 10, l + 40, t + 30];
        let screen = RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        };
        let last = crate::capture_last_region::Last::new(rect, monitors).unwrap();
        for accept in [true, false] {
            let mut horizontal_shift = 0;
            let result = select_region(screen, vec![], Some(last.clone()), false, |hwnd| {
                let s = state(hwnd);
                s.hud.install(hwnd).unwrap();
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(b'R' as usize)), None);
                assert!(s.adjusting.get() && !s.done.get());
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_RIGHT.0 as usize)), None);
                horizontal_shift = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                    10
                } else {
                    1
                };
                assert_eq!(s.model.get().rect.unwrap().left, 10 + horizontal_shift);
                SendMessageW(
                    hwnd,
                    WM_KEYDOWN,
                    Some(WPARAM(
                        if accept { VK_RETURN } else { VK_ESCAPE }.0 as usize,
                    )),
                    None,
                );
            })
            .unwrap();
            assert_eq!(result.is_some(), accept);
            if let Some(r) = result {
                assert_eq!(
                    [r.left, r.top, r.right, r.bottom],
                    [
                        rect[0] + horizontal_shift,
                        rect[1],
                        rect[2] + horizontal_shift,
                        rect[3]
                    ]
                );
            }
        }
    }
}

#[test]
fn held_arrows_change_only_endpoint_then_mouse_continues_and_releases() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let picked = select_intent(screen(), vec![], None, false, |hwnd| {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(30, 25));
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(130, 75));
            let s = state(hwnd);
            let mut cursor = POINT { x: 130, y: 75 };
            assert!(!bar::step(
                s,
                WPARAM(VK_RIGHT.0 as usize),
                cursor,
                |_| panic!("still moving")
            ));
            s.last_motion.set(Some(
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            ));
            for key in [VK_RIGHT, VK_DOWN] {
                let old = cursor;
                assert!(bar::step(s, WPARAM(key.0 as usize), old, |p| {
                    cursor = p;
                    true
                }));
            }
            assert_eq!(cursor, POINT { x: 131, y: 76 });
            assert_eq!(GetCapture(), hwnd);
            assert_eq!(
                s.model.get().rect.unwrap(),
                RECT {
                    left: 30,
                    top: 25,
                    right: 131,
                    bottom: 76
                }
            );
            assert!(!bar::step(
                s,
                WPARAM(VK_RIGHT.0 as usize),
                POINT { x: 136, y: 76 },
                |_| panic!("moving cursor")
            ));
            assert!(!s.done.get());
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(140, 90));
            SendMessageW(hwnd, WM_LBUTTONUP, None, at(140, 90));
            assert!(s.done.get());
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            picked.0,
            RECT {
                left: -270,
                top: -75,
                right: -160,
                bottom: -10
            }
        );
        let nudged_commit = select_intent(screen(), vec![], None, false, |hwnd| {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(30, 25));
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(130, 75));
            let s = state(hwnd);
            s.last_motion.set(Some(
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            ));
            let mut cursor = POINT { x: 130, y: 75 };
            for key in [VK_RIGHT, VK_DOWN] {
                let old = cursor;
                assert!(bar::step(s, WPARAM(key.0 as usize), old, |p| {
                    cursor = p;
                    true
                }));
            }
            SendMessageW(
                hwnd,
                WM_LBUTTONUP,
                None,
                at(cursor.x as isize, cursor.y as isize),
            );
            assert!(s.done.get());
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            nudged_commit.0,
            RECT {
                left: -270,
                top: -75,
                right: -169,
                bottom: -24
            }
        );
    });
}

#[test]
fn default_release_commits_plain_and_modifier_shortcuts_without_confirmation() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut keys = [0u8; 256];
        SetKeyboardState(&keys).unwrap();
        for (preset, presses, flags, expected) in [
            (None, 1, 0, Intent::QuickAccess),
            (None, 2, 0, Intent::Pin),
            (Some(Intent::QuickAccess), 1, 0, Intent::Pin),
            (Some(Intent::QuickSave), 1, 0, Intent::QuickSave),
            (None, 1, 8, Intent::CopyOnly),
        ] {
            let (selected, _) = window::select_ordinary_test_preset(screen(), preset, |hwnd| {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(30, 25));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(90, 50));
                for _ in 0..presses {
                    for lp in [0, 1 << 30] {
                        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x51)), Some(LPARAM(lp)));
                        assert_eq!(GetCapture(), hwnd);
                        assert!(!state(hwnd).done.get() && state(hwnd).model.get().is_dragging());
                    }
                }
                SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(flags)), at(130, 75));
            })
            .unwrap()
            .unwrap();
            assert_eq!(selected.intent, expected, "preset={preset:?}, Q x{presses}");
            assert_eq!(selected.screen.right - selected.screen.left, 100);
        }
        for (flags, alt, expected_done, expected_intent) in [
            (0usize, false, true, Some(Intent::Pin)),
            (4, false, true, Some(Intent::Pin)),
            (8, false, true, Some(Intent::CopyOnly)),
            (12, false, true, Some(Intent::ExportDialog)),
            (0, true, true, Some(Intent::PinAndEdit)),
        ] {
            keys[VK_MENU.0 as usize] = if alt { 0x80 } else { 0 };
            SetKeyboardState(&keys).unwrap();
            let result = select_intent(screen(), vec![], None, false, |hwnd| {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(30, 25));
                SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(flags)), at(130, 75));
                let s = state(hwnd);
                assert_eq!(s.done.get(), expected_done, "flags={flags} alt={alt}");
                assert_eq!(s.adjusting.get(), !expected_done, "flags={flags} alt={alt}");
                if !s.done.get() {
                    cancel(hwnd);
                }
            })
            .unwrap();
            assert_eq!(
                result.map(|(_, intent)| intent),
                expected_intent,
                "flags={flags} alt={alt}"
            );
        }
        keys[VK_MENU.0 as usize] = 0;
        SetKeyboardState(&keys).unwrap();
    });
}

#[test]
fn delayed_selector_draws_no_ordinary_shortcut_hint_and_returns_only_the_region() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let area = RECT {
            left: 0,
            top: 0,
            right: 960,
            bottom: 320,
        };
        let render = |purpose| {
            let mut painted = 0;
            let result = select_with_targets(area, vec![], vec![], None, false, purpose, |hwnd| {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(60, 110));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(140, 190));
                let state = state(hwnd);
                let bitmap = crate::software_dib::Bitmap::new(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: 960,
                        height: 320,
                    },
                )
                .unwrap();
                paint::render(state.outline.get(), state, bitmap.dc(), &area).unwrap();
                GdiFlush().ok().unwrap();
                painted = bitmap
                    .pixels()
                    .iter()
                    .filter(|pixel| pixel[..3] != [255, 0, 255])
                    .count();
                SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(12)), at(140, 190));
                if purpose == Purpose::Delayed {
                    assert!(!state.done.get() && state.adjusting.get());
                    for k in [0x31, 0x30, 0x0d] {
                        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(k)), None);
                    }
                    assert_eq!(crate::desktop::capture_countdown::SECONDS.get(), 10);
                }
                if !state.done.get() {
                    cancel(hwnd);
                }
            })
            .unwrap()
            .unwrap();
            (result, painted)
        };
        let (ordinary, hint_pixels) = render(Purpose::Ordinary);
        let (delayed, delay_pixels) = render(Purpose::Delayed);
        let (recording, plain_pixels) = render(Purpose::Recording);
        assert_eq!(ordinary.1, Intent::ExportDialog);
        assert_eq!(delayed, (ordinary.0, Intent::Pin, false));
        assert_eq!(delayed, recording);
        assert!(plain_pixels > 0 && hint_pixels > plain_pixels);
        assert_eq!(delay_pixels, plain_pixels);
    });
}

#[test]
fn shift_drag_on_release_selector_previews_without_committing() {
    let rect = select_with(screen(), vec![], false, |hwnd| unsafe {
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(70, 80));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(4)), at(40, 65));
        let selection = state(hwnd);
        assert_eq!(
            selection.preview().unwrap(),
            RECT {
                left: 40,
                top: 50,
                right: 70,
                bottom: 80
            }
        );
        assert!(!selection.done.get());
        SendMessageW(hwnd, WM_KEYUP, Some(WPARAM(VK_SHIFT.0 as usize)), None);
        assert_eq!(selection.preview().unwrap().top, 65);
        assert!(!selection.done.get());
        SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(4)), at(40, 65));
    })
    .unwrap()
    .unwrap();
    assert_eq!(
        rect,
        RECT {
            left: -260,
            top: -50,
            right: -230,
            bottom: -20
        }
    );
}

#[test]
fn transparent_selection_returns_release_bounds_and_destroys_both_layers() {
    let input = Cell::new(HWND::default());
    let outline = Cell::new(HWND::default());
    let result = select_with(screen(), Vec::new(), false, |hwnd| unsafe {
        input.set(hwnd);
        outline.set(state(hwnd).outline.get());
        let mut alpha = 0;
        GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), None).unwrap();
        assert_eq!(alpha, 1);
        let style = GetWindowLongPtrW(outline.get(), GWL_EXSTYLE) as u32;
        assert_ne!(style & WS_EX_TRANSPARENT.0, 0);
        for window in [hwnd, outline.get()] {
            // Check the Shell's actual property name on both HWNDs before their first show.
            assert!(!IsWindowVisible(window).as_bool());
            assert_eq!(GetPropW(window, w!("NonRudeHWND")).0 as usize, 1);
            let mut affinity = 0;
            GetWindowDisplayAffinity(window, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        }
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(20, 30));
        SendMessageW(hwnd, WM_MOUSEMOVE, None, at(100, 80));
        assert!(!state(hwnd).done.get());
        SendMessageW(hwnd, WM_LBUTTONUP, None, at(120, 90));
        assert!(state(hwnd).done.get() && state(hwnd).accepted.get());
        // Terminal state rejects further drag selections/cancellation and still submits the first release rectangle.
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(1, 1));
        SendMessageW(hwnd, WM_LBUTTONUP, None, at(2, 2));
        cancel(hwnd);
    })
    .unwrap()
    .unwrap();
    assert_eq!(
        result,
        RECT {
            left: -280,
            top: -70,
            right: -180,
            bottom: -10
        }
    );
    unsafe {
        assert!(!IsWindow(Some(input.get())).as_bool());
        assert!(!IsWindow(Some(outline.get())).as_bool());
    }
}

#[test]
fn interrupted_and_zero_width_drags_do_not_commit_but_fresh_reverse_drag_does() {
    for message in [WM_CANCELMODE, WM_CAPTURECHANGED, 0] {
        let result = select_with(screen(), vec![screen()], false, |hwnd| unsafe {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(10, 10));
            SendMessageW(hwnd, WM_MOUSEMOVE, None, at(60, 60));
            if message == WM_CAPTURECHANGED {
                ReleaseCapture().unwrap();
            } else if message != 0 {
                SendMessageW(hwnd, message, None, None);
            }
            SendMessageW(hwnd, WM_LBUTTONUP, None, at(10, 80));
            assert!(!state(hwnd).done.get());
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
            assert!(!state(hwnd).done.get());
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(90, 70));
            SendMessageW(hwnd, WM_LBUTTONUP, None, at(50, 40));
            cancel(hwnd);
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            result,
            RECT {
                left: -250,
                top: -60,
                right: -210,
                bottom: -30
            }
        );
    }
}

#[test]
fn cancellation_display_change_and_close_never_return_stale_bounds() {
    for message in [WM_KEYDOWN, WM_RBUTTONDOWN, WM_CLOSE, WM_DISPLAYCHANGE] {
        let result = select_with(screen(), Vec::new(), false, |hwnd| unsafe {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(20, 30));
            SendMessageW(hwnd, WM_MOUSEMOVE, None, at(100, 80));
            SendMessageW(hwnd, message, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
            SendMessageW(hwnd, WM_LBUTTONUP, None, at(120, 90));
        })
        .unwrap();
        assert!(result.is_none());
        unsafe {
            assert!(GetCapture().is_invalid());
        }
    }
}

#[test]
fn click_keeps_window_selection_but_empty_desktop_click_does_not_capture() {
    for window in [false, true] {
        let result = select_with(
            screen(),
            if window { vec![screen()] } else { Vec::new() },
            false,
            |hwnd| unsafe {
                SendMessageW(hwnd, WM_MOUSEMOVE, None, at(20, 30));
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(20, 30));
                SendMessageW(hwnd, WM_LBUTTONUP, None, at(20, 30));
                assert_eq!(state(hwnd).accepted.get(), window);
                cancel(hwnd);
            },
        )
        .unwrap();
        assert_eq!(result, window.then(screen));
    }
}

#[test]
fn invalid_desktop_bounds_never_create_selector() {
    for screen in [
        RECT::default(),
        RECT {
            left: i32::MIN,
            right: i32::MAX,
            ..screen()
        },
    ] {
        assert!(select_with(screen, Vec::new(), false, |_| panic!(
            "Invalid bounds must not create windows"
        ))
        .is_err());
    }
}

#[test]
fn outline_paints_only_decorations_and_keeps_selection_interior_transparent() {
    let result = select_with(screen(), Vec::new(), false, |hwnd| unsafe {
        let bitmap = crate::software_dib::Bitmap::new(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: 300,
                height: 200,
            },
        )
        .unwrap();
        let state = state(hwnd);
        let area = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 200,
        };
        for x in [50, 70] {
            let mut model = state.model.get();
            model.rect = Some(RECT {
                left: x,
                top: 100,
                right: x + 100,
                bottom: 190,
            });
            state.model.set(model);
            paint::render(state.outline.get(), state, bitmap.dc(), &area).unwrap();
            GdiFlush().ok().unwrap();
            assert_eq!(GetPixel(bitmap.dc(), x, 100), paint::KEY);
            assert_eq!(GetPixel(bitmap.dc(), x + 99, 189), paint::KEY);
            assert_eq!(GetPixel(bitmap.dc(), x - 1, 150), COLORREF(0x38ffd9));
            assert_eq!(
                GetPixel(bitmap.dc(), 49, 150),
                if x == 50 {
                    COLORREF(0x38ffd9)
                } else {
                    paint::KEY
                }
            );
        }
        cancel(hwnd);
    })
    .unwrap();
    assert!(result.is_none());
}

#[test]
fn capture_selector_detaches_ime_context_so_z_hotkey_never_opens_composition() {
    let result = select_with(screen(), Vec::new(), false, |hwnd| unsafe {
        assert!(windows::Win32::UI::Input::Ime::ImmGetContext(hwnd).is_invalid());
        state(hwnd).hud.install(hwnd).unwrap();
        assert!(state(hwnd).hud.get().unwrap().is_hidden());
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x5a)), None);
        assert!(!state(hwnd).hud.get().unwrap().is_hidden());
        cancel(hwnd);
    })
    .unwrap();
    assert!(result.is_none());
}
