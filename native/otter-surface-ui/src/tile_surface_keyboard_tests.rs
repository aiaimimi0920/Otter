//! Actual keyboard/native-child notifications on owned offscreen HWNDs; no SendInput, user-focus changes, or actual profiles.
use super::*;
use crate::tile_surface_actions::{tests::Fixture, Kind as Action};
use serde_json::{json, Value};
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
fn setup(scene: Value) -> (Fixture, Window) {
    let mut f = crate::tile_surface_value::tests::fixture(scene);
    let frame = Arc::new(Frame {
        key: f.frame.key.clone(),
        layout: f.frame.layout.clone(),
        size: Size {
            width: 64,
            height: 64,
        },
        images: f.frame.images.clone(),
        arts: f.frame.arts.clone(),
        live_until: None,
    });
    f.job.size = frame.size;
    f.shared.lock().frame = Some(frame.clone());
    f.shared.lock().presented_frame = None;
    f.frame = frame;
    let mut output = crate::tile_tests::output();
    (output.x, output.y, output.width, output.height) = (-30000, -30000, 64, 64);
    let w = Window::new(f.shared.clone(), &output).unwrap();
    w.tick().unwrap();
    w.tick().unwrap();
    unsafe {
        let _ = SetFocus(Some(w.hwnd));
    }
    (f, w)
}
fn scene() -> Value {
    json!({"id":"root","type":"column","layout":{"width":64,"height":64},"children":[
        {"id":"first","type":"input","layout":{"width":64,"height":20,"minHeight":20},"props":{"value":"source"}},
        {"id":"disabled","type":"button","props":{"disabled":true},"layout":{"width":64,"height":10,"minHeight":10}},
        {"id":"send","type":"button","layout":{"width":64,"height":24,"minHeight":24},"props":{"includeSurfaceValues":true},"events":{"click":"go"}}]})
}
unsafe fn key(hwnd: HWND, msg: u32, key: usize, repeat: bool) {
    SendMessageW(
        hwnd,
        msg,
        Some(WPARAM(key)),
        Some(LPARAM(if repeat { 1 << 30 } else { 0 })),
    );
}
fn focus(w: &Window) -> String {
    w.state
        .keyboard
        .borrow()
        .focus
        .as_ref()
        .unwrap()
        .node
        .clone()
}
fn events(f: &Fixture) -> Vec<Value> {
    f.shared
        .lock()
        .actions
        .pending
        .iter()
        .filter_map(|c| match &c.kind {
            Action::Event(e) => Some(e.clone()),
            _ => None,
        })
        .collect()
}
fn child(w: &Window) -> HWND {
    w.state
        .keyboard_value
        .borrow()
        .as_ref()
        .unwrap()
        .child()
        .unwrap()
}

// Only the owned native control's client area, not the output or the desktop.
unsafe fn sample_control(h: HWND, name: &str, backgrounds: &[u32]) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    let mut r = RECT::default();
    GetClientRect(h, &mut r).unwrap();
    let size = D2D_SIZE_U {
        width: r.right as u32,
        height: r.bottom as u32,
    };
    let dib = crate::software_dib::Bitmap::new(size).unwrap();
    SendMessageW(
        h,
        WM_PRINTCLIENT,
        Some(WPARAM(dib.dc().0 as usize)),
        Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)),
    );
    let mut bytes = vec![0; (size.width * size.height * 4) as usize];
    dib.copy_into(&mut bytes).unwrap();
    assert!(
        backgrounds.iter().any(|c| bytes
            .chunks_exact(4)
            .filter(|p| p[..3] == c.to_le_bytes()[..3])
            .count()
            > bytes.len() / 40),
        "{name}: missing field fill"
    );
    let pixels: Vec<[u8; 4]> = bytes
        .chunks_exact(4)
        .map(|p| p.try_into().unwrap())
        .collect();
    otter_desktop_kit::strip_theme::samples::save_pixels(name, size, &pixels);
}

#[test]
fn tile_graphite_editor_keeps_draft_ime_and_declared_scene_colors() {
    use neuro_mini_ui::theme::Preference;
    use otter_desktop_kit::strip_theme;
    otter_desktop_kit::private_desktop::with_private_input_desktop(|| unsafe {
        let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
        for declared in [false, true] {
            let mut scene = json!({"id":"title","type":"input","layout":{"width":64,"height":32},"props":{"value":"source"},"events":{"input":"preview"}});
            if declared {
                scene["style"] = json!({"background":"#20354a","color":"#ecdaba"});
            }
            let (f, w) = setup(scene.clone());
            navigate(w.hwnd, &w.state, false);
            let h = text::active_child(&w.state);
            let p = GetParent(h).unwrap();
            SendMessageW(h, WM_IME_STARTCOMPOSITION, None, None);
            SendMessageW(h, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            let draft = windows::core::HSTRING::from("湖畔");
            SendMessageW(
                h,
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(draft.as_ptr() as isize)),
            );
            for (mode, suffix) in [(Preference::Light, "light"), (Preference::Dark, "dark")] {
                strip_theme::publish(mode);
                assert!(strip_theme::modeless::tracks(p));
                assert_eq!(text::active_child(&w.state), h);
                assert_eq!(GetFocus(), h);
                let mut buffer = [0; 32];
                let n = GetWindowTextW(h, &mut buffer) as usize;
                assert_eq!(String::from_utf16(&buffer[..n]).unwrap(), "湖畔");
                let (name, bg) = if declared {
                    ("tile-text-scene", 0x20354a)
                } else {
                    ("tile-text", strip_theme::current().colors().field)
                };
                sample_control(h, &format!("{name}-{suffix}"), &[bg]);
                assert!(events(&f).is_empty());
            }
            key(h, WM_KEYDOWN, 27, false);
            assert_eq!(text::active_child(&w.state), h);
            SendMessageW(h, WM_IME_ENDCOMPOSITION, None, None);
            assert_eq!(events(&f).len(), 1);
            assert_eq!(events(&f)[0]["payload"]["value"], "湖畔");
            key(h, WM_KEYDOWN, 27, false);
            assert!(!strip_theme::modeless::tracks(p));
            assert!(w.alive() && events(&f).is_empty());
            assert_eq!(f.art.snapshot.scene, serde_json::to_vec(&scene).unwrap());
        }
    });
}

#[test]
fn tile_graphite_declared_select_and_slider_keep_values_on_theme_change() {
    use neuro_mini_ui::theme::Preference;
    use otter_desktop_kit::strip_theme;
    otter_desktop_kit::private_desktop::with_private_input_desktop(|| unsafe {
        let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
        for (kind, props, expected) in [
            (
                "select",
                json!({"value":"b","options":[{"label":"自然","value":"a"},{"label":"冷调","value":"b"}]}),
                json!("b"),
            ),
            (
                "slider",
                json!({"value":6,"min":0,"max":10,"step":2}),
                json!(6.),
            ),
        ] {
            let (f, w) = setup(
                json!({"id":"field","type":kind,"layout":{"width":64,"height":32},
                "props":props,"style":{"background":"#20354a","color":"#ecdaba"},"events":{"change":"save"}}),
            );
            navigate(w.hwnd, &w.state, false);
            let h = child(&w);
            let p = GetParent(h).unwrap();
            for (mode, suffix) in [(Preference::Light, "light"), (Preference::Dark, "dark")] {
                strip_theme::publish(mode);
                assert!(strip_theme::modeless::tracks(p));
                assert_eq!(child(&w), h);
                assert_eq!(
                    w.state
                        .keyboard_value
                        .borrow()
                        .as_ref()
                        .unwrap()
                        .displayed_value(),
                    expected
                );
                sample_control(h, &format!("tile-{kind}-scene-{suffix}"), &[0x20354a]);
                assert!(events(&f).is_empty());
            }
            key(h, WM_KEYDOWN, 27, false);
            assert!(!strip_theme::modeless::tracks(p));
            assert!(w.alive() && events(&f).is_empty());
        }
    });
}
#[test]
fn tab_edit_to_button_commits_local_draft_and_enter_repeat_does_not_duplicate() {
    otter_desktop_kit::private_desktop::with_private_input_desktop(|| {
        let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
        let foreground = unsafe { GetForegroundWindow() };
        let (f, w) = setup(scene());
        unsafe {
            key(w.hwnd, WM_KEYDOWN, 9, false);
        }
        assert_eq!(focus(&w), "first");
        let h = unsafe { GetFocus() };
        assert_ne!(h, w.hwnd);
        unsafe {
            SendMessageW(h, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            let value = windows::core::HSTRING::from("本地🙂");
            SendMessageW(
                h,
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(value.as_ptr() as isize)),
            );
            key(h, WM_KEYDOWN, 9, false);
        }
        assert_eq!(focus(&w), "send");
        assert_eq!(unsafe { GetFocus() }, w.hwnd);
        unsafe {
            key(w.hwnd, WM_KEYDOWN, 13, false);
            key(w.hwnd, WM_KEYDOWN, 13, true);
            key(w.hwnd, WM_KEYUP, 13, false);
        }
        let e = events(&f);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0]["payload"]["surfaceValues"]["first"], "本地🙂");
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        navigate(w.hwnd, &w.state, true);
        assert_eq!(focus(&w), "first");
        navigate(w.hwnd, &w.state, true);
        assert_eq!(focus(&w), "send");
        assert_eq!(f.art.snapshot.scene, serde_json::to_vec(&scene()).unwrap());
    });
}
#[test]
fn button_space_release_cancels_on_tab_focus_loss_or_snapshot_gap_and_switch_ignores_enter() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    for cancel in 0..3 {
        let (f, w) = setup(
            json!({"id":"b","type":"button","layout":{"width":64,"height":64},"events":{"click":"go"}}),
        );
        navigate(w.hwnd, &w.state, false);
        unsafe {
            key(w.hwnd, WM_KEYDOWN, 32, false);
        }
        match cancel {
            0 => navigate(w.hwnd, &w.state, false),
            1 => unsafe {
                SendMessageW(w.hwnd, WM_KILLFOCUS, None, None);
            },
            _ => {
                f.shared
                    .lock()
                    .unavailable(f.job.generation, &f.job.key, "preparing");
                w.tick().unwrap();
            }
        }
        unsafe {
            key(w.hwnd, WM_KEYUP, 32, false);
        }
        assert!(events(&f).is_empty());
    }
    let (f, w) = setup(
        json!({"id":"switch","type":"switch","layout":{"width":64,"height":64},"props":{"value":false},"events":{"change":"save"}}),
    );
    navigate(w.hwnd, &w.state, false);
    unsafe {
        key(w.hwnd, WM_KEYDOWN, 13, false);
        key(w.hwnd, WM_KEYUP, 13, false);
    }
    assert!(events(&f).is_empty());
    unsafe {
        key(w.hwnd, WM_KEYDOWN, 32, false);
        key(w.hwnd, WM_KEYDOWN, 32, true);
        key(w.hwnd, WM_KEYUP, 32, false);
    }
    assert_eq!(events(&f).len(), 1);
    assert_eq!(events(&f)[0]["payload"]["value"], true);
}
#[test]
fn native_select_arrows_and_slider_page_home_end_use_existing_notifications_and_bounds() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (f, w) = setup(
        json!({"id":"select","type":"select","layout":{"width":64,"height":64},"props":{"value":"a","options":[{"label":"A","value":"a"},{"label":"B","value":"b"}]},"events":{"change":"save"}}),
    );
    navigate(w.hwnd, &w.state, false);
    let h = child(&w);
    unsafe {
        key(h, WM_KEYDOWN, 40, false);
    }
    assert_eq!(events(&f).len(), 1);
    unsafe {
        key(h, WM_KEYDOWN, 38, false);
    }
    assert_eq!(events(&f).len(), 2);
    assert_eq!(events(&f).last().unwrap()["payload"]["value"], "a");
    assert_eq!(events(&f)[0]["payload"]["value"], "b");
    unsafe {
        key(h, WM_KEYDOWN, 40, false);
    }
    assert_eq!(events(&f).len(), 3);
    assert_eq!(events(&f).last().unwrap()["payload"]["value"], "b");
    unsafe {
        key(h, WM_KEYDOWN, 40, false);
    }
    assert_eq!(events(&f).len(), 3);
    drop(w);
    let (f, w) = setup(
        json!({"id":"slider","type":"slider","layout":{"width":64,"height":64},"props":{"value":2,"min":0,"max":10,"step":2},"events":{"input":"preview","change":"save"}}),
    );
    navigate(w.hwnd, &w.state, false);
    let h = child(&w);
    for (step, (key_code, value)) in [(39, 4.), (33, 6.), (35, 10.), (36, 0.)]
        .into_iter()
        .enumerate()
    {
        unsafe {
            key(h, WM_KEYDOWN, key_code, false);
        }
        let e = events(&f);
        assert_eq!(e.len(), 2 * (step + 1), "virtual key {key_code}");
        assert_eq!(e[e.len() - 2]["event"], "input");
        assert_eq!(e[e.len() - 2]["payload"]["value"], value);
        assert_eq!(e.last().unwrap()["event"], "change");
        assert_eq!(e.last().unwrap()["payload"]["value"], value);
    }
    let count = events(&f).len();
    unsafe {
        key(h, WM_KEYDOWN, 36, false);
    }
    assert_eq!(events(&f).len(), count);
}
#[test]
fn value_lifecycle_clears_pending_and_owned_hwnds_without_replaying_late_messages() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    for case in 0..5 {
        let (f, w) = setup(
            json!({"id":"slider","type":"slider","layout":{"width":64,"height":64},"props":{"value":2,"min":0,"max":10,"step":2},"events":{"input":"preview","change":"save"}}),
        );
        navigate(w.hwnd, &w.state, false);
        let h = child(&w);
        let popup = unsafe { GetParent(h).unwrap() };
        unsafe {
            key(h, WM_KEYDOWN, 39, false);
        }
        assert_eq!(events(&f).len(), 2);
        unsafe {
            match case {
                0 => {
                    SendMessageW(w.hwnd, WM_CANCELMODE, None, None);
                }
                1 => {
                    SendMessageW(w.hwnd, WM_DPICHANGED, None, None);
                }
                2 => {
                    f.shared.lock().frozen = true;
                    w.tick().unwrap();
                }
                3 => {
                    f.shared.stop();
                    w.tick().unwrap();
                }
                _ => {
                    DestroyWindow(w.hwnd).unwrap();
                }
            }
        }
        assert!(events(&f).is_empty(), "case {case}");
        assert!(w.state.keyboard.borrow().focus.is_none());
        assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
        assert!(!unsafe { IsWindow(Some(popup)) }.as_bool());
    }
}
#[test]
fn preparation_gap_rolls_native_values_back_and_keeps_only_previously_accepted_intents() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    for scene in [
        json!({"id":"select","type":"select","layout":{"width":64,"height":64},
        "props":{"value":"a","options":[{"label":"A","value":"a"},{"label":"B","value":"b"}]},"events":{"change":"save"}}),
        json!({"id":"slider","type":"slider","layout":{"width":64,"height":64},
        "props":{"value":2,"min":0,"max":10,"step":2},"events":{"input":"preview","change":"save"}}),
    ] {
        let (f, w) = setup(scene);
        navigate(w.hwnd, &w.state, false);
        let h = child(&w);
        let select = focus(&w) == "select";
        unsafe {
            key(h, WM_KEYDOWN, if select { 40 } else { 39 }, false);
        }
        let expected = if select { json!("b") } else { json!(4.) };
        let before = events(&f);
        assert!(!before.is_empty());
        f.shared.lock().presented_frame = None;
        unsafe {
            key(h, WM_KEYDOWN, if select { 38 } else { 39 }, false);
        }
        assert_eq!(events(&f), before);
        assert_eq!(
            w.state
                .keyboard_value
                .borrow()
                .as_ref()
                .unwrap()
                .displayed_value(),
            expected
        );
        w.tick().unwrap();
        assert!(w.state.keyboard_value.borrow().is_some());
        assert_eq!(events(&f), before);
    }
}
#[path = "tile_surface_keyboard_atomic_tests.rs"]
mod atomic;
#[path = "tile_surface_keyboard_cancel_tests.rs"]
mod cancellation;
#[path = "tile_surface_keyboard_fixture_tests.rs"]
mod fixture;
#[path = "tile_surface_scroll_window_tests.rs"]
mod scrolling;
#[path = "tile_surface_keyboard_transfer_tests.rs"]
mod transfer;
