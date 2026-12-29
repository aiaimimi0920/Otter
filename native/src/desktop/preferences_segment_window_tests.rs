//! Sample the actual native radio and parent-painted segment faces, not just token constants.
use super::*;
use crate::{shortcut_policy::Scope, software_dib::Bitmap};
use neuro_mini_ui::theme::Graphite;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

unsafe fn render(hwnd: HWND) -> (RECT, Bitmap) {
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client).unwrap();
    let bitmap = Bitmap::new(D2D_SIZE_U {
        width: client.right as u32,
        height: client.bottom as u32,
    })
    .unwrap();
    SendMessageW(
        hwnd,
        WM_PRINTCLIENT,
        Some(WPARAM(bitmap.dc().0 as usize)),
        Some(LPARAM(PRF_CLIENT as isize)),
    );
    (client, bitmap)
}

fn check_face(bitmap: &Bitmap, rc: RECT, theme: Graphite, selected: bool, label: &str) {
    let w = (rc.right - rc.left) as u32;
    let h = (rc.bottom - rc.top) as u32;
    let mut data = vec![0; (w * h * 4) as usize];
    bitmap
        .copy_rect(rc.left as u32, rc.top as u32, w, &mut data)
        .unwrap();
    let fill = match (theme, selected) {
        (Graphite::Dark, true) => 0x2b313a,
        (Graphite::Light, true) => 0x232d21,
        (Graphite::Dark, false) => 0x171b21,
        (Graphite::Light, false) => 0xf5f7f8,
    };
    let mut solid = 0;
    let mut lime_distance = u16::MAX;
    for pixel in data.chunks_exact(4) {
        let [b, g, r, _] = <[u8; 4]>::try_from(pixel).unwrap();
        solid += u32::from(u32::from_be_bytes([0, r, g, b]) == fill);
        // Allow antialiased glyphs without accepting a missing label or the light theme accent.
        let distance =
            u16::from(r.abs_diff(0xd9)) + u16::from(g.abs_diff(0xff)) + u16::from(b.abs_diff(0x38));
        lime_distance = lime_distance.min(distance);
    }
    assert!(
        solid > w * h / 3,
        "{label} {theme:?}: only {solid} pixels of {fill:06x} in {rc:?}"
    );
    if selected {
        assert!(
            lime_distance < 92,
            "{label} {theme:?}: missing lime label ({lime_distance})"
        );
    }
}

unsafe fn check_group(session: &mut Session, theme: Graphite, group: &[Hit]) {
    for &selected in group {
        click(session.hwnd, point_for(session, selected));
        assert!(session.host.borrow().pending_popup.is_none());
        if let Hit::Fullscreen(index) = selected {
            let policy = session.host.borrow().state.draft.shortcuts.fullscreen;
            assert_eq!(policy.enabled, index != 0);
            assert_eq!(
                policy.scope,
                if index == 2 {
                    Scope::AllFullscreen
                } else {
                    Scope::GamesOnly
                }
            );
        }
        // In clean capture mode the shadow switch also moves the segments.
        let (client, bitmap) = render(session.hwnd);
        let layout = preferences_geometry::compute_layout(
            &session.host.borrow().state,
            client,
            session.host.borrow().dpi,
        );
        let mut previous = None;
        for &hit in group {
            let rc = layout.rect_of(hit).unwrap();
            assert!(rc.top >= layout.sheet.top && rc.bottom <= layout.sheet.bottom);
            if let Some(edge) = previous {
                assert_eq!((rc.left, rc.top, rc.bottom), edge, "gap before {hit:?}");
            }
            previous = Some((rc.right, rc.top, rc.bottom));
            check_face(
                &bitmap,
                rc,
                theme,
                hit == selected,
                &format!("{hit:?} after {selected:?}"),
            );
        }
    }
}

unsafe fn bottom(session: &mut Session) {
    let mut client = RECT::default();
    GetClientRect(session.hwnd, &mut client).unwrap();
    let layout = preferences_geometry::compute_layout(
        &session.host.borrow().state,
        client,
        session.host.borrow().dpi,
    );
    wheel_to(
        session.hwnd,
        &mut session.host,
        i16::MIN,
        layout.scroll_thumb.unwrap().2,
    );
}

unsafe fn exercise(theme: Graphite, index: usize) {
    use Hit::*;
    let mut initial = draft();
    initial.storage_stats.history_count = 1;
    let mut session = Session::open(
        HWND::default(),
        Page::General,
        None,
        initial,
        None,
        Arc::new(crate::app_settings_document::Document::default()),
        true,
    )
    .unwrap();
    let hwnd = session.hwnd;
    resize(hwnd, 96, WIN_W, WIN_H);
    let picker = session.host.borrow().picker;
    SendMessageW(picker[index], BM_CLICK, None, None);
    assert_eq!(session.host.borrow().form.theme(), theme);
    for (i, radio) in picker.into_iter().enumerate() {
        let (rc, bitmap) = render(radio);
        check_face(&bitmap, rc, theme, i == index, &format!("theme {i}"));
    }
    check_group(
        &mut session,
        theme,
        &[Fullscreen(0), Fullscreen(1), Fullscreen(2)],
    );
    check_group(
        &mut session,
        theme,
        &[AiEdgeOriginal, AiEdgeOptimal1568, AiEdgeCompact1092],
    );

    click(hwnd, point_for(&session, Tab(2)));
    check_group(&mut session, theme, &[QaAfterPin, QaAfterQuickAccess]);
    check_group(&mut session, theme, &[WinCapModeClean, WinCapModeLegacy]);
    bottom(&mut session);
    check_group(
        &mut session,
        theme,
        &[RedactStyleAutoFill, RedactStyleMosaic, RedactStyleSolid],
    );

    click(hwnd, point_for(&session, Tab(3)));
    bottom(&mut session);
    check_group(&mut session, theme, &[VaultFmtPng, VaultFmtWebp]);

    // Hover only: there is no cache, history or profile attached to this session.
    click(hwnd, point_for(&session, Tab(4)));
    SendMessageW(
        hwnd,
        WM_MOUSEMOVE,
        None,
        Some(point_for(&session, HistoryClear)),
    );
    assert_eq!(session.host.borrow().state.hover, Some(HistoryClear));
    let (client, bitmap) = render(hwnd);
    let layout = preferences_geometry::compute_layout(
        &session.host.borrow().state,
        client,
        session.host.borrow().dpi,
    );
    let rc = layout.rect_of(HistoryClear).unwrap();
    let expected = if theme == Graphite::Dark {
        0x3d1d27
    } else {
        0xf9d7de
    };
    assert_eq!(
        GetPixel(bitmap.dc(), rc.left + 6, rc.top + 6),
        crate::desktop::pin_layer_tree_paint::gdi_rgb(expected)
    );
    click(hwnd, point_for(&session, Cancel));
    assert!(matches!(session.poll(), Poll::Cancelled));
}

#[test]
fn preferences_seven_segment_groups_share_graphite_faces_and_danger_hover_follows_theme() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        for (theme, index) in [(Graphite::Dark, 2), (Graphite::Light, 1)] {
            exercise(theme, index);
        }
    });
}
