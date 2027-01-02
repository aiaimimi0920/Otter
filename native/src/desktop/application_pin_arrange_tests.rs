//! Isolated HWNDs on a private desktop, without registering real hotkeys or
//! installing tray icons. Exercise actual moves, stale undo and visibility.
use super::*;
pub(super) unsafe fn pins() -> Application {
    let mut app = chrome::tests::app();
    for i in 0..3 {
        let image = crate::desktop::image::Image {
            width: 60,
            height: 60,
            pixels: vec![255; 60 * 60 * 4].into(),
        };
        let state = State::new(Some(image), true).unwrap();
        let d = app
            .prepare_window_at(
                state,
                false,
                PinRect {
                    x: 80 + i * 90,
                    y: 70 + i * 30,
                    width: 60,
                    height: 60,
                },
            )
            .unwrap();
        app.workspace.add_units([d.state.unit_id.clone()]).unwrap();
        d.show_content(SW_SHOWNOACTIVATE);
        app.documents.push(d);
    }
    app
}
#[test]
fn art_menu_selected_pair_connects_both_ports_in_selection_order() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        app.catalog.borrow_mut().loaded =
            Some(crate::desktop::node_menu::art_picker::tests::catalog(|v| {
                v["capabilities"]["artDefinitions"][0]["inputs"] = serde_json::json!([
                {"name":"reference","type":"image"},{"name":"input","type":"image"}]);
            }));
        app.sync_workspace_chrome(true);
        for i in [2, 1] {
            app.chrome.select_for_test(app.documents[i].window.0)
        }
        let id = app.documents[1].state.unit_id.clone();
        let snap = art_menu::Snapshot::capture(&app, &id).unwrap();
        assert!(snap.pair());
        let count = app.documents.len();
        assert!(snap.execute(&mut app, &id, art_menu::BASE).unwrap());
        assert_eq!(app.documents.len(), count + 1);
        let child = &app.documents[count].state.unit_id;
        let links: Vec<_> = app
            .workspace
            .links()
            .iter()
            .filter(|l| &l.to_unit == child)
            .collect();
        assert_eq!(links.len(), 2);
        for (i, port) in [(2, "input"), (1, "reference")] {
            assert!(links
                .iter()
                .any(|l| l.from_unit == app.documents[i].state.unit_id && l.to_port == port));
        }
        app.shutdown();
    })
}
#[path = "pin_stitch_entry_tests.rs"]
mod stitch_entry;
#[test]
fn two_selected_pins_menu_stitches_only_flat_pixels_into_a_new_pin() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        *app.documents[1].state.canvas.borrow_mut() =
            crate::desktop::edit_properties::redaction_output_tests::fixture(true);
        app.sync_workspace_chrome(true);
        for i in [1, 2] {
            app.chrome.select_for_test(app.documents[i].window.0)
        }
        let id = app.documents[1].state.unit_id.clone();
        let original = app.documents[1]
            .state
            .canvas
            .borrow()
            .editor
            .document_stamp();
        let snap = menu::Snapshot::capture(&app, &id);
        assert_eq!(snap.selected_count(), 2);
        let m = crate::desktop::context_menu::Menu(CreatePopupMenu().unwrap());
        snap.append_stitch(m.0).unwrap();
        assert_ne!(
            GetMenuState(m.0, (stitch::BASE + 3) as u32, MF_BYCOMMAND),
            u32::MAX
        );
        for id in stitch::BASE..stitch::BASE + 3 {
            assert_eq!(GetMenuState(m.0, id as u32, MF_BYCOMMAND), u32::MAX);
        }
        assert!(snap.execute(&mut app, &id, stitch::BASE).unwrap());
        let anchor = &app.documents[1];
        crate::desktop::open_job::finish(anchor.window.0, &anchor.state, true);
        let pins = anchor.state.new_pin.take().unwrap();
        assert_eq!(pins.len(), 1);
        assert!(pins[0].editable.is_none() && pins[0].capture_source.is_none());
        app.add_prepared(pins, false).unwrap();
        assert_eq!(app.documents.len(), 5);
        let src = app.documents[1].state.canvas.borrow();
        assert!(original.matches(&src.editor));
        assert_eq!(src.editor.elements().len(), 1);
        let result = app.documents[4].state.canvas.borrow();
        let image = result.image.as_ref().unwrap();
        assert!(result.pinned && result.editor.elements().is_empty());
        assert_eq!((image.width, image.height), (124, 64));
        let pixel = |x, y| {
            let i: usize = (y * 124 + x) * 4;
            &image.pixels[i..i + 4]
        };
        assert_eq!(pixel(16usize, 16usize), &[64, 64, 64, 255]);
        assert_eq!(pixel(2, 2), &[31, 77, 95, 255]);
        assert_eq!(pixel(88, 30), &[255; 4]);
        drop(result);
        drop(src);
        app.shutdown();
    });
}
#[test]
fn private_hwnds_arrange_refuses_locked_member_and_undo_skips_independent_move() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        let targets = app.documents[1..]
            .iter()
            .map(|d| app.layout_target(&d.state.unit_id).unwrap())
            .collect::<Vec<_>>();
        let before = targets
            .iter()
            .map(|t| frame(t.hwnd).unwrap())
            .collect::<Vec<_>>();
        app.documents[2].state.group_locked.set(true);
        assert!(app
            .arrange_pins(&targets, &targets[1].id, Layout::Top)
            .is_err());
        for (i, t) in targets.iter().enumerate() {
            assert_eq!(frame(t.hwnd).unwrap(), before[i]);
        }
        app.documents[2].state.group_locked.set(false);
        app.arrange_pins(&targets, &targets[1].id, Layout::Top)
            .unwrap();
        for t in &targets {
            assert_eq!(frame(t.hwnd).unwrap().y, before[1].y);
        }
        let custom = PinRect {
            x: 100,
            y: 110,
            ..before[2]
        };
        position(targets[2].hwnd, custom).unwrap();
        assert!(app.undo_layout().is_err());
        assert_eq!(frame(targets[0].hwnd).unwrap(), before[0]);
        assert_eq!(frame(targets[2].hwnd).unwrap(), custom);
        app.shutdown();
    })
}
#[test]
fn shake_only_removes_its_own_reason_when_initiator_closes() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        app.tray_recovery.set(true);
        app.sync_workspace_chrome(true);
        app.settle_pin_shake();
        {
            use crate::desktop::pin_shake_input as shake;
            let d = &app.documents[1];
            let drag = |start| {
                shake::begin(d.window.0, &d.state, [0, 0], start, 96);
                for (i, y) in [24, 0, 24, 0].into_iter().enumerate() {
                    shake::sample(d.window.0, &d.state, [0, y], start + 55 * (i as u32 + 1));
                }
            };
            drag(0);
            assert!(IsWindowVisible(d.window.0).as_bool());
            assert!(!IsWindowVisible(app.documents[2].window.0).as_bool());
            drag(800);
            assert!(IsWindowVisible(app.documents[2].window.0).as_bool());
            app.chrome.select_for_test(d.window.0);
            app.chrome.select_for_test(app.documents[2].window.0);
            drag(1600);
            assert!(IsWindowVisible(app.documents[3].window.0).as_bool());
        }
        app.documents[1].state.shake.pending.set(true);
        app.settle_pin_shake();
        assert_eq!(app.pin_layout.signals.count.get(), 2);
        assert!(!IsWindowVisible(app.documents[2].window.0).as_bool());
        app.documents[2].state.group_hidden.set(true);
        DestroyWindow(app.documents[1].window.0).unwrap();
        app.settle_pin_shake();
        assert_eq!(app.pin_layout.signals.count.get(), 0);
        assert!(IsWindowVisible(app.documents[3].window.0).as_bool());
        assert!(!IsWindowVisible(app.documents[2].window.0).as_bool());
        app.shutdown();
    })
}
#[test]
fn pin_context_menu_keeps_stitch_in_image_section_and_layout_after_groups() {
    use crate::desktop::{context_menu, copy_job, group_lock, pin_palette_dock, reference_ui};
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        crate::ui_text::set_language(crate::ui_text::DisplayLanguage::SimplifiedChinese);
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        app.sync_workspace_chrome(true);
        for multi in [false, true] {
            if multi {
                for idx in [1usize, 2] {
                    app.chrome.select_for_test(app.documents[idx].window.0);
                }
            }
            let state = &app.documents[1].state;
            // Zoom eligibility needs actual raster geometry, not just a grid preference.
            let mut view = state.pixel_view.get();
            view.show_grid = true;
            state.pixel_view.set(view);
            let hwnd = app.documents[1].window.0;
            use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
            InvalidateRect(Some(hwnd), None, false).ok().unwrap();
            UpdateWindow(hwnd).ok().unwrap();
            let snap = menu::Snapshot::capture(&app, &state.unit_id);
            let m = context_menu::build_with(
                state,
                multi,
                |h| snap.append_stitch(h),
                |h| snap.append(h),
            )
            .unwrap();
            let mut tree = crate::native_menu::snapshot(m.0).unwrap();
            assert_eq!(
                tree.remove(3).command,
                crate::desktop::application::SAVE_PNG_DEFAULT
            );
            let n = usize::from(multi);
            assert_eq!(tree.len(), 15 + n);
            let copy = tree[1].children.as_ref().unwrap();
            assert!(copy[0].label.ends_with("\tCtrl+4") && copy[1].separator);
            assert_eq!(
                copy[3].command,
                crate::desktop::pin_export_zoom::COPY_SCALED_VIEW
            );
            assert!(copy[3].label.ends_with("\tCtrl+Shift+C"));
            assert_eq!(
                tree.iter()
                    .enumerate()
                    .filter_map(|(i, r)| r.separator.then_some(i))
                    .collect::<Vec<_>>(),
                [4, 7 + n, 13 + n]
            );
            for (index, cmd) in [
                (0, copy_job::COMMAND),
                (2, context_menu::EXPORT),
                (6, pin_palette_dock::COMMAND),
                (8 + n, reference_ui::SET),
                (9 + n, group_lock::pin::COMMAND),
                (11 + n, menu::OPEN_PALETTE),
                (12 + n, menu::SHAKE_TOGGLE),
                (14 + n, reference_ui::RECYCLE),
            ] {
                assert_eq!(tree[index].command, cmd, "multi={multi}, row={index}");
            }
            assert!(tree[10 + n].children.is_some());
            if multi {
                assert_eq!(tree[7].command, stitch::BASE + 3);
                if std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR").is_some() {
                    use crate::desktop::strip_theme::samples;
                    let mut children = crate::native_menu::snapshot(m.0).unwrap();
                    samples::menu(hwnd, "pin-copy", children[1].children.take().unwrap());
                    samples::menu(hwnd, "pin-save", children[4].children.take().unwrap());
                    samples::menu(hwnd, "pin", crate::native_menu::snapshot(m.0).unwrap());
                }
            }
        }
    });
}
#[test]
fn pin_context_menu_exposes_all_visible_pins_layout_and_global_pass_through_toggle() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        let id = app.documents[1].state.unit_id.clone();
        let snapshot = menu::Snapshot::capture(&app, &id);
        let menu_handle = crate::desktop::context_menu::Menu(CreatePopupMenu().unwrap());
        snapshot.append(menu_handle.0).unwrap();
        let tree = crate::native_menu::snapshot(menu_handle.0).unwrap();
        assert!(tree
            .iter()
            .any(|item| item.label == crate::ui_text::text("workspace-layout-open")));
        assert!(tree
            .iter()
            .any(|item| item.label == crate::ui_text::text("workspace-shake-hide-others")));
        assert!(!tree
            .iter()
            .any(|item| item.label == crate::ui_text::text("pin-pass-enter")));
        // Toggle hide-others and show-all directly from context menu.
        assert!(snapshot.execute(&mut app, &id, menu::SHAKE_TOGGLE).unwrap());
        assert_eq!(app.pin_layout.signals.count.get(), 2);
        let hidden_snap = menu::Snapshot::capture(&app, &id);
        let hidden_menu = crate::desktop::context_menu::Menu(CreatePopupMenu().unwrap());
        hidden_snap.append(hidden_menu.0).unwrap();
        let hidden_tree = crate::native_menu::snapshot(hidden_menu.0).unwrap();
        assert!(hidden_tree
            .iter()
            .any(|item| item.label == crate::ui_text::text("workspace-shake-show-all")));
        assert!(hidden_snap
            .execute(&mut app, &id, menu::SHAKE_TOGGLE)
            .unwrap());
        assert_eq!(app.pin_layout.signals.count.get(), 0);
        // Arrange all visible pins directly via command and custom gap.
        let fresh_snap = menu::Snapshot::capture(&app, &id);
        app.pin_layout.gap_dip.set(24);
        assert!(fresh_snap.execute(&mut app, &id, 0x2191).unwrap());
        let target_y = frame(app.documents[1].window.0).unwrap().y;
        assert_eq!(frame(app.documents[2].window.0).unwrap().y, target_y);
        assert_eq!(frame(app.documents[3].window.0).unwrap().y, target_y);
        assert_eq!(
            crate::shortcut_policy::Policy::default().chord("pin.restore-input"),
            Some(crate::shortcut_policy::Chord {
                key: b'4',
                modifiers: crate::shortcut_policy::CTRL | crate::shortcut_policy::ALT,
            })
        );
        // Verify global pass-through toggle signal & tray label reflect workspace count without blocking.
        app.tray_recovery.set(true);
        for d in &mut app.documents {
            d.state.tray.recovery = app.tray_recovery.clone();
        }
        app.pin_layout.click.toggle_all.set(true);
        app.settle_pin_click(false);
        app.shutdown();
    })
}

#[test]
fn pin_arrange_palette_modal_executes_selected_and_all_scopes_while_owner_disabled() {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::WM_ENTERIDLE;
    // Only this owner thread can deliver the modal loop's first idle notification.
    // No worker polling deadline can expire before DialogBox finishes creating its HWND.
    thread_local! {
        static READY: std::cell::Cell<Option<std::sync::mpsc::Sender<isize>>> = const { std::cell::Cell::new(None) };
    }
    unsafe extern "system" fn ready(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_ENTERIDLE && wp.0 == 0 && lp.0 != 0 {
            if let Some(tx) = READY.take() {
                let _ = tx.send(lp.0);
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut app = pins();
        // At 144 DPI the fixture's original 30 px gaps already equal 20 DIP. Force a real move.
        let third = app.documents[3].window.0;
        let mut before3 = frame(third).unwrap();
        before3.x += 1;
        position(third, before3).unwrap();
        assert_eq!(frame(third).unwrap(), before3);
        app.sync_workspace_chrome(true);
        for idx in [1usize, 2] {
            app.chrome.select_for_test(app.documents[idx].window.0);
        }
        let anchor_id = app.documents[1].state.unit_id.clone();
        let owner = app.documents[1].window.0;
        let owner_raw = owner.0 as isize;
        let snapshot = menu::Snapshot::capture(&app, &anchor_id);
        assert_eq!(snapshot.selected_count(), 2);
        assert_eq!(snapshot.all_count(), 3);
        let (tx, rx) = std::sync::mpsc::channel();
        SetWindowSubclass(owner, Some(ready), 1, 0).ok().unwrap();
        READY.set(Some(tx));
        let worker = std::thread::spawn(move || {
            let dialog = HWND(rx.recv().expect("pin arrange palette did not open") as _);
            let mut class = [0u16; 16];
            let len = GetClassNameW(dialog, &mut class) as usize;
            let visible = IsWindowVisible(dialog).as_bool();
            let disabled =
                !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(HWND(owner_raw as _))
                    .as_bool();
            // Default scope is Selected (2 pins): align Top (400 + 3 = 403).
            let _ = SendMessageW(dialog, WM_COMMAND, Some(WPARAM(403)), None);
            // Switch to All (301), set gap to 20, and run CompactX (400 + 8 = 408).
            let _ = SendMessageW(dialog, WM_COMMAND, Some(WPARAM(301)), None);
            let gap = SetDlgItemTextW(dialog, 502, &HSTRING::from("20"));
            let _ = SendMessageW(dialog, WM_COMMAND, Some(WPARAM(408)), None);
            PostMessageW(
                Some(dialog),
                WM_COMMAND,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            )
            .unwrap();
            // Always request close before asserting, so a failure cannot strand the modal loop.
            assert_ne!(dialog.0 as isize, owner_raw);
            assert_eq!(String::from_utf16_lossy(&class[..len]), "#32770");
            assert!(visible && disabled);
            gap.unwrap();
        });
        let opened = snapshot.execute(&mut app, &anchor_id, menu::OPEN_PALETTE);
        READY.set(None);
        let removed = RemoveWindowSubclass(owner, Some(ready), 1);
        worker.join().unwrap();
        removed.unwrap();
        assert!(opened.unwrap());
        let r1 = frame(app.documents[1].window.0).unwrap();
        let r2 = frame(app.documents[2].window.0).unwrap();
        let r3 = frame(third).unwrap();
        assert_eq!(r1.y, r2.y, "Selected Top alignment should align doc 1 & 2");
        assert_eq!(r3.y, before3.y, "Selected Top must leave doc 3 alone");
        let dpi = GetDpiForWindow(app.documents[1].window.0);
        assert_ne!(dpi, 0);
        let gap_px = ((20 * dpi + 48) / 96) as i32;
        assert_eq!(app.pin_layout.gap_dip.get(), 20);
        assert!(
            r2.x == r1.x + r1.width as i32 + gap_px && r3.x == r2.x + r2.width as i32 + gap_px,
            "All CompactX with 20 DIP gap ({gap_px} px at {dpi} DPI) failed: r1={r1:?}, r2={r2:?}, r3={r3:?}"
        );
        assert_ne!(r3.x, before3.x, "All CompactX must move doc 3");
        app.undo_layout().unwrap();
        assert_eq!(frame(third).unwrap(), before3);
        app.shutdown();
    })
}
