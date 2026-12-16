//! Production HWND routing and software presentation on a non-input private desktop.
use super::*;
use crate::desktop::{self as d, pixel_ruler_hud as hud};
use otter_core::pixel_rulers::{Kind, Mark, Visibility};
use windows::Win32::{
    Graphics::Gdi::{ClientToScreen, InvalidateRect},
    UI::Input::KeyboardAndMouse::*,
};
#[path = "pixel_ruler_single_window_tests.rs"]
mod single;
fn at(x: i32, y: i32) -> LPARAM {
    LPARAM(x as u16 as isize | ((y as u16 as isize) << 16))
}
unsafe fn paint(f: &Fixture) {
    InvalidateRect(Some(f.owner.0), None, false).unwrap();
    SendMessageW(f.owner.0, WM_PAINT, None, None);
}
unsafe fn setup() -> Fixture {
    let f = Fixture::new();
    let mut c = d::canvas::Canvas::new(Some(d::image::Image {
        width: 320,
        height: 240,
        pixels: [31, 77, 95, 255].repeat(320 * 240).into(),
    }))
    .unwrap();
    c.pinned = true;
    c.software_renderer = true;
    c.select_tool(crate::editor::Tool::Pan);
    c.viewport.scale = 96. / GetDpiForWindow(f.owner.0) as f32;
    c.viewport.origin = Default::default();
    *f.state.canvas.borrow_mut() = c;
    software_host(f.owner.0);
    let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
    let _ = SetFocus(Some(f.owner.0));
    d::extension_overlay::sync(f.owner.0, &f.state).unwrap();
    paint(&f);
    f
}
unsafe fn drag(f: &Fixture, a: [i32; 2], b: [i32; 2]) {
    let h = f.owner.0;
    SendMessageW(h, WM_LBUTTONDOWN, None, Some(at(a[0], a[1])));
    assert_eq!(GetCapture(), h);
    SendMessageW(h, WM_MOUSEMOVE, Some(WPARAM(1)), Some(at(b[0], b[1])));
    paint(f);
    SendMessageW(h, WM_LBUTTONUP, None, Some(at(b[0], b[1])));
    assert_ne!(GetCapture(), h);
    paint(f);
}
unsafe fn pixel(f: &Fixture, x: u32, y: u32) -> Vec<u8> {
    f.state
        .canvas
        .borrow()
        .ruler_strip(d::ruler_surface::Strip { x, y, w: 1, h: 1 })
        .unwrap()
        .pixels
        .to_vec()
}
unsafe fn evidence(f: &Fixture, name: &str) {
    if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
        let mut r = RECT::default();
        GetClientRect(f.owner.0, &mut r).unwrap();
        let mut pixels = Vec::new();
        for y in 0..r.bottom as u32 {
            let row = f
                .state
                .canvas
                .borrow()
                .ruler_strip(d::ruler_surface::Strip {
                    x: 0,
                    y,
                    w: r.right as u32,
                    h: 1,
                })
                .unwrap();
            pixels.extend(row.pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
        }
        let file = std::fs::File::create_new(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, r.right as u32, r.bottom as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
    }
}
#[test]
fn multi_ruler_window_keeps_lines_hides_restores_and_deletes_topmost() {
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = d::Apartment::new().unwrap();
        let f = setup();
        let h = f.owner.0;
        let mut bounds = RECT::default();
        GetWindowRect(h, &mut bounds).unwrap();
        let before = pixel(&f, 60, 30);
        SendMessageW(
            h,
            WM_SYSKEYDOWN,
            Some(WPARAM(b'R' as usize)),
            Some(LPARAM(1 << 29)),
        );
        drag(&f, [20, 30], [100, 30]);
        drag(&f, [35, 90], [115, 150]);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 2);
        assert_ne!(pixel(&f, 60, 30), before);
        evidence(&f, "multi-rulers-window.png");
        let mut after = RECT::default();
        GetWindowRect(h, &mut after).unwrap();
        assert_eq!(after, bounds);
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        paint(&f);
        assert_eq!(pixel(&f, 60, 30), before);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 2);
        d::context_menu::execute(h, &f.state, hud::TOGGLE).unwrap();
        paint(&f);
        assert_ne!(pixel(&f, 60, 30), before);
        {
            let mut c = f.state.canvas.borrow_mut();
            let mut top = c.ruler.list.marks[0].clone();
            top.points[0][0] += 5.;
            top.points[1][0] -= 5.;
            c.ruler.list.marks.push(top);
            c.ruler.list.marks_changed();
        }
        let originals = f.state.canvas.borrow().ruler.list.marks[..2].to_vec();
        let mut p = POINT { x: 60, y: 30 };
        assert!(ClientToScreen(h, &mut p).as_bool());
        SendMessageW(
            h,
            WM_CONTEXTMENU,
            Some(WPARAM(h.0 as usize)),
            Some(at(p.x, p.y)),
        );
        let c = f.state.canvas.borrow();
        assert_eq!(c.ruler.list.marks.len(), 2);
        assert_eq!(c.ruler.list.marks, originals);
        drop(c);
        for (pin, group) in [(true, false), (false, true)] {
            f.state.pin_locked.set(pin);
            f.state.group_locked.set(group);
            SendMessageW(h, WM_LBUTTONDOWN, None, Some(at(150, 20)));
            assert_ne!(
                GetCapture(),
                h,
                "drag started under pin={pin}, group={group}"
            );
            SendMessageW(
                h,
                WM_CONTEXTMENU,
                Some(WPARAM(h.0 as usize)),
                Some(at(p.x, p.y)),
            );
            assert_eq!(
                f.state.canvas.borrow().ruler.list.marks,
                originals,
                "context click mutated rulers under pin={pin}, group={group}"
            );
        }
    });
}
#[test]
fn ruler_context_click_removes_a_painted_label_but_not_an_omitted_one() {
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = d::Apartment::new().unwrap();
        let f = setup();
        let h = f.owner.0;
        d::context_menu::execute(h, &f.state, hud::TOGGLE).unwrap();
        for (mark, mut p, painted) in [
            (
                Mark {
                    kind: Kind::Line,
                    points: [[20., 5.], [100., 5.], [0., 0.]],
                    em: 40.,
                    bounds: [0., 0., 320., 18.],
                },
                POINT { x: 180, y: 15 },
                false,
            ),
            (
                Mark {
                    kind: Kind::Angle,
                    points: [[100., 70.], [20., 70.], [100., 30.]],
                    em: 12.,
                    bounds: [0., 0., 320., 240.],
                },
                POINT { x: 118, y: 86 },
                true,
            ),
        ] {
            {
                let mut c = f.state.canvas.borrow_mut();
                c.ruler.list.marks.clear();
                c.ruler.list.marks.push(mark.clone());
                c.ruler.list.marks_changed();
            }
            paint(&f);
            assert_eq!(
                pixel(&f, p.x as u32, p.y as u32) != [31, 77, 95, 255],
                painted
            );
            assert!(ClientToScreen(h, &mut p).as_bool());
            SendMessageW(
                h,
                WM_CONTEXTMENU,
                Some(WPARAM(h.0 as usize)),
                Some(at(p.x, p.y)),
            );
            assert_eq!(
                f.state.canvas.borrow().ruler.list.marks,
                if painted { Vec::new() } else { vec![mark] }
            );
        }
    });
}

#[test]
fn angle_ruler_window_two_stage_handles_zoom_cancel_and_shared_visibility() {
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = d::Apartment::new().unwrap();
        let f = setup();
        let h = f.owner.0;
        d::context_menu::execute(h, &f.state, hud::TOGGLE).unwrap();
        f.state.canvas.borrow_mut().ruler.list.kind = Kind::Angle;
        drag(&f, [140, 60], [60, 60]);
        assert!(f.state.canvas.borrow().ruler.list.marks.is_empty());
        SendMessageW(h, WM_MOUSEMOVE, None, Some(at(60, 140)));
        paint(&f);
        let draft = f
            .state
            .canvas
            .borrow()
            .ruler
            .list
            .draft_mark()
            .unwrap()
            .clone();
        assert_eq!(draft.points, [[60., 60.], [140., 60.], [60., 140.]]);
        let preview = pixel(&f, 60, 100);
        SendMessageW(h, WM_LBUTTONDOWN, None, Some(at(60, 140)));
        SendMessageW(h, WM_LBUTTONUP, None, Some(at(60, 140)));
        paint(&f);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks[0], draft);
        assert_eq!(pixel(&f, 60, 100), preview);
        assert!((f.state.canvas.borrow().ruler.list.marks[0].degrees() - 90.).abs() < 1e-6);
        drag(&f, [140, 60], [140, 140]);
        assert!((f.state.canvas.borrow().ruler.list.marks[0].degrees() - 45.).abs() < 1e-6);
        evidence(&f, "angle-ruler-window.png");
        let m = f.state.canvas.borrow().ruler.list.marks[0].clone();
        {
            let mut c = f.state.canvas.borrow_mut();
            c.ruler.list.set_visibility(Visibility::Always);
            c.viewport.scale *= 1.5;
        }
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        paint(&f);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks[0], m);
        assert!(f.state.canvas.borrow().ruler.list.visible(false));
        d::context_menu::execute(h, &f.state, hud::TOGGLE).unwrap();
        f.state.canvas.borrow_mut().ruler.list.kind = Kind::Line;
        assert_eq!(
            f.state.canvas.borrow().ruler.list.visibility,
            Visibility::Always
        );
        SendMessageW(h, WM_LBUTTONDOWN, None, Some(at(20, 20)));
        SendMessageW(h, WM_CANCELMODE, None, None);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 1);
        assert_ne!(GetCapture(), h);
    });
}
