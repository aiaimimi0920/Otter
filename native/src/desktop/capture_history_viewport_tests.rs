//! Viewport clipping, zero-tear offscreen paint, empty-color collapse, and `[⌖]` recapture metadata tests.
use super::fixture::*;
use super::*;
use crate::desktop::{modal_bitmap_fixture, strip_theme};
use neuro_mini_ui::theme::{Face, Graphite, Interaction, Preference};

fn center(rc: RECT) -> POINT {
    POINT {
        x: (rc.left + rc.right) / 2,
        y: (rc.top + rc.bottom) / 2,
    }
}

// Read only our hidden client, including the native search EDIT. Never export the desktop
// or user history. Synthetic opaque previews must not be recolored by the selected theme.
unsafe fn history_pair(window: &Window, name: &str, footer_enabled: Option<bool>) {
    let hwnd = window.handle().unwrap();
    assert!(strip_theme::modeless::tracks(hwnd));
    let m = layout::Metrics::compute(hwnd, &window.state).unwrap();
    let mut preview = None;
    for (mode, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        strip_theme::publish(mode);
        assert_eq!(crate::desktop::modal_shell::theme(hwnd), Some(theme));
        // Compare the real HWNDs in client coordinates, independently of WM_PRINT.
        let edit = assert_search_is_only_child(hwnd);
        let slot = m.search_slot();
        let mut pos = POINT::default();
        let mut size = RECT::default();
        GetClientRect(edit, &mut size).unwrap();
        ClientToScreen(edit, &mut pos).ok().unwrap();
        ScreenToClient(hwnd, &mut pos).ok().unwrap();
        assert!(pos.x > slot.left && pos.x + size.right < slot.right);
        assert!(pos.y > slot.top && pos.y + size.bottom < slot.bottom);
        let (bounds, rgb) = modal_bitmap_fixture::client_rgb(hwnd);
        assert_eq!(bounds, m.client);
        let pixel = |point: POINT| {
            let index = ((point.y * bounds.right + point.x) * 3) as usize;
            u32::from_be_bytes([0, rgb[index], rgb[index + 1], rgb[index + 2]])
        };
        let c = theme.colors();
        if !caption(edit).is_empty() {
            let has_ink = (pos.y..pos.y + size.bottom)
                .any(|y| (pos.x..pos.x + m.scale(32)).any(|x| pixel(POINT { x, y }) != c.field));
            assert!(
                has_ink,
                "{name}-{suffix}: filter text missing inside the search EDIT"
            );
        }
        assert_eq!(pixel(POINT { x: 2, y: 2 }), c.panel);
        assert_eq!(
            pixel(POINT {
                x: 2,
                y: m.header_bottom + 2
            }),
            c.background
        );
        if let Some(enabled) = footer_enabled {
            let pin = m.footer_button(false);
            for (copy, hit) in [(true, grid::Hit::FooterCopy), (false, grid::Hit::FooterPin)] {
                assert_eq!(
                    grid::hit_test(&m, &window.state, center(m.footer_button(copy))),
                    Some(hit)
                );
            }
            let action = if enabled {
                Interaction::Idle
            } else {
                Interaction::Disabled
            };
            assert_eq!(
                pixel(POINT {
                    x: center(pin).x,
                    y: pin.top + m.scale(3)
                }),
                theme.style(Face::Primary, action, false).fill
            );
        } else {
            assert_eq!(pixel(center(m.color_rect(0, 0))), 0x2194a9);
            let rgb = pixel(center(m.shot_rect(1, 0)));
            assert_ne!(rgb, c.panel);
            assert_eq!(*preview.get_or_insert(rgb), rgb);
        }
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            modal_bitmap_fixture::save(
                &dir,
                &format!("{name}-{suffix}"),
                c.background,
                bounds,
                &rgb,
            );
        }
    }
}

#[test]
fn history_footer_labels_and_preview_warning_fit_at_four_scales() {
    use crate::ui_text::{format_for1, text_for, DisplayLanguage};
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    unsafe {
        let bitmap = crate::software_dib::Bitmap::new(D2D_SIZE_U {
            width: 1,
            height: 1,
        })
        .unwrap();
        let dc = bitmap.dc();
        let mut fonts = draw::PaintCache::default();
        for dpi in [96, 120, 144, 192] {
            let (ui, badge) = fonts.ensure_fonts(dpi);
            for width in [218, 320, 400, 454] {
                let client =
                    layout::rect(0, 0, layout::scaled(dpi, width), layout::scaled(dpi, 360));
                let selected = layout::Metrics::from_parts(client, dpi, 0, 24, 24, false);
                let warning = layout::Metrics::from_parts(client, dpi, 0, 24, 0, true);
                let text = selected.footer_text(true);
                let copy = selected.footer_button(true);
                let pin = selected.footer_button(false);
                assert!(text.right < copy.left || text.bottom < copy.top);
                assert!(copy.left >= 0 && copy.right < pin.left && pin.right <= client.right);
                let fits = |font: HFONT, area: RECT, label: &str, flags: DRAW_TEXT_FORMAT| {
                    let old = SelectObject(dc, font.into());
                    let mut measured = area;
                    let mut units: Vec<_> = label.encode_utf16().collect();
                    let height = DrawTextW(
                        dc,
                        &mut units,
                        &mut measured,
                        flags | DT_NOPREFIX | DT_CALCRECT,
                    );
                    SelectObject(dc, old);
                    assert!(
                        height > 0
                            && measured.right <= area.right
                            && measured.bottom <= area.bottom,
                        "{dpi} DPI, {width} DIP: {label:?} needs {measured:?} in {area:?}"
                    );
                };
                for lang in [DisplayLanguage::English, DisplayLanguage::SimplifiedChinese] {
                    let hint = format_for1(lang, "capture-history-selected-bar", "count", 24);
                    let wrap = DT_WORDBREAK | DT_EDITCONTROL;
                    fits(ui, text, &hint, wrap);
                    fits(
                        ui,
                        warning.footer_text(false),
                        text_for(lang, "capture-history-preview-unavailable"),
                        wrap,
                    );
                    fits(
                        badge,
                        copy,
                        text_for(lang, "capture-history-copy-files"),
                        DT_SINGLELINE,
                    );
                    fits(
                        badge,
                        pin,
                        text_for(lang, "capture-action-pin"),
                        DT_SINGLELINE,
                    );
                }
            }
        }
    }
}

#[test]
fn graphite_history_switch_preserves_filter_focus_scroll_selection_and_original_colors() {
    unsafe {
        let _language = modal_bitmap_fixture::access_language();
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        let palette = [
            [51, 76, 142],
            [82, 166, 134],
            [198, 136, 86],
            [123, 94, 154],
            [33, 148, 169],
        ];
        for [r, g, b] in palette {
            shared
                .borrow_mut()
                .color(crate::stroke_style::Color(r, g, b));
        }
        for i in 0..18 {
            let [r, g, b] = palette[i % palette.len()];
            screenshot(
                &shared,
                &format!("sample-{i}"),
                &sample_image(if i == 0 { 120 } else { 160 }, 96, [b, g, r, 255]),
                i as u64 + 1,
            );
        }
        let mut window = Window::new(source.0, origin("history-colors"), shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        let edit = assert_search_is_only_child(hwnd);
        let scale = |n| crate::desktop::modal_shell::px(hwnd, n);
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            scale(470),
            scale(480),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        window.state.grid.borrow_mut().hover = Some(grid::Hit::Color(1));
        history_pair(&window, "history-recent", None);

        SetWindowTextW(edit, w!("160")).unwrap();
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(3)));
        assert_eq!(window.state.filter.borrow().shots.len(), 17);
        for rank in [3, 5, 4] {
            grid_nav::update_selection(&window.state, rank, true, false);
        }
        wheel(hwnd, -120);
        let scroll = window.state.scroll.get();
        assert!(scroll > 0);
        let selected = window.state.grid.borrow().selected.clone();
        assert!(grid_nav::batch_ready(&window.state, &selected));
        let focus = GetFocus();
        history_pair(&window, "history-selected", Some(true));
        assert_eq!(assert_search_is_only_child(hwnd), edit);
        assert_eq!(caption(edit), "160");
        assert_eq!(GetFocus(), focus);
        let range = SendMessageW(edit, EM_GETSEL, None, None).0 as usize;
        assert_eq!((range & 0xffff, range >> 16), (1, 3));
        assert_eq!(window.state.scroll.get(), scroll);
        assert_eq!(window.state.filter.borrow().shots.len(), 17);
        {
            let grid = window.state.grid.borrow();
            assert_eq!(grid.focus, grid::Focus::Card(4));
            assert_eq!(grid.anchor, Some(4));
            assert_eq!(grid.selected.len(), 3);
            assert!(grid
                .selected
                .iter()
                .zip(&selected)
                .all(|(a, b)| Arc::ptr_eq(a, b)));
        }
        assert!(shared.borrow().action.is_none());
        let mut affinity = 0;
        GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_NONE.0);
        drop(window);
        assert!(!strip_theme::modeless::tracks(hwnd));
    }
}

#[test]
fn graphite_history_failed_preview_preserves_entries_and_dims_whole_batch() {
    unsafe {
        let _language = modal_bitmap_fixture::access_language();
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        let image = sample_image(160, 96, [165, 140, 80, 255]);
        screenshot(&shared, "missing", &image, 1);
        let mut window = Window::new(source.0, origin("history-preview"), shared.clone()).unwrap();
        screenshot(&shared, "ready", &image, 2);
        let data = shared.borrow().data.clone();
        let failed = shared.borrow().previews.batch(&data).unwrap().on_failure();
        shared.borrow_mut().previews.publish(failed, &data);
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        let scale = |n| crate::desktop::modal_shell::px(hwnd, n);
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            scale(470),
            scale(320),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        assert_eq!(
            &*window.state.status.borrow(),
            crate::ui_text::text("capture-history-preview-unavailable")
        );
        modal_bitmap_fixture::dialog_pair(hwnd, "history-unavailable");
        for rank in 0..2 {
            grid_nav::update_selection(&window.state, rank, true, false);
        }
        window.state.grid.borrow_mut().hover = Some(grid::Hit::FooterPin);
        history_pair(&window, "history-disabled", Some(false));
        assert_eq!(window.state.grid.borrow().selected.len(), 2);
        assert!(matches!(
            grid_nav::batch_reuse_action(&window.state),
            Some(Action::ReuseBatchUnavailable)
        ));
        assert!(Arc::ptr_eq(&data, &shared.borrow().data));
        assert!(shared.borrow().action.is_none());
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
