//! Regression tests for `OverlayBoard` & `OverlayWindowSession` modal-reentrancy safety
//! and cross-`ID2D1Factory` cache invalidation (`D2DERR_WRONG_FACTORY` prevention).
use super::*;
use crate::{
    desktop::{
        edit_properties::{self as props, DASH},
        overlay_board_strip::STRIP_EXEC_MSG,
        overlay_board_text::InlineBoardEdit,
        overlay_board_window::OverlayWindowSession,
        tool_commands,
        tool_panel::strip::catalog,
        Apartment,
    },
    viewport::{Point, Viewport},
};
use std::cell::RefCell;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::{
        Direct2D::{
            D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
            D2D1_RENDER_TARGET_PROPERTIES,
        },
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    UI::WindowsAndMessaging::{
        GetWindowRect, SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_TIMER,
    },
};

#[test]
fn text_and_three_stage_callout_use_pin_inline_edit_without_modal_dialog() {
    let _apt = Apartment::new().unwrap();
    let vp = Viewport {
        origin: Point::default(),
        scale: 1.0,
    };
    let board = RefCell::new(OverlayBoard::new());

    // 1. Plain Text click (`< 8px`): unwrapped free inline text (`geometry == None`), then click to re-edit in place.
    board.borrow_mut().execute_command(0x58);
    let click_out = unsafe {
        let mut b = board.borrow_mut();
        b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONDOWN,
            POINT { x: 40, y: 50 },
            true,
            POINT { x: 40, y: 50 },
            10,
        );
        b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONUP,
            POINT { x: 42, y: 51 },
            false,
            POINT { x: 42, y: 51 },
            26,
        )
    };
    let BoardOutcome::BeginInlineText(spec) = click_out else {
        panic!("expected BeginInlineText on plain text click, got {click_out:?}");
    };
    assert!(
        spec.geometry.is_none(),
        "click must create unwrapped free text"
    );
    assert!(!spec.is_callout());
    assert!(!board.borrow_mut().trail.advance(42));
    board
        .borrow_mut()
        .finish_inline_draft(&spec, "点击自由文本", true);
    assert_eq!(board.borrow().editor().elements().len(), 1);

    // Clicking existing text opens in-place inline edit (`index == Some(0)`).
    let reedit_out = unsafe {
        board.borrow_mut().handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONDOWN,
            POINT { x: 48, y: 56 },
            true,
            POINT { x: 48, y: 56 },
            60,
        )
    };
    let BoardOutcome::BeginInlineText(reedit_spec) = reedit_out else {
        panic!("clicking existing text must re-edit inline");
    };
    assert_eq!(reedit_spec.index, Some(0));
    assert_eq!(reedit_spec.initial_text, "点击自由文本");
    board
        .borrow_mut()
        .finish_inline_draft(&reedit_spec, "原地修改后文本", true);
    assert_eq!(board.borrow().editor().elements().len(), 1);

    // 2. Plain Text drag (`>= 8px`): wrapped text box at dragged width (`180px`).
    let drag_out = unsafe {
        let mut b = board.borrow_mut();
        b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONDOWN,
            POINT { x: 40, y: 120 },
            true,
            POINT { x: 40, y: 120 },
            80,
        );
        b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_MOUSEMOVE,
            POINT { x: 220, y: 156 },
            true,
            POINT { x: 220, y: 156 },
            96,
        );
        b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONUP,
            POINT { x: 220, y: 156 },
            false,
            POINT { x: 220, y: 156 },
            112,
        )
    };
    let BoardOutcome::BeginInlineText(box_spec) = drag_out else {
        panic!("expected wrapped BeginInlineText on drag");
    };
    assert_eq!(box_spec.geometry.unwrap().width(), 180.0);
    board
        .borrow_mut()
        .finish_inline_draft(&box_spec, "拖拽折行文本框", true);
    assert_eq!(board.borrow().editor().elements().len(), 2);

    // 3. 3-Stage Callout Bubble: Stage 1 (place bubble) -> Stage 2 (aim & click tail) -> Stage 3 (compact inline EDIT).
    board.borrow_mut().execute_command(tool_commands::CALLOUT);
    unsafe {
        let mut b = board.borrow_mut();
        assert_eq!(
            b.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_LBUTTONDOWN,
                POINT { x: 260, y: 140 },
                true,
                POINT { x: 260, y: 140 },
                140,
            ),
            BoardOutcome::Repaint
        );
        assert_eq!(
            b.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_LBUTTONUP,
                POINT { x: 260, y: 140 },
                false,
                POINT { x: 260, y: 140 },
                156,
            ),
            BoardOutcome::Repaint
        );
        assert!(
            b.is_aiming_callout(),
            "Stage 1 release must enter Stage 2 aiming"
        );
        assert_eq!(
            b.handle_canvas_pointer(
                HWND::default(),
                vp,
                WM_MOUSEMOVE,
                POINT { x: 180, y: 80 },
                false,
                POINT { x: 180, y: 80 },
                172,
            ),
            BoardOutcome::Repaint
        );
        b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONDOWN,
            POINT { x: 180, y: 80 },
            true,
            POINT { x: 180, y: 80 },
            188,
        );
        let stage3 = b.handle_canvas_pointer(
            HWND::default(),
            vp,
            WM_LBUTTONUP,
            POINT { x: 180, y: 80 },
            false,
            POINT { x: 180, y: 80 },
            204,
        );
        drop(b);
        let BoardOutcome::BeginInlineText(callout_spec) = stage3 else {
            panic!("Stage 2 release must enter Stage 3 inline typing");
        };
        assert!(callout_spec.is_callout());
        assert_eq!(callout_spec.tip, Some(Point { x: 180.0, y: 80.0 }));

        let session = OverlayWindowSession::spawn(
            HWND::default(),
            RECT {
                left: 0,
                top: 0,
                right: 500,
                bottom: 360,
            },
            false,
            true,
            true,
        )
        .unwrap();
        let mut affinity = 0;
        GetWindowDisplayAffinity(session.canvas_hwnd(), &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let init_sz = board.borrow_mut().sync_inline_frame(&callout_spec, "");
        let inline = InlineBoardEdit::spawn(
            session.canvas_hwnd(),
            session.canvas_hwnd(),
            vp,
            (*callout_spec).clone(),
            init_sz,
        )
        .unwrap();
        GetWindowDisplayAffinity(inline.popup_hwnd(), &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let mut rc = RECT::default();
        GetWindowRect(inline.popup_hwnd(), &mut rc).unwrap();
        assert!(
            (rc.right - rc.left) <= 190 && (rc.bottom - rc.top) <= 64,
            "inline editor must match bubble bounds, never pop up a giant dialog: {rc:?}"
        );
        drop(inline);
        board
            .borrow_mut()
            .finish_inline_draft(&callout_spec, "三阶段引线气泡", true);
    }
    assert_eq!(board.borrow().editor().elements().len(), 3);
}

#[test]
fn draw_annotations_rebuilds_d2d_cache_across_independent_factories_without_wrong_factory_error() {
    let _apt = Apartment::new().unwrap();
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let vp = Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        let mut board = OverlayBoard::new();

        // Populate every D2D factory-cached stroke kind (`Paintbrush`, `Bezier`, `Polygon`, dashed `Rectangle`, `Text`).
        for (cmd, (x0, y0), (x1, y1), t) in [
            (0x4Ausize, (20, 20), (160, 50), 10u64),
            (0x4Busize, (30, 70), (190, 120), 50u64),
            (0x50usize, (40, 140), (150, 220), 90u64),
            (0x52usize, (180, 30), (280, 110), 130u64),
        ] {
            board.execute_command(cmd);
            if cmd == 0x52 {
                props::apply::value(&mut board.canvas, DASH, Some("1")).unwrap();
            }
            for (msg, x, y, down, dt) in [
                (WM_LBUTTONDOWN, x0, y0, true, 0),
                (WM_MOUSEMOVE, (x0 + x1) / 2, (y0 + y1) / 2, true, 16),
                (WM_LBUTTONUP, x1, y1, false, 32),
            ] {
                board.handle_canvas_pointer(
                    HWND::default(),
                    vp,
                    msg,
                    POINT { x, y },
                    down,
                    POINT { x, y },
                    t + dt,
                );
            }
        }
        board.finish_prompt_text(
            Point { x: 60.0, y: 200.0 },
            Point { x: 180.0, y: 240.0 },
            true,
            Some("跨工厂渲染".into()),
        );

        // Render against two completely independent single-threaded `ID2D1Factory` instances
        // (matching `LiveWindow` `Surface` reconstruction across resize/minimize/restore).
        for step in 0..2 {
            let bmp = wic
                .CreateBitmap(
                    320,
                    260,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )
                .unwrap();
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let rt = factory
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
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let brush = rt
                .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
                .unwrap();
            board
                .draw_annotations(&rt, &brush, vp, 300 + step * 50)
                .expect("draw_annotations must succeed on fresh factory");
            rt.EndDraw(None, None)
                .expect("EndDraw must never fail with D2DERR_WRONG_FACTORY");
        }
    }
}

#[test]
fn overlay_window_remains_open_after_alternating_tool_and_timer_messages() {
    let _apt = Apartment::new().unwrap();
    unsafe {
        let bounds = RECT {
            left: 30,
            top: 30,
            right: 360,
            bottom: 240,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, false, true, true).unwrap();
        let ch = session.canvas_hwnd();
        for id in [
            catalog::SHAPE,
            catalog::LINE,
            catalog::BRUSH,
            catalog::LABEL,
            catalog::EFFECT,
        ] {
            SendMessageW(
                ch,
                STRIP_EXEC_MSG,
                Some(WPARAM(id as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(ch, WM_TIMER, Some(WPARAM(0x5742)), Some(LPARAM(0)));
        }
        assert!(!session.is_closed());
    }
}
