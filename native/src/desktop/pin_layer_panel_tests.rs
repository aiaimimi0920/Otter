//! Document-space geometry and input contracts; no dependence on desktop focus.
use super::*;

fn pixels(data: Vec<u8>) -> Pixels {
    let budget = pixels::reserve(data.capacity()).unwrap();
    Pixels::from_reserved(data, budget)
}

#[test]
fn preview_and_capture_share_letterboxing_and_last_pixel_mapping() {
    let rc = RECT {
        left: 10,
        top: 20,
        right: 410,
        bottom: 320,
    };
    let size = (3840, 2160);
    let r = paint::fit(size, rc);
    assert_eq!((r.left, r.top, r.right, r.bottom), (10, 57, 410, 282));
    for (point, expected) in [
        ((10, 57), (0, 0)),
        ((409, 281), (3839, 2159)),
        ((-15, 582), (0, 2159)),
        ((500, -62), (3839, 0)),
    ] {
        assert_eq!(
            paint::source(
                size,
                r,
                POINT {
                    x: point.0,
                    y: point.1
                }
            ),
            expected
        );
    }
}

#[test]
fn layer_row_hit_matches_drawn_boundaries_with_uneven_dpi_rounding() {
    let r = RECT {
        left: 4,
        top: 7,
        right: 390,
        bottom: 214,
    };
    for i in 0..ROWS {
        let y = |k| r.top + (r.bottom - r.top) * k as i32 / ROWS as i32;
        for line in [y(i), y(i + 1) - 1] {
            assert_eq!(gestures::row_index(r, POINT { x: 12, y: line }), Some(i));
        }
    }
    for (x, y) in [(3, 40), (390, 20), (4, 6), (4, 214)] {
        assert_eq!(gestures::row_index(r, POINT { x, y }), None);
    }
}

#[test]
fn checker_preview_does_not_expose_transparent_rgb_or_modify_the_source() {
    let src = pixels(vec![250, 150, 55, 0, 0, 50, 100, 255]);
    let preview = paint::Thumbnail::new((2, 1), &src).unwrap();
    assert_eq!(&preview.image[..4], &[182, 182, 182, 255]);
    assert_eq!(
        &preview.image[preview.image.len() - 4..],
        &[0, 50, 100, 255]
    );
    assert_eq!(&*src, &[250, 150, 55, 0, 0, 50, 100, 255]);
    assert!(paint::Thumbnail::new((2, 2), &src).is_none());
}

#[test]
fn reversed_box_and_lasso_produce_identical_hard_masks_and_copy_only_inside() {
    let size = (6, 4);
    let mut selection = None;
    assert!(mask::select(&mut selection, BOX, vec![(4, 2), (2, 1)], 8));
    let rect = selection.as_ref().unwrap().rasterize(size).unwrap();
    assert!(mask::select(
        &mut selection,
        LASSO,
        vec![(2, 1), (5, 1), (5, 3), (2, 3)],
        8
    ));
    let polygon = selection.as_ref().unwrap().rasterize(size).unwrap();
    assert_eq!(rect, polygon);
    for (i, pixel) in rect.chunks_exact(4).enumerate() {
        let selected = (2..=4).contains(&(i % 6)) && (1..=2).contains(&(i / 6));
        assert_eq!(
            pixel,
            if selected { &[0; 4] } else { &[255; 4] },
            "pixel {i}"
        );
    }
    let original =
        LayerStack::from_base(size, pixels([12, 42, 18, 255].repeat(24)), "Base".into()).unwrap();
    let next = original.edited(Edit::CopyMask(polygon)).unwrap();
    assert_eq!(next.layers.len(), 2);
    assert_eq!(next.layers[1].size, (3, 2));
    assert_eq!(next.layers[1].offset, (2, 1));
    assert_eq!(&*next.layers[1].pixels, &[12, 42, 18, 255].repeat(6));
    assert_eq!(original.layers.len(), 1);
}

#[test]
fn brush_selection_joins_coalesced_moves_and_preserves_prior_strokes_on_rejection() {
    let mut selection = None;
    assert!(mask::select(&mut selection, MASK, vec![(0, 0), (11, 0)], 1));
    assert!(mask::select(&mut selection, MASK, vec![(11, 5)], 1));
    assert!(!mask::select(
        &mut selection,
        MASK,
        vec![(5, 5); mask::MAX_POINTS],
        1
    ));
    let bytes = selection.unwrap().rasterize((12, 6)).unwrap();
    let alpha = |x: usize, y: usize| bytes[(y * 12 + x) * 4 + 3];
    for x in 0..12 {
        assert_eq!(alpha(x, 0), 0);
        assert_eq!(alpha(x, 3), 255);
    }
    assert_eq!(alpha(11, 5), 0);
    assert_eq!(alpha(10, 5), 0);
    assert_eq!(alpha(9, 5), 255);
    assert_eq!(alpha(5, 5), 255);
}

#[test]
fn malformed_or_over_budget_selection_never_falls_back_to_whole_image() {
    assert!(Selection::Lasso(vec![(0, 0), (1, 0), (2, 0)])
        .rasterize((8, 8))
        .is_none());
    let path = (0..mask::MAX_POINTS)
        .map(|i| (i % 2 * 513) as i32)
        .map(|v| (v, v))
        .collect();
    assert!(Selection::Paint(vec![(1, path)])
        .rasterize((514, 514))
        .is_none());
}

unsafe fn check_live_panel(h: HWND) {
    use crate::desktop::{modal_bitmap_fixture as fixture, strip_theme};
    use neuro_mini_ui::theme::{Graphite, Preference};

    let child = |id: u16| {
        let mut r = RECT::default();
        GetWindowRect(GetDlgItem(Some(h), id.into()).unwrap(), &mut r).unwrap();
        let mut origin = POINT {
            x: r.left,
            y: r.top,
        };
        assert!(ScreenToClient(h, &mut origin).as_bool());
        (origin.x, origin.y, r.right - r.left, r.bottom - r.top)
    };
    let list = child(LIST);
    let preview = child(PREVIEW);
    assert!(strip_theme::modeless::tracks(h));
    for (mode, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        strip_theme::publish(mode);
        assert_eq!(modal_shell::theme(h), Some(theme));
        assert_eq!(child(LIST), list);
        assert_eq!(child(PREVIEW), preview);
        let (r, rgb) = fixture::client_rgb(h);
        let pixel = |x: i32, y: i32| {
            let i = ((y * r.right + x) * 3) as usize;
            u32::from_be_bytes([0, rgb[i], rgb[i + 1], rgb[i + 2]])
        };
        let c = theme.colors();
        // The second row from the top is selected. Sample before the text inset.
        let y = list.1 + 3 * list.3 / (2 * ROWS as i32);
        assert_eq!(pixel(list.0 + 1, y), c.accent, "{suffix} marker");
        assert_eq!(pixel(list.0 + modal_shell::px(h, 5), y), c.control);
        assert_eq!(pixel(list.0 + 1, list.1 + 2), c.panel);
        let (x, y, w, height) = preview;
        assert_eq!(pixel(x + w / 2, y + height / 2), 0x5d3312, "{suffix} image");
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            fixture::save(
                &dir,
                &format!("layers-panel-{suffix}"),
                c.background,
                r,
                &rgb,
            );
        }
    }
}

#[test]
fn hidden_native_panel_routes_tools_rejects_bad_fields_and_paints_committed_preview() {
    // Keep this modeless fixture hidden. Skip only the production modal
    // visibility/affinity setup, never the input and owner-draw procedures.
    unsafe extern "system" fn hidden(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(h, USER, lp.0);
            return 1;
        }
        proc(h, msg, wp, lp)
    }
    struct Window(HWND);
    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = crate::desktop::modal_bitmap_fixture::access_language();
        let size = (8, 4);
        let src = pixels([18, 51, 93, 255].repeat(32));
        let stack = LayerStack::from_base(size, src.clone(), "Base".into()).unwrap();
        // Only transparent additions: the original committed thumbnail stays valid.
        let layers = [
            Edit::Blank,
            Edit::Rename("Guides".into()),
            Edit::ToggleVisible,
            Edit::Blank,
            Edit::Rename("Shadow".into()),
            Edit::Opacity(95),
            Edit::Blank,
            Edit::Rename("Label".into()),
            Edit::Blank,
            Edit::Rename("Frame".into()),
            Edit::ToggleLock,
        ]
        .into_iter()
        .try_fold(stack.clone(), |s, edit| s.edited(edit))
        .unwrap();
        let layers = layers.edited(Edit::Select(layers.layers[3].id)).unwrap();
        let mut panel = Panel {
            size,
            ..Panel::default()
        };
        let dialog = RefCell::new(Dialog {
            panel: &mut panel,
            stack: &stack,
            active: &stack.layers[0],
            preview: paint::Thumbnail::new(size, &src).unwrap(),
            ink: RefCell::default(),
            first: 0,
            drag: None,
            action: None,
            can_undo: true,
            can_redo: false,
        });
        let template = layout::template();
        let h = CreateDialogIndirectParamW(
            None,
            template.as_ptr().cast(),
            None,
            Some(hidden),
            LPARAM(&dialog as *const _ as isize),
        )
        .unwrap();
        let window = Window(h);
        layout::install(h).unwrap();
        dialog.borrow().init(h);
        assert!(!IsWindowVisible(h).as_bool());
        let child = |id: u16| GetDlgItem(Some(h), id.into()).unwrap();
        assert!(IsWindowEnabled(child(UNDO)).as_bool());
        for id in [REDO, MERGE, DELETE, COPY, CLEAR] {
            assert!(!IsWindowEnabled(child(id)).as_bool(), "control {id}");
        }
        let click = |id: u16| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id.into())),
                Some(LPARAM(child(id).0 as isize)),
            );
        };
        click(BRUSH);
        assert_eq!(dialog.borrow().panel.tool, BRUSH);
        controls::value(h, OPACITY, "101");
        click(FADE);
        assert!(dialog.borrow().action.is_none());
        assert_eq!(stack.layers[0].opacity, 255);
        controls::value(h, OPACITY, "50");
        assert!(matches!(
            dialog.borrow_mut().command(h, FADE),
            Some(Action::Edit(Edit::Opacity(128)))
        ));
        let preview = child(PREVIEW);
        assert_eq!(
            SendMessageW(preview, WM_NCHITTEST, None, None).0,
            HTTRANSPARENT as isize
        );
        let mut rc = RECT::default();
        GetClientRect(preview, &mut rc).unwrap();
        assert!(rc.right > 0 && rc.bottom > 0);
        let screen = GetDC(Some(h));
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, rc.right, rc.bottom);
        let old = SelectObject(dc, bitmap.into());
        let item = DRAWITEMSTRUCT {
            CtlID: PREVIEW.into(),
            hwndItem: preview,
            hDC: dc,
            rcItem: rc,
            ..Default::default()
        };
        let draw = || {
            SendMessageW(
                h,
                WM_DRAWITEM,
                Some(WPARAM(PREVIEW.into())),
                Some(LPARAM(&item as *const _ as isize)),
            );
            GetPixel(dc, rc.right / 2, rc.bottom / 2)
        };
        let pixel = draw();
        click(MASK);
        let selected = dialog.borrow_mut().select_path(vec![(4, 2)]);
        let marked = draw();
        use neuro_mini_ui::theme::{Graphite, Preference};
        crate::desktop::strip_theme::publish(Preference::Light);
        let light_marked = draw();
        crate::desktop::strip_theme::publish(Preference::Dark);
        let dark_marked = draw();
        click(CLEAR);
        let cleared = draw();
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(Some(h), screen);
        assert!(selected);
        assert_eq!(pixel, modal_shell::bgr(0x5D3312));
        assert_eq!(marked, modal_shell::bgr(modal_shell::accent()));
        assert_eq!(
            light_marked,
            modal_shell::bgr(Graphite::Light.colors().accent)
        );
        assert_eq!(dark_marked, marked);
        assert_eq!(cleared, pixel);

        {
            let mut d = dialog.borrow_mut();
            d.stack = &layers;
            d.active = &layers.layers[3];
            d.init(h);
        }
        click(BRUSH);
        controls::value(h, OPACITY, "50");
        check_live_panel(h);
        assert_eq!(dialog.borrow().panel.tool, BRUSH);
        assert_eq!(dialog.borrow().panel.rgb, 0xff5147);
        assert!(dialog.borrow().action.is_none());
        assert!(matches!(
            dialog.borrow_mut().command(h, FADE),
            Some(Action::Edit(Edit::Opacity(128)))
        ));
        assert_eq!(layers.layers[3].opacity, 255);
        drop(window);
        assert!(!crate::desktop::strip_theme::modeless::tracks(h));
    });
}
