//! Check the seven segmented groups through their native HWND / custom paint paths.
use super::super::{
    preferences_geometry::compute_layout,
    preferences_layout::{Draft, Hit, Page, WIN_H, WIN_W},
    preferences_window::create_window,
};
use super::*;
use crate::desktop::{
    modal_bitmap_fixture::client_rgb, workspace_window_fixture::with_private_input_desktop, Window,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, SendMessageW, SetWindowPos, BM_CLICK, BM_GETCHECK, SWP_NOACTIVATE, SWP_NOZORDER,
};

#[test]
fn preferences_graphite_segment_ink_and_danger_hover_follow_draft_theme() {
    for (theme, card, bar, line, tab, edge, selected, danger, switch) in [
        (
            Graphite::Dark,
            0x1b1f26,
            0x1c2026,
            0x2d333d,
            0x2a321e,
            0x6f823f,
            0x2b313a,
            0x3d1d27,
            (0xd9ff38, 0x10150e),
        ),
        (
            Graphite::Light,
            0xffffff,
            0xffffff,
            0xdce1e4,
            0xe7f0d2,
            0x82965c,
            0x232d21,
            0xf9d7de,
            (0x232d21, 0xd9ff38),
        ),
    ] {
        let _scope = Frame::page(theme);
        assert_eq!(chrome::ink(SIGNAL), theme.colors().accent);
        assert_eq!(chrome::ink(segment_ink(true)), 0xd9ff38);
        assert_eq!(chrome::ink(segment_ink(false)), chrome::ink(MUTED));
        assert_eq!(chrome::ink(ON_PRIMARY), 0x10150e);
        assert_eq!(chrome::switch_on(), Some(switch));
        assert_eq!(
            [
                PANEL,
                BAR,
                LINE,
                DIVIDER,
                SIGNAL_SOFT,
                SIGNAL_LINE,
                SEGMENT_ON,
                DANGER_HOT
            ]
            .map(chrome::resolve),
            [card, bar, line, line, tab, edge, selected, danger]
        );
        {
            let _child = Frame::enter(theme);
            assert_eq!(chrome::resolve(PANEL), theme.colors().panel);
            assert_eq!(chrome::switch_on(), Some(switch));
            assert_eq!(chrome::ink(sheet_ink(true, true)), 0xd9ff38);
            assert_eq!(chrome::ink(sheet_ink(false, true)), theme.colors().text);
            assert_eq!(chrome::resolve(SEGMENT_ON), selected);
            assert_eq!([SIGNAL_SOFT, SIGNAL_LINE].map(chrome::resolve), [tab, edge]);
            let _sample = Frame::literal();
            for rgb in [PANEL, CONTROL, SEGMENT_ON, SIGNAL, DANGER_HOT, DANGER_SOFT] {
                assert_eq!(chrome::resolve(rgb), rgb);
            }
        }
        assert_eq!(chrome::resolve(PANEL), card);
    }
}

fn sample(bounds: RECT, rgb: &[u8], x: i32, y: i32) -> u32 {
    let at = ((y * bounds.right + x) * 3) as usize;
    u32::from_be_bytes([0, rgb[at], rgb[at + 1], rgb[at + 2]])
}

fn check_active(bounds: RECT, rgb: &[u8], rc: RECT, dpi: u32, fill: u32, name: &str) {
    let pad = px(dpi, 5);
    assert_eq!(
        sample(bounds, rgb, rc.left + pad, rc.top + pad),
        fill,
        "{name} face @ {dpi}"
    );
    // ClearType need not produce an exact RGB match. Sample only the glyph interior,
    // not the focus ring, so dark remapping of a lime label in Light cannot pass.
    let mut lime = 0usize;
    for y in rc.top + pad..rc.bottom - pad {
        for x in rc.left + pad..rc.right - pad {
            let [_, r, g, b] = sample(bounds, rgb, x, y).to_be_bytes();
            lime += usize::from(r > 130 && g > 175 && b < 105);
        }
    }
    assert!(lime > 2, "{name} missing lime label @ {dpi}: {lime}");
}

#[test]
fn preferences_window_seven_segment_groups_share_native_and_custom_pixels_at_96_and_144_dpi() {
    with_private_input_desktop(|| unsafe {
        let initial = Draft {
            general: Default::default(),
            watermark: Default::default(),
            interactions: Default::default(),
            naming: Default::default(),
            cache: Default::default(),
            recycle: Default::default(),
            shortcuts: Default::default(),
            runtime_prefs: Default::default(),
            storage_stats: Default::default(),
            restart_for_update: None,
        };
        let (hwnd, host) = create_window(HWND::default(), Page::General, None, initial).unwrap();
        let _window = Window(hwnd);
        for dpi in [96, 144] {
            // A hidden window can render the exact requested DPI independently of the
            // test monitor's work-area cap. The production resize route has separate tests.
            host.borrow_mut().dpi = dpi;
            host.borrow_mut().form.set_dpi(dpi).unwrap();
            host.borrow_mut().fonts = Fonts::create(dpi);
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                px(dpi, WIN_W),
                px(dpi, WIN_H),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client).unwrap();
            for (index, theme, fill) in [
                (1, Graphite::Light, 0x232d21),
                (2, Graphite::Dark, 0x2b313a),
            ] {
                host.borrow_mut().switch_page(hwnd, Page::General);
                let radio = host.borrow().picker[index];
                SendMessageW(radio, BM_CLICK, None, None);
                assert_eq!(host.borrow().form.theme(), theme);
                assert_eq!(SendMessageW(radio, BM_GETCHECK, None, None).0, 1);
                let (bounds, rgb) = client_rgb(radio);
                check_active(bounds, &rgb, bounds, dpi, fill, "theme radio");
                for (page, bottom, selected, neighbor) in [
                    (Page::General, false, Hit::Fullscreen(1), Hit::Fullscreen(2)),
                    (
                        Page::General,
                        false,
                        Hit::AiEdgeOptimal1568,
                        Hit::AiEdgeCompact1092,
                    ),
                    (
                        Page::Interactions,
                        false,
                        Hit::QaAfterPin,
                        Hit::QaAfterQuickAccess,
                    ),
                    (
                        Page::Interactions,
                        true,
                        Hit::WinCapModeClean,
                        Hit::WinCapModeLegacy,
                    ),
                    (
                        Page::Interactions,
                        true,
                        Hit::RedactStyleMosaic,
                        Hit::RedactStyleSolid,
                    ),
                    (Page::Naming, true, Hit::VaultFmtPng, Hit::VaultFmtWebp),
                ] {
                    host.borrow_mut().switch_page(hwnd, page);
                    if bottom {
                        let scroll = compute_layout(&host.borrow().state, client, dpi)
                            .scroll_thumb
                            .unwrap()
                            .2;
                        host.borrow_mut().state.scroll = scroll;
                        host.borrow_mut().sync_edits(hwnd);
                    }
                    host.borrow_mut()
                        .handle_hit(hwnd, selected, RECT::default());
                    let layout = compute_layout(&host.borrow().state, client, dpi);
                    let rc = layout.rect_of(selected).unwrap();
                    let adjacent = layout.rect_of(neighbor).unwrap();
                    let y = (rc.top + rc.bottom) / 2;
                    assert_eq!(rc.right, adjacent.left, "{selected:?} gap");
                    assert_eq!(layout.hit_test(rc.right - 1, y), Some(selected));
                    assert_eq!(layout.hit_test(rc.right, y), Some(neighbor));
                    let (bounds, rgb) = client_rgb(hwnd);
                    check_active(bounds, &rgb, rc, dpi, fill, &format!("{selected:?}"));
                    assert_eq!(
                        sample(bounds, &rgb, rc.right, y),
                        if index == 1 { 0xf5f7f8 } else { 0x171b21 },
                        "{selected:?} split seam @ {dpi}"
                    );
                }
            }
        }
    });
}
