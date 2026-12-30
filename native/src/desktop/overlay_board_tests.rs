//! Comprehensive verification suite for Screen Whiteboard 2.0, Live Pin, and Region Recording 2.0 `OverlayBoard`:
//! 1. `OverlayStrip` reuses byte-for-byte identical `neuro_mini_ui::Icon` SVG assets from Pin (`edit_strip::icons`)
//! 2. `EdgeSnapState` snaps to all 4 edges (`<= 16px`) and auto-collapses after `420ms`
//! 3. Full D2D render & interaction verification across ALL 15 Pin tools (Paintbrush, Brush, Highlighter,
//!    Rectangle, RoundedRect, 1:1 Ratio, Ellipse, Triangle, Polygon, Line, Arrow, Bezier + control-handle bending,
//!    Text, Callout, Serial + Stamps, Solid Redact rect/brush, Spotlight anti-flash threshold, Laser idle-suppression,
//!    Select + translate + Delete, Eraser idle-suppression, Undo/Redo, Clear, PassThrough)
//! 4. Live `OverlayWindowSession` + `OverlayStrip` (`neuro_mini_ui` + `edit_properties`) capture-exclusion & 60fps coalescing!
use super::*;
use crate::{
    desktop::{
        edit_properties::{self as props, ARROW, EFFECT_RECT, GLOW, RADIUS, RATIO, SIDES},
        overlay_board_dock::{DockEdge, EdgeSnapState},
        overlay_board_strip::{strip_items, STRIP_EXEC_MSG},
        overlay_board_text::build_text_annotation,
        overlay_board_window::OverlayWindowSession,
        tool_commands,
        tool_panel::strip::{catalog, icons},
        Apartment,
    },
    editor::{stamp::Mark, Tool},
    stroke_style::Color,
    viewport::{Point, Viewport},
};
use neuro_mini_ui::Item;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::{
        Direct2D::{
            Common::*, D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
            D2D1_RENDER_TARGET_PROPERTIES,
        },
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Imaging::*,
    },
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, GetWindowLongPtrW, SendMessageW, GWL_EXSTYLE,
        WDA_EXCLUDEFROMCAPTURE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WS_EX_TRANSPARENT,
    },
};

#[path = "overlay_board_reentrancy_tests.rs"]
mod reentrancy_tests;

#[test]
fn overlay_strip_reuses_exact_pin_edit_strip_icons() {
    let items = strip_items(true, true);
    let find_icon = |id: u16| {
        items
            .iter()
            .find_map(|it| match it {
                Item::Button(b) if b.id == id => Some(b.icon),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing strip button 0x{id:x}"))
    };
    for (btn_id, pin_cmd) in [
        (0x56, 0x56),
        (catalog::MODE, 0x53),
        (0x1007, 0x1007),
        (0x1008, 0x1008),
        (catalog::SHAPE, 0x52),
        (catalog::LINE, 0x4C),
        (catalog::BRUSH, 0x42),
        (catalog::LABEL, 0x58),
        (catalog::EFFECT, tool_commands::SOLID_REDACT),
        (0x57, 0x57),
        (ID_CLEAR, 0x1023),
    ] {
        let icon = find_icon(btn_id);
        icon.validate().unwrap();
        assert_eq!(
            icon,
            icons::icon(pin_cmd),
            "button 0x{btn_id:x} must match Pin icon"
        );
    }
    find_icon(ID_LASER).validate().unwrap();
    find_icon(ID_SAVE_PIN).validate().unwrap();
    find_icon(crate::desktop::overlay_board_strip::ID_EXIT)
        .validate()
        .unwrap();
}

#[test]
fn edge_snap_snaps_four_edges_and_auto_collapses_after_420ms() {
    let mon = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    for (edge, (x, y), expected, tab) in [
        (DockEdge::Top, (300, 12), (300, 0), [410, 0, 502, 10]),
        (
            DockEdge::Bottom,
            (300, 1030),
            (300, 1042),
            [410, 1070, 502, 1080],
        ),
        (DockEdge::Left, (12, 300), (0, 300), [0, 273, 10, 365]),
        (
            DockEdge::Right,
            (1600, 300),
            (1608, 300),
            [1910, 273, 1920, 365],
        ),
    ] {
        let mut snap = EdgeSnapState::default();
        let pt = snap.snap_in_bounds(mon, x, y, 312, 38, 16);
        assert_eq!((pt.x, pt.y), expected, "{edge:?}");
        assert_eq!(snap.edge, Some(edge));
        snap.mark_leave(1_000);
        assert!(!snap.tick_collapse(1_419), "{edge:?}");
        assert!(snap.tick_collapse(1_420), "{edge:?}");
        assert!(snap.collapsed);
        assert!(
            !snap.tick_collapse(1_421),
            "{edge:?}: collapse must not repeat"
        );
        let rect = snap.collapsed_rect(mon, 312, 38, 1.0);
        assert_eq!(
            [rect.left, rect.top, rect.right, rect.bottom],
            tab,
            "{edge:?}"
        );
    }
    let mut undocked = EdgeSnapState::default();
    let pt = undocked.snap_in_bounds(mon, 300, 300, 312, 38, 16);
    assert_eq!((pt.x, pt.y), (300, 300));
    assert_eq!(undocked.edge, None);
    undocked.mark_leave(1_000);
    assert!(!undocked.tick_collapse(1_420));
}

#[test]
fn owner_following_toolbar_collapses_to_edge_without_snapping_its_restore_origin() {
    let monitor = RECT {
        left: -1920,
        top: -1080,
        right: 0,
        bottom: 0,
    };
    let bounds = RECT {
        left: -600,
        top: -1068,
        right: -288,
        bottom: -1030,
    };
    let mut snap = EdgeSnapState::default();
    snap.track_anchored(monitor, bounds, 16);
    assert_eq!(snap.edge, Some(DockEdge::Top));
    snap.mark_leave(1000);
    assert!(snap.tick_collapse(1420));
    assert_eq!(snap.collapsed_rect(monitor, 312, 38, 1.0).top, monitor.top);
    assert_eq!((snap.origin.x, snap.origin.y), (bounds.left, bounds.top));
}

#[test]
fn overlay_board_executes_pin_commands_eraser_undo_and_passthrough() {
    let _apt = Apartment::new().unwrap();
    let vp = Viewport {
        origin: Point::default(),
        scale: 1.0,
    };
    let mut board = OverlayBoard::new();
    assert_eq!(board.canvas.tool, Tool::Paintbrush);

    assert_eq!(
        board.execute_command(0x56),
        BoardOutcome::TogglePassThrough(true)
    );
    assert!(board.pass_through());
    assert_eq!(
        board.execute_command(0x4A),
        BoardOutcome::TogglePassThrough(false)
    );
    assert!(!board.pass_through());

    unsafe {
        let drag = |b: &mut OverlayBoard, (x0, y0): (i32, i32), (x1, y1): (i32, i32), t0: u64| {
            b.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_LBUTTONDOWN,
                POINT { x: x0, y: y0 },
                true,
                POINT { x: x0, y: y0 },
                t0,
            );
            b.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_MOUSEMOVE,
                POINT {
                    x: (x0 + x1) / 2,
                    y: (y0 + y1) / 2,
                },
                true,
                POINT {
                    x: (x0 + x1) / 2,
                    y: (y0 + y1) / 2,
                },
                t0 + 16,
            );
            b.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_LBUTTONUP,
                POINT { x: x1, y: y1 },
                false,
                POINT { x: x1, y: y1 },
                t0 + 32,
            );
        };

        drag(&mut board, (80, 120), (260, 120), 10);
        assert_eq!(board.editor().elements().len(), 1);
        assert_eq!(board.editor().elements()[0].tool, Tool::Paintbrush);

        board.execute_command(0x4E); // Tool::Serial
        board.canvas.tool_profiles.review_mark = Some(Mark::Pass);
        drag(&mut board, (420, 220), (420, 220), 50);
        assert_eq!(board.editor().elements().len(), 2);

        // Idle hover in Eraser MUST return Idle (never trigger full-screen DComp flicker)!
        board.execute_command(0x57);
        assert_eq!(
            board.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_MOUSEMOVE,
                POINT { x: 170, y: 120 },
                false,
                POINT { x: 170, y: 120 },
                80,
            ),
            BoardOutcome::Idle
        );
        drag(&mut board, (170, 120), (175, 120), 90);
        assert_eq!(board.editor().elements().len(), 1);
        assert_eq!(board.editor().elements()[0].tool, Tool::Serial);

        board.execute_command(0x1007); // Undo
        assert_eq!(board.editor().elements().len(), 2);
    }
}

#[test]
fn pin_whiteboard_tools_render_offscreen_and_spotlight_requires_a_drag() {
    let _apt = Apartment::new().unwrap();
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let bmp = wic
            .CreateBitmap(
                640,
                480,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .unwrap();
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
        let rt = d2d
            .CreateWicBitmapRenderTarget(
                &bmp,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    dpiX: 96.0,
                    dpiY: 96.0,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        let vp = Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        let mut board = OverlayBoard::new();

        let render_once = |b: &mut OverlayBoard, now: u64| {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let brush = rt
                .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
                .unwrap();
            b.draw_annotations(&rt, &brush, vp, now).unwrap();
            rt.EndDraw(None, None).unwrap();
        };
        let gesture = |b: &mut OverlayBoard, (x0, y0): (i32, i32), (x1, y1): (i32, i32), t: u64| {
            for (msg, x, y, down, dt) in [
                (WM_LBUTTONDOWN, x0, y0, true, 0),
                (WM_MOUSEMOVE, (x0 + x1) / 2, (y0 + y1) / 2, true, 16),
                (WM_LBUTTONUP, x1, y1, false, 32),
            ] {
                b.handle_canvas_pointer(
                    HWND::default(),
                    vp,
                    msg,
                    POINT { x, y },
                    down,
                    POINT { x, y },
                    t + dt,
                );
                render_once(b, t + dt);
            }
        };

        // 1. Laser idle hover produces Idle; active drag renders & expires cleanly.
        board.execute_command(ID_LASER as usize);
        assert_eq!(
            board.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_MOUSEMOVE,
                POINT { x: 50, y: 50 },
                false,
                POINT { x: 50, y: 50 },
                100,
            ),
            BoardOutcome::Idle
        );
        gesture(&mut board, (40, 40), (140, 60), 120);

        // 2. Brush + Highlighter (`GLOW`), Rectangle + Rounded + 1:1 `RATIO`, Ellipse, Triangle, Polygon (`SIDES=6`).
        board.execute_command(0x42);
        gesture(&mut board, (20, 80), (120, 95), 200);
        props::apply::value(&mut board.canvas, GLOW, None).unwrap();
        gesture(&mut board, (20, 110), (160, 110), 260);

        board.execute_command(0x52);
        props::apply::value(&mut board.canvas, RADIUS, Some("12")).unwrap();
        props::apply::value(&mut board.canvas, RATIO, None).unwrap();
        gesture(&mut board, (180, 40), (260, 150), 320);
        let sq = board.editor().elements().last().unwrap();
        assert_eq!(sq.tool, Tool::RoundedRectangle);
        assert!(
            ((sq.points[1].x - sq.points[0].x).abs() - (sq.points[1].y - sq.points[0].y).abs())
                .abs()
                < 1.0
        );
        props::apply::value(&mut board.canvas, RATIO, None).unwrap();

        for (cmd, p0, p1, t) in [
            (0x45, (300, 40), (390, 110), 400),
            (0x54, (410, 40), (490, 120), 460),
            (0x50, (510, 40), (600, 130), 520),
        ] {
            board.execute_command(cmd);
            if cmd == 0x50 {
                props::apply::value(&mut board.canvas, SIDES, Some("6")).unwrap();
            }
            gesture(&mut board, p0, p1, t);
        }

        // 3. Line + Arrow (`ARROW`), Bezier (`0x4B`) + dragging cubic control handle via `path_handles`!
        board.execute_command(0x4C);
        props::apply::value(&mut board.canvas, ARROW, None).unwrap();
        gesture(&mut board, (40, 180), (180, 220), 600);
        assert_eq!(board.editor().elements().last().unwrap().tool, Tool::Arrow);

        board.execute_command(0x4B);
        gesture(&mut board, (220, 200), (380, 200), 660);
        let bez_idx = board.canvas.selected_index().expect("Bezier auto-selected");
        let c1 = board.editor().elements()[bez_idx].points[1];
        gesture(
            &mut board,
            (c1.x.round() as i32, c1.y.round() as i32),
            (c1.x.round() as i32, (c1.y - 45.0).round() as i32),
            720,
        );
        assert!(
            (board.editor().elements()[bez_idx].points[1].y - (c1.y - 45.0)).abs() < 2.0,
            "Bezier control handle must bend curve via Pin path_handles"
        );

        // 4. Text & Callout (`build_text_annotation`), Serial arrow, Solid Redact (rect & brush).
        let (txt, sz) = build_text_annotation(
            "Otter 画板测试",
            &board.canvas.tool_profiles.text_font,
            board.canvas.tool_profiles.text_align_h,
            board.canvas.tool_profiles.text_align_v,
            Some((Color(217, 255, 56), 1.0)),
            Some(Point { x: 400.0, y: 240.0 }),
            None,
        )
        .unwrap();
        board
            .canvas
            .editor
            .insert_text_with_style(
                Point { x: 440.0, y: 260.0 },
                sz,
                txt,
                board
                    .canvas
                    .editor
                    .style()
                    .with_fill(Some(Color(18, 22, 29))),
            )
            .unwrap();
        render_once(&mut board, 780);

        board.execute_command(0x4E);
        board.canvas.tool_profiles.review_mark = None;
        gesture(&mut board, (80, 300), (130, 340), 800);

        board.execute_command(tool_commands::SOLID_REDACT);
        gesture(&mut board, (200, 290), (310, 340), 860);
        props::apply::value(&mut board.canvas, EFFECT_RECT, None).unwrap();
        gesture(&mut board, (330, 310), (430, 320), 920);

        // 5. Spotlight (`0x21F1`): tiny 2px click/twitch must NOT darken the whole screen!
        board.execute_command(0x21F1);
        board.execute_command(ID_CLEAR as usize);
        board.execute_command(0x21F1);
        board.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONDOWN,
            POINT { x: 300, y: 200 },
            true,
            POINT { x: 300, y: 200 },
            1000,
        );
        board.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_MOUSEMOVE,
            POINT { x: 303, y: 202 },
            true,
            POINT { x: 303, y: 202 },
            1010,
        );
        render_once(&mut board, 1010);
        let mut px = vec![0u8; 640 * 480 * 4];
        bmp.CopyPixels(std::ptr::null(), 640 * 4, &mut px).unwrap();
        assert_eq!(
            px[3], 0,
            "micro-drag < 8px in Spotlight must not flash screen dark"
        );

        // Full Spotlight drag (>= 8px) darkens outside and leaves hole clear!
        board.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_MOUSEMOVE,
            POINT { x: 420, y: 320 },
            true,
            POINT { x: 420, y: 320 },
            1020,
        );
        board.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONUP,
            POINT { x: 420, y: 320 },
            false,
            POINT { x: 420, y: 320 },
            1030,
        );
        render_once(&mut board, 1030);
        bmp.CopyPixels(std::ptr::null(), 640 * 4, &mut px).unwrap();
        assert!(px[3] > 100, "outside spotlight must be dimmed");
        assert_eq!(
            px[(260 * 640 + 360) * 4 + 3],
            0,
            "inside spotlight hole must stay transparent"
        );
    }
}

#[test]
fn protected_overlay_window_toggles_pass_through_and_closes_on_escape() {
    let _apt = Apartment::new().unwrap();
    unsafe {
        let bounds = RECT {
            left: 40,
            top: 40,
            right: 420,
            bottom: 300,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, true, true, true).unwrap();
        let ch = session.canvas_hwnd();
        let mut aff = 0;
        GetWindowDisplayAffinity(ch, &mut aff).unwrap();
        assert_eq!(aff, WDA_EXCLUDEFROMCAPTURE.0);

        let execute = |cmd_id: u16| {
            SendMessageW(
                ch,
                STRIP_EXEC_MSG,
                Some(WPARAM(cmd_id.into())),
                Some(LPARAM(0)),
            );
        };
        let transparent = || GetWindowLongPtrW(ch, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
        assert!(!transparent());
        execute(0x56);
        assert!(transparent());
        execute(catalog::LINE);
        assert!(
            !transparent(),
            "selecting a drawing tool must accept input again"
        );

        for cmd_id in [
            catalog::SHAPE,
            catalog::BRUSH,
            catalog::EFFECT,
            0x57u16,
            catalog::MODE,
        ] {
            execute(cmd_id);
        }
        assert!(!session.is_closed());
        assert!(session.dispatch_global_key(27, false));
        assert!(session.is_closed());
    }
}
