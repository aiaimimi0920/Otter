//! Wiring from real property HWNDs through toolbar notifications to document transactions, plus stale-target/capture-protection lifecycles.
use super::*;
use crate::desktop::{edit_properties, tool_panel};
use crate::editor::Tool;
#[path = "callout_window_tests.rs"]
mod callout;
#[path = "edit_property_chrome_tests.rs"]
mod chrome;
#[path = "review_stamp_window_tests.rs"]
mod review_stamp;
#[path = "pixel_ruler_arrow_window_tests.rs"]
mod ruler_arrow;
#[path = "pixel_ruler_menu_window_tests.rs"]
mod ruler_menu;

#[test]
fn edit_property_preset_click_updates_multi_selection_in_one_undo_step() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use crate::viewport::Point;
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        {
            let mut c = f.state.canvas.borrow_mut();
            for x in [5., 30.] {
                c.editor.begin(Tool::Rectangle, Point { x, y: 8. }).unwrap();
                c.editor.extend(Point { x: x + 12., y: 22. }).unwrap();
                assert!(c.editor.commit());
            }
            c.select_tool(Tool::Select);
            let revision = c.editor.revision();
            c.selected = Some((0, revision));
            c.multi_selection = Some((vec![0, 1], revision));
        }
        refresh(&f.state);
        let first = edit_properties::presets::FIRST;
        let bounds = |id| neuro_mini_ui::property_anchor(f.panel.0, id);
        assert!((first..first + 4).all(|id| bounds(id).is_some()));
        let before = f.state.canvas.borrow().editor.elements()[0].style();
        SendMessageW(property(&f, first + 2), BM_CLICK, None, None);
        dispatch_property(&f);
        let mut c = f.state.canvas.borrow_mut();
        let after = c.editor.elements()[0].style();
        assert_eq!(after.color(), crate::stroke_style::Color(0x38, 0xbd, 0xf8));
        assert_eq!(after.width(), 2.);
        assert_eq!(c.editor.elements()[1].style(), after);
        assert_eq!(c.selected_indices_ref(), [0, 1]);
        assert!(c.editor.undo());
        assert!(c.editor.elements().iter().all(|s| s.style() == before));
    });
}

#[test]
fn ruler_compact_selectors_paint_five_states_and_route_menu_notifications() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use otter_core::pixel_rulers::{Kind, Visibility};
        use windows::Win32::{Graphics::Direct2D::Common::D2D_SIZE_U, UI::Controls::*};
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        f.state.canvas.borrow_mut().ruler.enabled = true;
        let mut faces = Vec::new();
        for (index, kind, visibility, id, key) in [
            (
                0,
                Kind::Line,
                Visibility::Measuring,
                edit_properties::RULER_LINE,
                "pin-ruler-line",
            ),
            (
                1,
                Kind::Angle,
                Visibility::Measuring,
                edit_properties::RULER_ANGLE,
                "pin-ruler-angle",
            ),
            (
                2,
                Kind::Line,
                Visibility::Always,
                edit_properties::RULER_VISIBILITY,
                "pin-ruler-always",
            ),
            (
                3,
                Kind::Line,
                Visibility::Measuring,
                edit_properties::RULER_VISIBILITY,
                "pin-ruler-measuring",
            ),
            (
                4,
                Kind::Line,
                Visibility::Export,
                edit_properties::RULER_VISIBILITY,
                "pin-ruler-export",
            ),
        ] {
            {
                let mut c = f.state.canvas.borrow_mut();
                c.ruler.list.kind = kind;
                c.ruler.list.visibility = visibility;
            }
            refresh(&f.state);
            let child = property(&f, id);
            let mut caption = [0u16; 128];
            let len = GetWindowTextW(child, &mut caption) as usize;
            assert_eq!(
                String::from_utf16_lossy(&caption[..len]),
                crate::ui_text::text(key)
            );
            let mut r = RECT::default();
            GetClientRect(child, &mut r).unwrap();
            assert_eq!(r.right, (28 * GetDpiForWindow(child).max(96) / 96) as i32);
            let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
                width: r.right as u32,
                height: r.bottom as u32,
            })
            .unwrap();
            let draw = DRAWITEMSTRUCT {
                CtlType: ODT_BUTTON,
                itemAction: ODA_DRAWENTIRE,
                hwndItem: child,
                hDC: dib.dc(),
                rcItem: r,
                ..Default::default()
            };
            SendMessageW(
                GetParent(child).unwrap(),
                WM_DRAWITEM,
                None,
                Some(LPARAM(&draw as *const _ as isize)),
            );
            let mut pixels = vec![0; (r.right * r.bottom * 4) as usize];
            dib.copy_into(&mut pixels).unwrap();
            assert!(
                !faces.contains(&pixels),
                "option {index} must paint a distinct face"
            );
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                let file = std::fs::File::create_new(
                    std::path::Path::new(&dir).join(format!("ruler-option-{index}.png")),
                )
                .unwrap();
                let mut encoder = png::Encoder::new(file, r.right as u32, r.bottom as u32);
                encoder.set_color(png::ColorType::Rgb);
                let rgb: Vec<_> = pixels
                    .chunks_exact(4)
                    .flat_map(|p| [p[2], p[1], p[0]])
                    .collect();
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&rgb)
                    .unwrap();
            }
            faces.push(pixels);
            SendMessageW(child, BM_CLICK, None, None);
            let mut message = MSG::default();
            assert!(PeekMessageW(
                &mut message,
                Some(f.owner.0),
                tool_panel::EXECUTE,
                tool_panel::EXECUTE,
                PM_REMOVE
            )
            .as_bool());
            assert_eq!(message.wParam.0, usize::from(id));
            assert_eq!(message.lParam.0, neuro_mini_ui::PROPERTY);
            // Do not dispatch a foreground modal menu on a non-input desktop.
            // Consume the pending edit just as the real handler does before
            // opening its menu, so the next refresh is not held behind it.
            assert!(neuro_mini_ui::take_property_edit(f.panel.0, id).is_some());
            assert_eq!(f.state.canvas.borrow().ruler.list.visibility, visibility);
        }
    });
}

unsafe fn property(f: &Fixture, id: u16) -> HWND {
    GetDlgItem(
        Some(neuro_mini_ui::property_window(f.panel.0).unwrap()),
        id as i32 * 4,
    )
    .unwrap()
}
unsafe fn enter(f: &Fixture, child: HWND, value: &str) {
    let popup = neuro_mini_ui::property_window(f.panel.0).unwrap();
    assert!(
        IsWindow(Some(child)).as_bool(),
        "retired EDIT before {value}"
    );
    assert!(
        IsWindowVisible(popup).as_bool(),
        "hidden property popup before {value}: tool={:?} panelVisible={}",
        f.state.canvas.borrow().tool,
        IsWindowVisible(f.panel.0).as_bool()
    );
    assert!(
        neuro_mini_ui::property_contains(f.panel.0, child),
        "foreign EDIT before {value}"
    );
    SetWindowTextW(child, &windows::core::HSTRING::from(value)).unwrap();
    assert!(
        tool_panel::translate(
            &f.state,
            &MSG {
                hwnd: child,
                message: WM_KEYDOWN,
                wParam: WPARAM(0x0d),
                ..Default::default()
            }
        ),
        "property Enter not translated: {value}"
    );
}
unsafe fn dispatch_property(f: &Fixture) {
    let mut message = MSG::default();
    loop {
        assert!(PeekMessageW(
            &mut message,
            Some(f.owner.0),
            super::super::super::EXECUTE,
            super::super::super::EXECUTE,
            PM_REMOVE
        )
        .as_bool());
        let property = message.lParam.0 == neuro_mini_ui::PROPERTY;
        DispatchMessageW(&message);
        if property {
            break;
        }
    }
}
#[test]
fn property_enter_reaches_model_and_stale_queued_edit_cannot_change_next_tool() {
    unsafe {
        let f = Fixture::new();
        f.state.canvas.borrow_mut().select_tool(Tool::Rectangle);
        refresh(&f.state);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        let stamp = f.state.canvas.borrow().editor.document_stamp();
        let child = property(&f, edit_properties::WIDTH);
        enter(&f, child, "20");
        dispatch_property(&f);
        assert_eq!(f.state.canvas.borrow().editor.style().width(), 20.0);
        assert!(stamp.matches(&f.state.canvas.borrow().editor));
        enter(&f, child, "40");
        f.state.canvas.borrow_mut().select_tool(Tool::Brush);
        let brush = f.state.canvas.borrow().editor.style();
        dispatch_property(&f);
        assert_eq!(f.state.canvas.borrow().editor.style(), brush);
        let prop = neuro_mini_ui::property_window(f.panel.0).unwrap();
        f.state.canvas.borrow_mut().select_tool(Tool::Pan);
        refresh(&f.state);
        assert!(!IsWindowVisible(prop).as_bool());
        let _ = ShowWindow(f.panel.0, SW_HIDE);
        let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        assert!(!IsWindowVisible(prop).as_bool());
    }
}
#[test]
fn lazy_property_popup_inherits_capture_protection_and_tracks_later_changes() {
    unsafe {
        let f = Fixture::new();
        assert!(neuro_mini_ui::property_window(f.panel.0).is_none());
        crate::desktop::capture_protection::toggle(f.owner.0, &f.state);
        assert_eq!(f.state.capture_protection.get(), [true; 7]);
        f.state.canvas.borrow_mut().select_tool(Tool::Text);
        refresh(&f.state);
        let prop = neuro_mini_ui::property_window(f.panel.0).unwrap();
        let mut affinity = 0;
        GetWindowDisplayAffinity(prop, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let font = property(&f, edit_properties::FONT);
        let mut rect = RECT::default();
        GetWindowRect(font, &mut rect).unwrap();
        assert_eq!(
            rect.right - rect.left,
            (110 * GetDpiForWindow(font).max(96) / 96) as i32
        );
        crate::desktop::capture_protection::toggle(f.owner.0, &f.state);
        GetWindowDisplayAffinity(prop, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_NONE.0);
        drop(f);
        assert!(!IsWindow(Some(prop)).as_bool());
    }
}

#[test]
fn real_glow_button_keeps_brush_and_numeric_controls_then_commits_smoothed_glow() {
    unsafe {
        let f = Fixture::new();
        f.state.canvas.borrow_mut().select_tool(Tool::Brush);
        refresh(&f.state);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        let opacity = property(&f, edit_properties::OPACITY);
        let smoothing = property(&f, edit_properties::SMOOTH);
        enter(&f, opacity, "50");
        dispatch_property(&f);
        enter(&f, smoothing, "100");
        dispatch_property(&f);
        let glow = property(&f, edit_properties::GLOW);
        SendMessageW(glow, BM_CLICK, None, None);
        dispatch_property(&f);
        assert_eq!(f.state.canvas.borrow().tool, Tool::Brush);
        assert_eq!(property(&f, edit_properties::OPACITY), opacity);
        assert_eq!(property(&f, edit_properties::SMOOTH), smoothing);
        assert!(IsWindowVisible(opacity).as_bool());
        assert!(IsWindowVisible(smoothing).as_bool());
        let mut c = f.state.canvas.borrow_mut();
        c.viewport = crate::viewport::Viewport {
            origin: Default::default(),
            scale: 1.0,
        };
        let p = |x, y| crate::viewport::Point { x, y };
        c.pointer_down(p(0., 0.));
        c.pointer_move(p(10., 10.));
        c.pointer_up(p(20., 0.));
        assert_eq!(c.editor.elements()[0].tool, Tool::Highlighter);
        assert_eq!(c.editor.elements()[0].points[1].y, 1.25);
        assert_eq!(c.editor.elements()[0].opacity, 0.5);
        drop(c);
        refresh(&f.state);
        SendMessageW(property(&f, edit_properties::GLOW), BM_CLICK, None, None);
        dispatch_property(&f);
        assert!(!f
            .state
            .canvas
            .borrow()
            .tool_profiles
            .brush_highlighter_enabled());
        assert_eq!(f.state.canvas.borrow().tool, Tool::Brush);
    }
}
#[test]
fn ratio_width_height_and_lock_use_one_context_and_survive_shape_switching() {
    unsafe {
        let f = Fixture::new();
        f.state.canvas.borrow_mut().select_tool(Tool::Ellipse);
        refresh(&f.state);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        let popup = neuro_mini_ui::property_window(f.panel.0).unwrap();
        let lock = property(&f, edit_properties::RATIO);
        let input = |part| {
            GetDlgItem(
                Some(popup),
                0x8000 + edit_properties::RATIO as i32 * 8 + part,
            )
            .unwrap()
        };
        let width = input(0);
        let height = input(1);
        enter(&f, width, "16");
        dispatch_property(&f);
        enter(&f, height, "9");
        dispatch_property(&f);
        assert_eq!(
            f.state.canvas.borrow().tool_profiles.shapes.ratio_label(),
            "16:9"
        );
        SendMessageW(lock, BM_CLICK, None, None);
        dispatch_property(&f);
        assert!(!f.state.canvas.borrow().tool_profiles.shapes.lock_aspect);
        f.state.canvas.borrow_mut().select_tool(Tool::Rectangle);
        refresh(&f.state);
        assert_eq!(input(0), width);
        assert_eq!(input(1), height);
        assert_eq!(property(&f, edit_properties::RATIO), lock);
        assert!(IsWindowVisible(property(&f, edit_properties::RADIUS)).as_bool());
        f.state.canvas.borrow_mut().select_tool(Tool::Ellipse);
        refresh(&f.state);
        assert_eq!(input(0), width);
        assert_eq!(property(&f, edit_properties::RATIO), lock);
    }
}
