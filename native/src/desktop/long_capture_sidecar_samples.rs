//! Inspect only the owned backing DIB and owner-drawn children; never capture the desktop.
use super::*;
use crate::desktop::modal_bitmap_fixture::{client_rgb, save};
use neuro_mini_ui::theme::{Face, Graphite, Interaction};

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn check(
    hwnd: HWND,
    input: &Input,
    expected: Graphite,
    name: &str,
) {
    let mut r = RECT::default();
    GetClientRect(hwnd, &mut r).unwrap();
    let stride = r.right as usize * 3;
    let mut rgb: Vec<u8> = {
        let surface = input.recording.nav.surface.borrow();
        let frame = surface.as_ref().unwrap();
        assert_eq!(
            (frame.size.width, frame.size.height),
            (r.right as u32, r.bottom as u32)
        );
        GdiFlush().ok().unwrap();
        frame
            .pixels()
            .into_iter()
            .flat_map(|[b, g, r, _]| [r, g, b])
            .collect()
    };
    let mut faces = Vec::new();
    for id in SIDECAR_BTNS.into_iter().chain(108..=111) {
        let child = GetDlgItem(Some(hwnd), id).unwrap();
        if !IsWindowVisible(child).as_bool() {
            continue;
        }
        let mut pos = POINT::default();
        ClientToScreen(child, &mut pos).ok().unwrap();
        ScreenToClient(hwnd, &mut pos).ok().unwrap();
        let (rect, pixels) = client_rgb(child);
        let width = rect.right as usize * 3;
        for (y, row) in pixels.chunks_exact(width).enumerate() {
            let start = (pos.y as usize + y) * stride + pos.x as usize * 3;
            rgb[start..start + width].copy_from_slice(row);
        }
        let state =
            if !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(child).as_bool() {
                Interaction::Disabled
            } else if !GetPropW(child, w!("NeuroMini.Button.Hover")).is_invalid() {
                Interaction::Hover
            } else {
                Interaction::Idle
            };
        faces.push((id, state, pixels));
    }
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
    eprintln!(
        "{name}: {expected:?} dpi={dpi} size={}x{}",
        r.right, r.bottom
    );
    let c = expected.colors();
    if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
        save(&dir, name, c.panel, r, &rgb);
    }
    for y in [3, input.recording.nav.zoom.strip().top + 2, r.bottom - 3] {
        let i = y as usize * stride + 9;
        assert_eq!(
            &rgb[i..i + 3],
            &c.panel.to_be_bytes()[1..],
            "{name}: chrome y={y}"
        );
    }
    for (id, state, pixels) in faces {
        let face = match id {
            1 => Face::Primary,
            VIEW | TRIM => Face::Segment {
                selected: (id == TRIM) == input.recording.trim.active.get(),
            },
            SNAP => Face::Switch {
                on: input.recording.panoramic_prefs().trim_auto_snap,
            },
            _ => Face::Secondary,
        };
        let style = expected.style(face, state, false);
        assert!(
            pixels.chunks_exact(3).any(|p| {
                let ink = style.ink.to_be_bytes();
                p.iter()
                    .zip(&ink[1..])
                    .all(|(a, b)| a.abs_diff(*b) <= if matches!(id, VIEW | TRIM) { 35 } else { 0 })
            }),
            "{name}: missing icon {id}"
        );
        assert!(
            pixels
                .chunks_exact(3)
                .any(|p| p == &style.fill.to_be_bytes()[1..]),
            "{name}: wrong face {id}"
        );
    }
}

// This assertion deliberately reads the presented child, independently of WM_PRINT.
pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn assert_side_arrows(
    hwnd: HWND,
) {
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    for id in [109, 110] {
        let button = GetDlgItem(Some(hwnd), id).unwrap();
        assert!(IsWindowEnabled(button).as_bool() && IsWindowVisible(button).as_bool());
        let mut r = RECT::default();
        GetWindowRect(button, &mut r).unwrap();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        assert_eq!(
            WindowFromPoint(POINT {
                x: r.left + w / 2,
                y: r.top + h / 2
            }),
            button
        );
        // Read the actual child surface after the parent clip changed, not a
        // WM_PRINTCLIENT redraw which would hide a stale/blank button.
        let dc = GetDC(Some(button));
        let ink = (h / 3..2 * h / 3).any(|y| {
            (w / 3..2 * w / 3).any(|x| {
                let c = GetPixel(dc, x, y).0;
                c != u32::MAX && (c & 255) > 135 && ((c >> 8) & 255) > 135
            })
        });
        ReleaseDC(Some(button), dc);
        assert!(ink, "arrow {id} was not repainted at {r:?}");
    }
}

pub(in crate::desktop::capture_input::long_capture_dialog) fn check_export(image: &Image) {
    use crate::{
        desktop::export,
        editor::{Editor, Tool},
        viewport::Point,
    };
    let mut editor = Editor::default();
    editor.begin(Tool::Line, Point { x: 40., y: 60. }).unwrap();
    editor.extend(Point { x: 110., y: 60. }).unwrap();
    assert!(editor.commit());
    let bytes = if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
        let path = std::path::Path::new(&dir).join("long-edited.png");
        export::save_new_with_opacity(&path, image, &editor, 1.).unwrap();
        std::fs::read(path).unwrap()
    } else {
        export::png_payload(image, &editor)
            .unwrap()
            .0
            .as_ref()
            .to_vec()
    };
    let rendered = export::decode_png(bytes);
    assert_eq!(
        (rendered.width, rendered.height),
        (image.width, image.height)
    );
    let mut changed = 0;
    for (i, (src, out)) in image
        .pixels
        .chunks_exact(4)
        .zip(rendered.pixels.chunks_exact(4))
        .enumerate()
    {
        if src != out {
            let (x, y) = (i % image.width as usize, i / image.width as usize);
            assert!(
                (25..126).contains(&x) && (45..76).contains(&y),
                "unexpected change at {x},{y}"
            );
            changed += 1;
        }
    }
    assert!(changed >= 60, "missing line");
    assert!(editor.undo());
    let original = export::decode_png(
        export::png_payload(image, &editor)
            .unwrap()
            .0
            .as_ref()
            .to_vec(),
    );
    assert_eq!(original.pixels.as_ref(), image.pixels.as_ref());
    eprintln!(
        "pin {}x{}: changed={changed}, undo restored exact pixels",
        image.width, image.height
    );
}
