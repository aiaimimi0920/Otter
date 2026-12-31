//! Check the real edit strip, including remembered line styles and the native dropdown corner.
use super::*;
use crate::editor::Tool;
use neuro_mini_ui::{Icon, Item};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODA_DRAWENTIRE, ODT_BUTTON};

macro_rules! face {
    ($name:literal) => {
        Icon::svg(include_str!(concat!(
            "../../assets/edit-strip/",
            $name,
            ".svg"
        )))
    };
}

const FACES: &[(usize, Icon)] = &[
    (0x6100, face!("Settings")),
    (0x53, face!("SelectMode")),
    (0x2ced, face!("PixelRuler")),
    (0x1007, face!("UndoTool")),
    (0x1008, face!("RedoTool")),
    (0x6109, face!("Translate")),
    (0x21f7, face!("AutoRedact")),
    (0x52, face!("RectTool")),
    (0x45, face!("EllipseTool")),
    (0x54, face!("TriangleTool")),
    (0x50, face!("PolygonTool")),
    (0x4c, face!("LineTool")),
    (0x4b, face!("BezierTool")),
    (0x42, face!("BrushTool")),
    (0x4a, face!("Paintbrush")),
    (0x58, face!("TextTool")),
    (0x21f6, face!("PropertyCallout")),
    (0x4e, face!("SerialTool")),
    (0x4d, face!("MosaicTool")),
    (0x21f5, face!("SolidRedact")),
    (0x47, face!("BlurTool")),
    (0x21f1, face!("Spotlight")),
    (0x21f4, face!("Magnifier")),
    (0x2202, face!("Simplify")),
    (0x57, face!("EraserTool")),
    (0x2201, face!("MagicEraser")),
    (0x102e, face!("CropTool")),
    (0x1032, face!("StripCut")),
    (0x1033, face!("StripInsert")),
];

#[test]
fn edit_strip_icon_catalog_matches_each_visible_command() {
    let mut buttons = Vec::new();
    let mut slots = Vec::new();
    let mut commands = Vec::new();
    let mut dividers = Vec::new();
    for item in catalog::items() {
        match item {
            Item::Slot(id) => slots.push(id),
            Item::Divider => dividers.push(buttons.len()),
            Item::Button(b) => {
                buttons.push(b.id);
                let group = catalog::choices(b.id);
                assert_eq!(b.dropdown, !group.is_empty());
                let first = commands.len();
                if group.is_empty() {
                    commands.push(if b.id == catalog::MODE {
                        0x53
                    } else {
                        b.id as usize
                    });
                } else {
                    commands.extend_from_slice(group);
                }
                assert_eq!(b.icon, catalog::icon(commands[first]));
            }
        }
    }
    assert_eq!(
        buttons,
        [
            0x6100, 0x6101, 0x2ced, 0x1007, 0x1008, 0x6109, 0x21f7, 0x6102, 0x6103, 0x6104, 0x6105,
            0x6106, 0x57, 0x102e
        ]
    );
    // The extension group paints its own separator only when a slot is visible.
    assert_eq!(dividers, [3, 5, 7, 11]);
    assert_eq!(slots, (0x6300..0x6308).collect::<Vec<_>>());
    assert_eq!(commands, FACES.iter().map(|f| f.0).collect::<Vec<_>>());
    for &(command, expected) in FACES {
        assert_eq!(catalog::icon(command), expected, "command {command:#x}");
        expected
            .validate()
            .unwrap_or_else(|error| panic!("command {command:#x}: {error:?}"));
    }
    face!("PropertyArrowHead").validate().unwrap();
}

unsafe fn paint(panel: HWND, id: u16) -> Vec<u8> {
    let child = GetDlgItem(Some(panel), id as i32).unwrap();
    let mut r = RECT::default();
    GetClientRect(child, &mut r).unwrap();
    assert_eq!(r.right, r.bottom);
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
        panel,
        WM_DRAWITEM,
        None,
        Some(LPARAM(&draw as *const _ as isize)),
    );
    let mut pixels = vec![0; (r.right * r.bottom * 4) as usize];
    dib.copy_into(&mut pixels).unwrap();
    pixels
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect()
}

#[test]
fn edit_strip_icons_paint_distinct_normal_active_and_disabled_faces() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let panel = f.panel.0;
        render_faces(panel, "faces.png");
        {
            use neuro_mini_ui::theme::{Graphite, Preference};
            let mut doc = crate::app_settings_document::Document::default();
            let original = GetDlgItem(Some(panel), catalog::LINE as i32).unwrap();
            for (mode, theme) in [
                (Preference::Light, Graphite::Light),
                (Preference::Dark, Graphite::Dark),
            ] {
                doc.set_ui_theme(mode).unwrap();
                f.state.appearance.install_startup_tool_profiles(&doc);
                assert_eq!(
                    GetDlgItem(Some(panel), catalog::LINE as i32).unwrap(),
                    original
                );
                let pixels = paint(panel, catalog::LINE);
                assert_eq!(&pixels[..3], &theme.colors().panel.to_be_bytes()[1..]);
                if mode == Preference::Light {
                    render_faces(panel, "faces-light.png");
                }
            }
        }
    });
}

unsafe fn render_faces(panel: HWND, filename: &str) {
    let mut images = Vec::new();
    for item in catalog::items() {
        let Item::Button(b) = item else { continue };
        let group = catalog::choices(b.id);
        let mut variants = if b.dropdown {
            group.iter().copied().map(catalog::icon).collect::<Vec<_>>()
        } else {
            vec![b.icon]
        };
        if b.id == catalog::LINE {
            variants.extend([face!("LineArrow"), face!("BezierArrow")]);
        }
        for icon in variants {
            for (active, enabled) in [(false, true), (true, true), (false, false)] {
                neuro_mini_ui::update(
                    panel,
                    b.id,
                    icon,
                    active,
                    enabled,
                    enabled && b.dropdown,
                    b.label,
                )
                .unwrap();
                let pixels = paint(panel, b.id);
                assert!(
                    !images.contains(&pixels),
                    "duplicate face: {icon:?}, active={active}, enabled={enabled}"
                );
                images.push(pixels);
            }
        }
    }
    assert_eq!(images.len(), (FACES.len() + 2) * 3);
    if let Some(dir) = std::env::var_os("OTTER_TEST_STRIP_ICON_DIR") {
        let file = std::fs::File::create_new(std::path::Path::new(&dir).join(filename)).unwrap();
        let side = (images[0].len() / 3).isqrt();
        let mut encoder = png::Encoder::new(file, (side * 16) as u32, (side * 6) as u32);
        encoder.set_color(png::ColorType::Rgb);
        let mut atlas = Vec::new();
        for state in 0..3 {
            for row in images.chunks_exact(16 * 3) {
                for y in 0..side {
                    for tile in row.iter().skip(state).step_by(3) {
                        atlas.extend_from_slice(&tile[y * side * 3..(y + 1) * side * 3]);
                    }
                }
            }
        }
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&atlas)
            .unwrap();
    }
}

#[test]
fn edit_strip_icon_reflects_arrow_style_without_changing_tool_or_document() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let stamp = f.state.canvas.borrow().editor.document_stamp();
        for (tool, cmd, arrow) in [
            (Tool::Line, 0x4c, face!("LineArrow")),
            (Tool::Bezier, 0x4b, face!("BezierArrow")),
        ] {
            f.state.canvas.borrow_mut().select_tool(tool);
            let mut faces = Vec::new();
            for enabled in [false, true, false, true] {
                {
                    let mut c = f.state.canvas.borrow_mut();
                    let style = c.editor.style().with_arrow(enabled);
                    c.editor.set_style(style);
                }
                refresh(&f.state);
                assert_eq!(choice(f.panel.0, catalog::LINE), cmd);
                let c = f.state.canvas.borrow();
                assert_eq!(c.tool, tool);
                let snapshot = icons::LineFaces::read(&c);
                assert_eq!(
                    snapshot.icon(cmd),
                    if enabled { arrow } else { catalog::icon(cmd) }
                );
                if tool == Tool::Bezier {
                    assert_eq!(snapshot.icon(0x4c), face!("LineArrow"));
                }
                drop(c);
                faces.push(paint(f.panel.0, catalog::LINE));
            }
            assert_ne!(faces[0], faces[1]);
            assert_eq!(faces[..2], faces[2..]);
            f.state.canvas.borrow_mut().select_tool(Tool::Select);
            refresh(&f.state);
            assert_eq!(choice(f.panel.0, catalog::LINE), cmd);
            let c = f.state.canvas.borrow();
            assert_eq!(icons::LineFaces::read(&c).icon(cmd), arrow);
            assert!(stamp.matches(&c.editor));
        }
    });
}
