//! Actual owned offscreen HWND/EDIT notifications; IME simulates only system-message edges, not manual IME acceptance.
use super::*;
use crate::tile_surface_actions::{tests::Fixture, Kind};
use crate::tile_surface_value::tests::fixture;
use serde_json::{json, Value};
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
fn scene(kind: &str) -> Value {
    json!({"id":"field","type":kind,"layout":{"width":64,"height":64},
    "props":{"value":"source"},"events":{"input":"typing","change":"save"}})
}
fn setup(scene: Value) -> (Fixture, Window) {
    let mut f = fixture(scene);
    let frame = Frame {
        size: crate::tile_wire::Size {
            width: 64,
            height: 64,
        },
        key: f.frame.key.clone(),
        layout: f.frame.layout.clone(),
        images: f.frame.images.clone(),
        arts: f.frame.arts.clone(),
        live_until: None,
    };
    f.job.size = frame.size;
    // The fixture resets initial output without same-key content deduplication; production output-geometry changes use new leases/keys.
    {
        let mut s = f.shared.lock();
        s.frame = Some(Arc::new(frame));
        s.presented_frame = None;
    }
    f.frame = f.shared.lock().frame.clone().unwrap();
    let mut output = crate::tile_tests::output();
    (output.x, output.y, output.width, output.height) = (-30000, -30000, 64, 64);
    let window = Window::new(f.shared.clone(), &output).unwrap();
    // Start this fixture's six-second input lease after HWND/GPU initialization.
    // Do not renew during paint or editing: an expired frame must still reject input.
    {
        let timing = crate::tile_wire::Timing {
            clock_id: f.frame.key.clock.clone(),
            server_time_ms: 1000,
            scenes: Vec::new(),
        };
        let mut s = f.shared.lock();
        let now = Instant::now();
        s.clock.observe(&timing, now, now);
        s.until = Some(now + std::time::Duration::from_secs(6));
    }
    window.tick().unwrap();
    window.tick().unwrap();
    assert!(window.state.painted.get());
    assert!(
        actions::active(&window.state).is_some_and(|frame| Arc::ptr_eq(&frame, &f.frame)),
        "the text fixture must present its own interactive frame, not a black fallback"
    );
    (f, window)
}
fn edit(w: &Window, pixel: [i32; 2]) -> HWND {
    assert!(text::begin(w.hwnd, &w.state, pixel));
    let o = w.state.text.borrow();
    let o = o.as_ref().unwrap();
    o.fields[o.active.as_ref().expect("active field")]
        .session
        .control()
        .hwnd()
        .unwrap()
}
unsafe fn replace(hwnd: HWND, value: &str) {
    SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    let value = windows::core::HSTRING::from(value);
    SendMessageW(
        hwnd,
        EM_REPLACESEL,
        Some(WPARAM(1)),
        Some(LPARAM(value.as_ptr() as isize)),
    );
}
fn events(f: &Fixture) -> Vec<Value> {
    f.shared
        .lock()
        .actions
        .pending
        .iter()
        .filter_map(|c| match &c.kind {
            Kind::Event(e) => Some(e.clone()),
            _ => None,
        })
        .collect()
}
#[test]
fn unicode_notifications_coalesce_then_enter_commits_once_without_changing_scene() {
    otter_desktop_kit::private_desktop::with_private_input_desktop(|| {
        let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
        let (f, w) = setup(scene("input"));
        let source = f.art.snapshot.scene.clone();
        let foreground = unsafe { GetForegroundWindow() };
        let h = edit(&w, [4, 4]);
        for i in 0..100 {
            unsafe {
                replace(h, &format!("中文🙂{i}"));
            }
        }
        assert_eq!(events(&f).len(), 1);
        assert_eq!(events(&f)[0]["payload"]["value"], "中文🙂99");
        unsafe {
            SendMessageW(h, WM_KEYDOWN, Some(WPARAM(13)), None);
            SendMessageW(h, WM_KEYDOWN, Some(WPARAM(13)), None);
        }
        let actual = events(&f);
        assert_eq!(actual.len(), 2);
        assert_eq!(actual[1]["event"], "change");
        assert_eq!(actual[1]["payload"]["value"], "中文🙂99");
        assert_eq!(f.art.snapshot.scene, source);
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        w.tick().unwrap();
        assert_eq!(w.state.text_preview.borrow()[0].value.as_ref(), "中文🙂99");
    });
}
#[test]
fn composition_suppresses_intermediate_events_and_escape_does_not_close_it() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (f, w) = setup(scene("input"));
    let h = edit(&w, [4, 4]);
    unsafe {
        SendMessageW(h, WM_IME_STARTCOMPOSITION, None, None);
        replace(h, "组合🙂");
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(27)), None);
    }
    assert!(events(&f).is_empty());
    assert!(w.state.text.borrow().as_ref().unwrap().active.is_some());
    unsafe {
        SendMessageW(h, WM_IME_ENDCOMPOSITION, None, None);
    }
    let e = events(&f);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["payload"]["value"], "组合🙂");
    unsafe {
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(27)), None);
    }
    assert!(w.state.text.borrow().is_none());
    assert!(events(&f).is_empty());
}
#[test]
fn textarea_normalizes_crlf_and_number_rejects_invalid_then_steps_and_commits() {
    use super::super::keyboard::joint_access::with_modifiers;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, VK_CONTROL, VK_MENU, VK_SHIFT};
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (f, w) = setup(scene("textarea"));
    let h = edit(&w, [4, 4]);
    unsafe {
        replace(h, "第一行\r\n🙂第二行");
        SendMessageW(h, WM_CHAR, Some(WPARAM(13)), None);
    }
    assert!(events(&f).iter().all(|e| e["event"] == "input"));
    assert!(events(&f)[0]["payload"]["value"]
        .as_str()
        .unwrap()
        .starts_with("第一行\n🙂第二行"));
    assert!(text::commit_for_click(&w.state));
    assert_eq!(events(&f).last().unwrap()["event"], "change");
    drop(w);
    let mut n = scene("number");
    n["props"] = json!({"value":"2","min":0,"max":10,"step":2});
    let (f, w) = setup(n);
    let h = edit(&w, [4, 4]);
    unsafe {
        replace(h, "invalid");
    }
    assert!(events(&f).is_empty());
    assert_eq!(
        w.state
            .text
            .borrow()
            .as_ref()
            .unwrap()
            .fields
            .values()
            .next()
            .unwrap()
            .session
            .value(),
        "2"
    );
    assert_eq!(unsafe { GetFocus() }, h);
    // SendMessage creates no keyboard snapshot; explicitly isolate ambient modifiers while preserving the contract that combined keys do not step.
    for modifier in [VK_CONTROL, VK_MENU, VK_SHIFT] {
        with_modifiers(&[modifier], || unsafe {
            SendMessageW(h, WM_KEYDOWN, Some(WPARAM(38)), None);
        });
        assert!(events(&f).is_empty());
    }
    with_modifiers(&[], || unsafe {
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(38)), None);
    });
    let actual = events(&f);
    assert_eq!(actual.len(), 2);
    assert_eq!(actual[0]["payload"]["value"], 4.0);
    assert_eq!(actual[1]["event"], "change");
}
#[test]
fn stale_popup_epoch_is_ignored_and_hide_dpi_freeze_stop_destroy_release_all_fields() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    for case in 0..5 {
        let (f, w) = setup(scene("input"));
        let h = edit(&w, [4, 4]);
        unsafe {
            replace(h, "local");
        }
        let popup = w
            .state
            .text
            .borrow()
            .as_ref()
            .unwrap()
            .popup
            .hwnd()
            .unwrap();
        let epoch =
            unsafe { GetPropW(popup, windows::core::w!("Otter.Tile.Text.Epoch")).0 as usize };
        edit(&w, [4, 4]);
        unsafe {
            SendMessageW(
                w.hwnd,
                text::DISMISS,
                Some(WPARAM(epoch)),
                Some(LPARAM(popup.0 as isize)),
            );
        }
        assert!(w.state.text.borrow().as_ref().unwrap().active.is_some());
        unsafe {
            match case {
                0 => {
                    let _ = ShowWindow(w.hwnd, SW_HIDE);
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
        assert!(
            w.state
                .text
                .borrow()
                .as_ref()
                .is_none_or(|o| o.fields.is_empty()),
            "case {case}"
        );
        drop(w);
        assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
        assert!(!unsafe { IsWindow(Some(popup)) }.as_bool());
    }
}
#[test]
fn close_preparation_failure_keeps_active_draft_and_retries_once() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (f, w) = setup(scene("input"));
    let child = edit(&w, [4, 4]);
    let mut held = Vec::new();
    assert!(text::run(&w.state, |owner| {
        let id = owner.active.clone().unwrap();
        let slot = owner.fields.get_mut(&id).unwrap();
        let s = crate::surface_scene::Scene::parse(&slot.field.anchor.snapshot.scene).unwrap();
        let a = &slot.field.anchor;
        let identity = crate::surface_click_event::Identity {
            instance: &a.view.instance_id,
            attachment: &a.view.attachment_id,
            generation: a.generation,
        };
        for _ in 0..62 {
            let (ticket, _) = slot
                .session
                .prepare_unbound(
                    s.root(),
                    identity,
                    1,
                    crate::surface_input_event::Phase::Input,
                    Some("held"),
                )
                .unwrap()
                .unwrap();
            held.push(ticket);
        }
        slot.session.control().set_text("local")?;
        Ok(())
    }));
    for _ in 0..2 {
        assert!(!text::commit_for_click(&w.state));
        let owner = w.state.text.borrow();
        let owner = owner.as_ref().unwrap();
        let slot = &owner.fields[owner.active.as_ref().expect("active draft")];
        assert_eq!(slot.session.pending(), 62);
        assert_eq!(slot.session.value(), "local");
        assert!(unsafe { IsWindowVisible(child) }.as_bool());
        assert!(events(&f).is_empty());
    }
    assert!(text::run(&w.state, |owner| {
        let id = owner.active.as_ref().unwrap();
        let slot = owner.fields.get_mut(id).unwrap();
        for ticket in held {
            slot.session.cancel(&ticket);
        }
        Ok(())
    }));
    assert!(text::commit_for_click(&w.state));
    assert!(w.state.text.borrow().as_ref().unwrap().active.is_none());
    assert!(!unsafe { IsWindowVisible(child) }.as_bool());
    assert!(text::commit_for_click(&w.state));
    let queued = events(&f);
    assert_eq!(queued.len(), 2);
    assert_eq!(queued[0]["event"], "input");
    assert_eq!(queued[1]["event"], "change");
    assert!(queued
        .iter()
        .all(|event| event["payload"]["value"] == "local"));
}
#[path = "tile_surface_text_form_tests.rs"]
mod forms;
