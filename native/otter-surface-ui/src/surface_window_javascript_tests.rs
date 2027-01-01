//! Actual JS child -> DOM -> DirectWrite/D2D HWND -> native click candidate -> JS emit -> new snapshot -> close.
//! Owned hidden windows and targeted messages, without foreground stealing/global input; not user-visible product or actual Loom acceptance.
use super::super::*;
use crate::surface_javascript::{fixture, Session};
#[cfg(test)]
#[path = "surface_window_javascript_animation_tests.rs"]
mod animation_tests;
#[cfg(test)]
#[path = "surface_window_javascript_border_tests.rs"]
mod border_tests;
#[cfg(test)]
#[path = "surface_window_javascript_canvas_tests.rs"]
mod canvas_tests;
#[cfg(test)]
#[path = "surface_window_javascript_css_hover_tests.rs"]
mod css_hover_tests;
#[cfg(test)]
#[path = "surface_window_javascript_css_tests.rs"]
mod css_tests;
#[cfg(test)]
#[path = "surface_window_javascript_event_tests.rs"]
mod event_tests;
#[cfg(test)]
#[path = "surface_window_javascript_focus_tests.rs"]
mod focus_tests;
#[cfg(test)]
#[path = "surface_window_javascript_geometry_tests.rs"]
mod geometry_tests;
#[cfg(test)]
#[path = "surface_window_javascript_grid_tests.rs"]
mod grid_tests;
#[cfg(test)]
#[path = "surface_window_javascript_hover_tests.rs"]
mod hover_tests;
#[cfg(test)]
#[path = "surface_window_javascript_keyboard_tests.rs"]
mod keyboard_tests;
#[cfg(test)]
#[path = "surface_window_javascript_nth_tests.rs"]
mod nth_tests;
#[cfg(test)]
#[path = "surface_window_javascript_padding_tests.rs"]
mod padding_tests;
#[cfg(test)]
#[path = "surface_window_javascript_pointer_tests.rs"]
mod pointer_tests;
#[cfg(test)]
#[path = "surface_window_javascript_resize_tests.rs"]
mod resize_tests;
#[cfg(test)]
#[path = "surface_window_javascript_spatial_tests.rs"]
mod spatial_tests;
#[cfg(test)]
#[path = "surface_window_javascript_text_overflow_tests.rs"]
mod text_overflow_tests;
#[cfg(test)]
#[path = "surface_window_javascript_text_tests.rs"]
mod text_tests;
#[cfg(test)]
#[path = "surface_window_javascript_timer_tests.rs"]
mod timer_tests;
#[cfg(test)]
#[path = "surface_window_javascript_typography_tests.rs"]
mod typography_tests;
#[test]
fn javascript_dom_projects_to_real_window_and_native_click_returns_to_same_child() {
    let _serial = fixture::SERIAL.lock().unwrap();
    let _com = super::super::super::Apartment::new().unwrap();
    let binding = fixture::binding();
    let (mut session, frame) = Session::mount(
        binding.clone(),
        fixture::SOURCE.into(),
        fixture::snapshot(3, 42),
        fixture::resources(),
        &|| false,
    )
    .unwrap();
    let button = frame.scene.root().children()[1].id().to_owned();
    let window = SurfaceWindow::new(frame.scene, 320, 200).unwrap();
    let target = window.javascript_paint_click_for_test(&button, &binding, 3);
    let frame = session.click(&target, &|| false).unwrap();
    assert_eq!(frame.events.len(), 1);
    let event: serde_json::Value = serde_json::from_slice(frame.events[0].bytes()).unwrap();
    assert_eq!(event["payload"]["count"], 1);
    assert_eq!(event["baseRevision"], 3);
    window.replace(frame.scene).unwrap();
    let frame = session
        .update(fixture::snapshot(4, 45), fixture::resources(), &|| false)
        .unwrap();
    window.replace(frame.scene).unwrap();
    unsafe {
        SendMessageW(window.hwnd, WM_PAINT, None, None);
    }
    assert!(window.take_error().is_none());
    let node = window.accessibility_node("dom:2").unwrap();
    assert!(node.read().is_some());
    {
        let host = window.state.host.borrow();
        assert_eq!(
            fixture::text(host.as_ref().unwrap().presentation().scene()),
            "原生🙂:45:1"
        );
    }
    session.dispose(&|| false).unwrap();
    window.close().unwrap();
    assert!(!window.is_alive());
    assert!(node.read().is_none());
}
