//! Actual owned offscreen HWNDs and Win32 menus; injected selection callbacks do not operate user mouse/focus.
use super::*;
use crate::tile_surface_value::tests::{fixture, select, switch};
use windows::Win32::System::Com::*;
struct Apartment;
impl Apartment {
    fn new() -> Self {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        Self
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
fn window(f: &crate::tile_surface_actions::tests::Fixture) -> Window {
    let mut output = crate::tile_tests::output();
    (output.x, output.y) = (-30000, -30000);
    let w = Window::new(f.shared.clone(), &output).unwrap();
    w.tick().unwrap();
    w.tick().unwrap();
    assert!(w.state.painted.get());
    w
}
fn queued(f: &crate::tile_surface_actions::tests::Fixture) -> bool {
    f.shared
        .lock()
        .actions
        .take(&f.state, Instant::now())
        .is_some()
}
#[test]
fn real_switch_down_up_queues_change_and_select_cancel_same_choice_do_not() {
    let _com = Apartment::new();
    let f = fixture(switch());
    let w = window(&f);
    assert!(w.test_art_click([0, 0]));
    assert!(queued(&f));
    assert_ne!(unsafe { GetForegroundWindow() }, w.hwnd);
    let f = fixture(select());
    let w = window(&f);
    assert!(!test_value(w.hwnd, &w.state, [0, 0], None));
    assert!(!queued(&f));
    assert!(!test_value(w.hwnd, &w.state, [0, 0], Some(0)));
    assert!(!queued(&f));
    assert!(test_value(w.hwnd, &w.state, [0, 0], Some(1)));
    assert!(queued(&f));
}
#[test]
fn select_menu_owns_real_items_checks_source_and_escapes_remote_control_text() {
    let _com = Apartment::new();
    let f = fixture(select());
    let field = crate::tile_surface_value::tests::field(&f);
    let Control::Select(options) = field.control else {
        panic!()
    };
    let m = menu(&options, options.source_index()).unwrap();
    let handle = m.0;
    unsafe {
        assert_eq!(GetMenuItemCount(Some(handle)), 3);
        assert!(GetMenuState(handle, 0, MF_BYPOSITION) & MF_CHECKED.0 != 0);
        let mut buffer = [0u16; 100];
        let n = GetMenuStringW(handle, 1, Some(&mut buffer), MF_BYPOSITION);
        assert_eq!(
            String::from_utf16(&buffer[..n as usize]).unwrap(),
            "B && C 新 选项"
        );
    }
    drop(m);
    assert!(!unsafe { IsMenu(handle) }.as_bool());
}

#[test]
fn tile_graphite_value_menu_paints_the_checked_source_and_esc_does_not_submit() {
    use crate::{
        desktop::strip_theme,
        native_menu::{cascade::Cascade, panel::PAINT_OBSERVER},
    };
    use neuro_mini_ui::theme::Preference;
    use std::{cell::RefCell, rc::Rc};
    use windows::Win32::Graphics::{Direct2D::Common::D2D_SIZE_U, Gdi::*};
    struct Observe;
    impl Drop for Observe {
        fn drop(&mut self) {
            PAINT_OBSERVER.with_borrow_mut(|slot| *slot = None);
        }
    }
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = Apartment::new();
        let mut scene = select();
        scene["props"]["options"] = serde_json::json!([
            {"value":"a","label":"自然"}, {"value":"b","label":"冷调"},
            {"value":"c","label":"暖调"}, {"value":"d","label":"黑白"}
        ]);
        let f = fixture(scene);
        let w = window(&f);
        let field = crate::tile_surface_value::tests::field(&f);
        let Control::Select(options) = field.control else {
            panic!()
        };
        let m = menu(&options, field.selection).unwrap();
        let rows = crate::native_menu::snapshot(m.0).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].command, 1);
        assert!(rows[0].checked && rows[1..].iter().all(|row| !row.checked));
        let mut cascade = Cascade::test_open_slim(w.hwnd, rows, POINT { x: 100, y: 100 }).unwrap();
        let h = cascade.test_root().unwrap();
        let frame = Rc::new(RefCell::new(None));
        let saved = frame.clone();
        let _guard = Observe;
        PAINT_OBSERVER.with_borrow_mut(|slot| {
            *slot = Some(Box::new(move |dc, r| {
                // Only the backing buffer from this private menu's WM_PAINT.
                let size = D2D_SIZE_U {
                    width: r.right as u32,
                    height: r.bottom as u32,
                };
                let dib = crate::software_dib::Bitmap::new(size).unwrap();
                BitBlt(dib.dc(), 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY).unwrap();
                *saved.borrow_mut() = Some((size, dib));
            }));
        });
        for (mode, suffix) in [(Preference::Light, "light"), (Preference::Dark, "dark")] {
            strip_theme::publish(mode);
            InvalidateRect(Some(h), None, true).ok().unwrap();
            SendMessageW(h, WM_PAINT, None, None);
            let (size, dib) = frame.borrow_mut().take().unwrap();
            let mut bytes = vec![0; (size.width * size.height * 4) as usize];
            dib.copy_into(&mut bytes).unwrap();
            let panel = strip_theme::current().colors().panel.to_le_bytes();
            let pixels: Vec<[u8; 4]> = bytes
                .chunks_exact(4)
                .map(|p| p.try_into().unwrap())
                .collect();
            assert!(pixels.iter().filter(|p| p[..3] == panel[..3]).count() > pixels.len() / 4);
            strip_theme::samples::save_pixels(&format!("tile-values-{suffix}"), size, &pixels);
        }
        cascade.key(27).unwrap();
        assert!(cascade.take_command().is_none());
        drop(cascade);
        assert!(!IsWindow(Some(h)).as_bool());
        assert!(!queued(&f));
    });
}
#[test]
fn changed_paint_focus_loss_and_cancel_mode_retire_the_pressed_field() {
    let _com = Apartment::new();
    for message in [WM_KILLFOCUS, WM_CANCELMODE, WM_CAPTURECHANGED] {
        let f = fixture(switch());
        let w = window(&f);
        down(&w.state, [0, 0]);
        unsafe {
            SendMessageW(w.hwnd, message, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        click(w.hwnd, &w.state, [0, 0]);
        assert!(!queued(&f));
    }
    let f = fixture(switch());
    let w = window(&f);
    down(&w.state, [0, 0]);
    w.state.painted.set(false);
    click(w.hwnd, &w.state, [0, 0]);
    assert!(!queued(&f));
}
#[test]
fn menu_reentry_stop_black_freeze_dpi_or_destroy_cannot_submit_the_old_selection() {
    let _com = Apartment::new();
    for case in 0..5 {
        let f = fixture(select());
        let w = window(&f);
        let prior = field(&w.state, [0, 0]).unwrap();
        finish(w.hwnd, &w.state, prior, [0, 0], |_| {
            match case {
                0 => f.shared.stop(),
                1 => f.shared.lock().black = true,
                2 => f.shared.lock().frozen = true,
                3 => unsafe {
                    SendMessageW(w.hwnd, WM_DPICHANGED, Some(WPARAM(0)), Some(LPARAM(0)));
                },
                _ => unsafe {
                    DestroyWindow(w.hwnd).unwrap();
                },
            }
            Ok(Some(1))
        });
        assert!(!queued(&f));
    }
}
