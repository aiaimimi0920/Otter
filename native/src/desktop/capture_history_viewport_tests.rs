//! Viewport clipping, zero-tear offscreen paint, empty-color collapse, and `[⌖]` recapture metadata tests.
use super::fixture::*;
use super::*;

fn center(rc: RECT) -> POINT {
    POINT {
        x: (rc.left + rc.right) / 2,
        y: (rc.top + rc.bottom) / 2,
    }
}

#[test]
fn empty_colors_collapse_to_zero_and_first_row_starts_below_header() {
    unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        shared.borrow_mut().screenshot(
            crate::capture_history::image::capture(
                "only".into(),
                &sample_image(120, 90, [0, 0, 255, 255]),
                1,
            )
            .unwrap(),
        );
        let origin = Origin {
            unit: crate::workspace_id::UnitId::parse("collapse").unwrap(),
            lifetime: Default::default(),
        };
        let mut window = Window::new(source.0, origin, shared.clone()).unwrap();
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        assert_eq!(child_windows(hwnd).len(), 1);
        let m = layout::Metrics::compute(hwnd, &window.state).unwrap();
        assert_eq!(m.shots_top, m.top_pad);
        assert!(
            m.shot_rect(0, 0).top < layout::scaled(m.dpi, 64),
            "first row top={} must start below sticky header without 252 DIP blank gap",
            m.shot_rect(0, 0).top
        );
    }
}

#[test]
fn offscreen_scroll_clips_red_cards_strictly_below_sticky_header() {
    unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        let red = sample_image(120, 90, [0, 0, 255, 255]);
        for i in 0..12 {
            shared.borrow_mut().screenshot(
                crate::capture_history::image::capture(format!("r{i}"), &red, i as u64 + 1)
                    .unwrap(),
            );
        }
        let origin = Origin {
            unit: crate::workspace_id::UnitId::parse("clip").unwrap(),
            lifetime: Default::default(),
        };
        let mut window = Window::new(source.0, origin, shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        assert_eq!(child_windows(hwnd).len(), 1);
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            470,
            320,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        wheel(hwnd, -240);
        let scroll = window.state.scroll.get();
        let m = layout::Metrics::compute(hwnd, &window.state).unwrap();
        assert!(scroll > 0 && m.shot_rect(0, scroll).top < m.header_bottom);

        let bitmap = draw::render_offscreen(hwnd, &window.state);
        let width = bitmap.size.width as usize;
        let header_rows = (m.header_bottom as usize).min(bitmap.size.height as usize);
        let pixels = bitmap.pixels();
        let is_red = |px: &[u8; 4]| px[2] > 200 && px[1] < 40 && px[0] < 40;
        let footer_rows = (m.footer_top as usize).min(bitmap.size.height as usize);
        let (body, footer) = pixels.split_at(footer_rows * width);
        let (header, content) = body.split_at(header_rows * width);
        assert!(
            !header.iter().any(is_red),
            "red cards bleed into sticky header"
        );
        assert!(
            content.iter().any(is_red),
            "expected visible red card pixels"
        );
        assert!(!footer.iter().any(is_red), "red cards bleed into footer");
    }
}

#[test]
fn legacy_json_omits_recapture_and_region_metadata_queues_recapture_action() {
    unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        let legacy_json = r#"{"colors":[],"screenshots":[{"id":"old","thumbnail":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==","width":1,"height":1,"at":1}]}"#;
        let legacy = crate::capture_history::Data::decode(legacy_json.as_bytes()).unwrap();
        assert!(legacy.screenshots[0].last_region().is_none());
        let shot_legacy = legacy.screenshots[0].clone();

        let rect = [40, 50, 240, 170];
        let monitors = vec![[0, 0, 1920, 1080]];
        let shot_with_region = crate::capture_history::image::capture_with_region(
            "new".into(),
            &sample_image(200, 120, [0, 128, 255, 255]),
            2,
            Some(rect),
            monitors.clone(),
        )
        .unwrap();
        {
            let mut v = shared.borrow_mut();
            v.screenshot(shot_legacy);
            v.screenshot(shot_with_region);
        }
        let origin = Origin {
            unit: crate::workspace_id::UnitId::parse("recap").unwrap(),
            lifetime: Default::default(),
        };
        let mut window = Window::new(source.0, origin, shared.clone()).unwrap();
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        let m = layout::Metrics::compute(hwnd, &window.state).unwrap();

        // Index 0 is newest ("new" with region); index 1 is legacy ("old" without region).
        let recap_pt = center(m.recapture_rect(m.shot_rect(0, 0)));
        assert_eq!(
            grid::hit_test(&m, &window.state, recap_pt),
            Some(grid::Hit::CardRecapture(0))
        );
        let legacy_pt = center(m.recapture_rect(m.shot_rect(1, 0)));
        assert_eq!(
            grid::hit_test(&m, &window.state, legacy_pt),
            Some(grid::Hit::Card(1))
        );

        let lp = Some(LPARAM(
            (recap_pt.x as isize & 0xFFFF) | ((recap_pt.y as isize & 0xFFFF) << 16),
        ));
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), lp);
        SendMessageW(hwnd, WM_LBUTTONUP, None, lp);
        let action = shared.borrow_mut().action.take();
        assert!(
            matches!(action, Some((_, Action::Recapture(last))) if last.rect() == rect && last.topology() == monitors.as_slice())
        );
    }
}

#[test]
fn short_viewport_bounds_the_scrollbar_at_high_dpi() {
    for dpi in [96, 144, 192, 288] {
        let scale = |v| layout::scaled(dpi, v);
        let client = layout::rect(0, 0, scale(100), scale(60));
        let metrics = layout::Metrics::from_parts(client, dpi, 1, 24, 0, false);
        let thumb = metrics.scrollbar_thumb(metrics.max_scroll).unwrap();
        assert!(thumb.top > metrics.header_bottom && thumb.bottom < metrics.footer_top);
        let empty = layout::Metrics::from_parts(client, dpi, 1, 24, 2, false);
        assert!(empty.scrollbar_thumb(0).is_none());
    }
}

#[test]
fn hovered_color_tooltip_renders_above_adjacent_cards_without_occlusion() {
    unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        shared
            .borrow_mut()
            .color(crate::stroke_style::Color(255, 0, 170));
        let green = sample_image(120, 90, [0, 255, 0, 255]);
        for i in 0..3 {
            screenshot(&shared, &format!("g{i}"), &green, i as u64 + 1);
        }
        let mut window = Window::new(source.0, origin("tip"), shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        window.state.grid.borrow_mut().hover = Some(grid::Hit::Color(0));
        let m = layout::Metrics::compute(hwnd, &window.state).unwrap();
        let chip = m.color_rect(0, 0);
        let card = m.shot_rect(0, 0);
        let (w, h, gap) = (m.scale(66), m.scale(20), m.scale(4));
        let pill_top = chip.bottom.max(m.header_bottom) + gap;
        let pill_bottom = pill_top + h;
        assert!(pill_bottom > card.top, "tooltip must overlap card row");
        let mid_y = ((card.top + pill_bottom) / 2) as usize;
        let mid_x = (chip.left + w / 3) as usize;
        let bitmap = draw::render_offscreen(hwnd, &window.state);
        let px = bitmap.pixels()[mid_y * bitmap.size.width as usize + mid_x];
        assert!(
            !(px[1] > 180 && px[0] < 50 && px[2] < 50),
            "green card pixel {px:?} occluded color hover tooltip"
        );
    }
}
