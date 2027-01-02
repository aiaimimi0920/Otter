//! Actual port-HWND painting, regions, input, and link anchors share themed capsules; no global input injection.
use super::*;
#[test]
fn expanded_port_hit_region_and_link_endpoint_follow_the_outer_anchor_without_new_windows() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut app = visible_app();
        // At 150% the expanded output reaches the second pin in visible_app's
        // fixed-pixel row. Keep both HWNDs but leave the first pin's row clear.
        let first = app.chrome.ui.node(0).unwrap();
        SetWindowPos(
            app.documents[1].window.0,
            None,
            first.rect.left,
            first.rect.bottom + 64 * first.dpi as i32 / 96,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        app.sync_workspace_chrome(true);
        let ui = &app.chrome.ui;
        let handles = ui.handles();
        let (left, left_port, left_point) = port(ui, 0, Side::Input);
        let (right, right_port, right_point) = port(ui, 0, Side::Output);
        assert_eq!(input::hit(ui, left, left_point), Some(left_port));
        assert_eq!(input::hit(ui, right, right_point), Some(right_port));
        assert_eq!(input::hit(ui, left, right_point), None);
        assert_eq!(input::hit(ui, right, left_point), None);
        for side in [Side::Input, Side::Output] {
            let (hwnd, port, _) = port(ui, 0, side);
            let node = ui.node(0).unwrap();
            let edge = ui.point(port).unwrap();
            assert_eq!(edge.y, node.rect.top + 36 * node.dpi as i32 / 96);
            check_edge(ui, hwnd, port, edge, false);
            ui.disclosed.borrow_mut().insert(port, true);
            app.chrome.windows.as_ref().unwrap().refresh().unwrap();
            UpdateWindow(hwnd).ok().unwrap();
            let expanded = ui.point(port).unwrap();
            let layout = port_visual::layout(ui, port).unwrap();
            let width = 256 * node.dpi as i32 / 96;
            let delta = width - 28 * node.dpi as i32 / 96;
            assert_eq!(
                expanded.x,
                edge.x + if side == Side::Input { -delta } else { delta }
            );
            assert_eq!(expanded.y, edge.y);
            let geometry = port_visual::SideGeometry::new(ui, &node, side);
            let region = geometry.rect(port.index, &layout);
            assert_eq!(region.right - region.left, width);
            assert_eq!((expanded.x, expanded.y), layout.connection());
            let (_, _, visible) = self::port(ui, 0, side);
            let other = ui.node(1).unwrap().rect;
            assert!(
                !other.contains(visible),
                "{side:?} sample {visible:?} inside second pin {other:?}"
            );
            assert!(
                occlusion::contains(hwnd, visible),
                "{side:?} dpi={} sample={visible:?} anchor={expanded:?} region={region:?} pin={:?} other={other:?}",
                node.dpi, node.rect
            );
            check_edge(ui, hwnd, port, edge, true);
            mouse(ui, hwnd, WM_LBUTTONDOWN, visible);
            mouse(ui, hwnd, WM_LBUTTONUP, visible);
            assert_eq!(ui.disclosed.borrow().get(&port), Some(&false));
            assert_eq!(ui.point(port), Some(edge));
        }
        assert_eq!(ui.handles(), handles);
        app.shutdown();
    });
}

// Paint into a private DIB, bypassing the HWND region: a good mask must not hide
// a painter that still writes over the image. Also check the actual window region.
unsafe fn check_edge(ui: &Ui, hwnd: HWND, port: Port, edge: Point, expanded: bool) {
    use neuro_mini_ui::theme::Preference;
    use windows::Win32::Graphics::{Direct2D::Common::D2D_SIZE_U, Gdi::*};
    let input = port.side == Side::Input;
    let anchor = ui.point(port).unwrap();
    let size = D2D_SIZE_U {
        width: 1024,
        height: 96,
    };
    let near = if input { 511 } else { 512 };
    let outside = Point {
        x: edge.x + near - 512,
        y: edge.y,
    };
    assert!(
        occlusion::contains(hwnd, outside),
        "seam {port:?} expanded={expanded} outside={outside:?} edge={edge:?}"
    );
    let mut previous = None;
    for mode in [Preference::Dark, Preference::Light] {
        desktop::strip_theme::publish(mode);
        assert_eq!(ui.point(port), Some(anchor));
        let dib = crate::software_dib::Bitmap::new(size).unwrap();
        let dc = dib.dc();
        SetDCBrushColor(dc, COLORREF(0x593725));
        FillRect(
            dc,
            &RECT {
                left: 0,
                top: 0,
                right: 1024,
                bottom: 96,
            },
            HBRUSH(GetStockObject(DC_BRUSH).0),
        );
        port_visual::paint(
            hwnd,
            ui,
            dc,
            POINT {
                x: edge.x - 512,
                y: edge.y - 48,
            },
        )
        .unwrap();
        let mut bytes = vec![0; 1024 * 96 * 4];
        dib.copy_into(&mut bytes).unwrap();
        let untouched = |p: &[u8]| p[..3] == [0x59, 0x37, 0x25];
        for (y, row) in bytes.chunks_exact(4096).enumerate() {
            let image = if input { &row[2048..] } else { &row[..2048] };
            assert!(
                image.chunks_exact(4).all(untouched),
                "image at {y}: {mode:?}, input={input}, expanded={expanded}"
            );
            if (46..=50).contains(&y) {
                assert!(
                    !untouched(&row[near as usize * 4..])
                        && row[near as usize * 4..][..3] != [0, 0, 0],
                    "gap at {y}: {mode:?}, input={input}, expanded={expanded}"
                );
            }
        }
        if expanded {
            if let Some(first) = previous.take() {
                assert!(bytes != first, "expanded port must repaint")
            }
        }
        if expanded || input {
            sample(
                ui,
                mode,
                if !expanded {
                    "closed"
                } else if input {
                    "input"
                } else {
                    "output"
                },
            );
        }
        previous = Some(bytes);
    }
    desktop::strip_theme::publish(Preference::Dark);
}

// Optional review image: composite both actual painters over a solid test pin.
unsafe fn sample(ui: &Ui, mode: neuro_mini_ui::theme::Preference, state: &str) {
    let Some(dir) = std::env::var_os("OTTER_TEST_PORT_DIR") else {
        return;
    };
    use windows::Win32::Graphics::{Direct2D::Common::D2D_SIZE_U, Gdi::*};
    let node = ui.node(0).unwrap();
    // Keep the same framing across states, with room for a 256-DIP capsule
    // on either side and every visible row even on short captioned windows.
    let dip = |value: i32| value * node.dpi as i32 / 96;
    let pad_x = dip(300);
    let pad_y = dip(14);
    let mut bottom = node.rect.bottom.max(node.rect.top + dip(120));
    for side in [Side::Input, Side::Output] {
        let geometry = port_visual::SideGeometry::new(ui, &node, side);
        for index in geometry.indices() {
            if let Some(layout) = geometry.layout(index, true) {
                bottom = bottom.max(geometry.rect(index, &layout).bottom);
            }
        }
    }
    let origin = POINT {
        x: node.rect.left - pad_x,
        y: node.rect.top - pad_y,
    };
    let size = D2D_SIZE_U {
        width: (node.rect.right - origin.x + pad_x) as u32,
        height: (bottom - origin.y + pad_y) as u32,
    };
    let dib = crate::software_dib::Bitmap::new(size).unwrap();
    let dc = dib.dc();
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(dc, COLORREF(0));
    FillRect(
        dc,
        &RECT {
            left: 0,
            top: 0,
            right: size.width as i32,
            bottom: size.height as i32,
        },
        brush,
    );
    SetDCBrushColor(dc, COLORREF(0x593725));
    FillRect(
        dc,
        &RECT {
            left: pad_x,
            top: pad_y,
            right: node.rect.right - origin.x,
            bottom: node.rect.bottom - origin.y,
        },
        brush,
    );
    draw::frame(dc, origin, node.rect, node.dpi);
    for side in [Side::Input, Side::Output] {
        let (hwnd, _, _) = port(ui, 0, side);
        port_visual::paint(hwnd, ui, dc, origin).unwrap();
    }
    let mut bytes = vec![0; size.width as usize * size.height as usize * 4];
    dib.copy_into(&mut bytes).unwrap();
    let bg = desktop::strip_theme::current().colors().background;
    let rgb: Vec<_> = bytes
        .chunks_exact(4)
        .flat_map(|p| {
            if p[..3] == [0, 0, 0] {
                [(bg >> 16) as u8, (bg >> 8) as u8, bg as u8]
            } else {
                [p[2], p[1], p[0]]
            }
        })
        .collect();
    let path = std::path::Path::new(&dir).join(format!("{state}-{mode:?}.png"));
    let mut encoder = png::Encoder::new(
        std::fs::File::create_new(path).unwrap(),
        size.width,
        size.height,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgb)
        .unwrap();
}
