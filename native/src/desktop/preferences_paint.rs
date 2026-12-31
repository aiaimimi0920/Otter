//! Double-buffered Direct2D + ClearType compositor for `Otter.PreferencesWindow` (`WM_PAINT` and
//! `WM_PRINTCLIENT`), composing the header, settings sheet and footer in a single pass.
use super::{
    pin_layer_tree_paint::with_d2d,
    preferences_geometry::compute_layout,
    preferences_layout::{Hit, Page, PrefsState},
    preferences_paint_shortcuts, preferences_paint_tabs, preferences_paint_tabs_text,
    preferences_theme::*,
};
use crate::ui_text::text;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, SelectObject, DT_CENTER, DT_LEFT, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

pub(super) unsafe fn paint(hwnd: HWND, state: &PrefsState, dpi: u32, key_hit: Option<Hit>) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    paint_to_dc(hwnd, state, dpi, key_hit, hdc);
    let _ = EndPaint(hwnd, &ps);
}

pub(super) unsafe fn paint_to_dc(
    hwnd: HWND,
    state: &PrefsState,
    dpi: u32,
    key_hit: Option<Hit>,
    hdc: HDC,
) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    paint_client(rc, state, dpi, key_hit, hdc);
}

unsafe fn paint_client(rc: RECT, state: &PrefsState, dpi: u32, key_hit: Option<Hit>, hdc: HDC) {
    let (w, h) = ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let lay = compute_layout(state, local, dpi);
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, HGDIOBJ(bmp.0));
    let fonts = Fonts::create(dpi);

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        rt.BeginDraw();
        // Canvas & chrome hairlines
        fill_rect(rt, local, SURFACE);
        fill_rect(rt, lay.header, BAR);
        fill_rect(rt, lay.footer, BAR);
        draw_line(
            rt,
            0.0,
            lay.header.bottom as f32 - 0.5,
            w as f32,
            lay.header.bottom as f32 - 0.5,
            DIVIDER,
            1.0,
        );
        draw_line(
            rt,
            0.0,
            lay.footer.top as f32 + 0.5,
            w as f32,
            lay.footer.top as f32 + 0.5,
            DIVIDER,
            1.0,
        );

        // 7 floating Loom header tabs + close button
        let active_tab = state.page.tab_index();
        for i in 0..Page::TABS.len() {
            if let Some(trc) = lay.rect_of(Hit::Tab(i)) {
                draw_button_chrome(
                    rt,
                    trc,
                    if i == active_tab {
                        BtnKind::TabActive
                    } else {
                        BtnKind::TabIdle
                    },
                    state.hover == Some(Hit::Tab(i)),
                    false,
                    dpi,
                );
            }
        }
        if let Some(crc) = lay.rect_of(Hit::Close) {
            let hot = state.hover == Some(Hit::Close);
            if hot {
                fill_rr(rt, crc, pxf(dpi, 6.0), CONTROL_HOVER);
            }
            draw_close_x(
                rt,
                (crc.left + crc.right) as f32 * 0.5,
                (crc.top + crc.bottom) as f32 * 0.5,
                pxf(dpi, 4.5),
                if hot { TEXT } else { MUTED },
                dpi,
            );
        }

        // Footer Cancel + vibrant lime Apply
        if let Some(crc) = lay.rect_of(Hit::Cancel) {
            draw_button_chrome(
                rt,
                crc,
                BtnKind::Secondary,
                state.hover == Some(Hit::Cancel),
                false,
                dpi,
            );
        }
        if let Some(arc) = lay.rect_of(Hit::Apply) {
            draw_button_chrome(
                rt,
                arc,
                BtnKind::Primary,
                state.hover == Some(Hit::Apply),
                false,
                dpi,
            );
        }

        if state.page != Page::Shortcuts {
            preferences_paint_tabs::paint_d2d(rt, state, &lay);
        }
        if let Some(rc) = key_hit.and_then(|hit| lay.rect_of(hit)) {
            super::preferences_focus::paint_ring(rt, rc, dpi);
        }
        // Subtle 1px outer border framing the borderless window
        stroke_rr(rt, local, pxf(dpi, 8.0), LINE, pxf(dpi, 1.0));
        let _ = rt.EndDraw(None, None);

        // Header & footer ClearType text
        for (i, &p) in Page::TABS.iter().enumerate() {
            if let Some(trc) = lay.rect_of(Hit::Tab(i)) {
                let active = i == active_tab;
                let col = if active || state.hover == Some(Hit::Tab(i)) {
                    TEXT
                } else {
                    MUTED
                };
                draw_text(
                    mem,
                    if active { fonts.bold } else { fonts.body },
                    trc,
                    text(p.tab_label_key()),
                    col,
                    DT_CENTER,
                );
            }
        }
        if let Some(crc) = lay.rect_of(Hit::Cancel) {
            draw_text(mem, fonts.body, crc, text("common-cancel"), TEXT, DT_CENTER);
        }
        if let Some(arc) = lay.rect_of(Hit::Apply) {
            draw_text(
                mem,
                fonts.bold,
                arc,
                text("preferences-save"),
                ON_PRIMARY,
                DT_CENTER,
            );
        }
        if !state.status.is_empty() {
            let max_r = lay
                .rect_of(Hit::Cancel)
                .map_or(w - px(dpi, 20), |r| r.left - px(dpi, 12));
            draw_text(
                mem,
                fonts.small,
                RECT {
                    left: px(dpi, 20),
                    top: lay.footer.top,
                    right: max_r,
                    bottom: lay.footer.bottom,
                },
                &state.status,
                if state.status_is_error {
                    DANGER
                } else {
                    SIGNAL
                },
                DT_LEFT,
            );
        }

        if state.page == Page::Shortcuts {
            preferences_paint_shortcuts::paint(mem, rt, &fonts, state, &lay);
        } else {
            preferences_paint_tabs_text::paint_text(mem, &fonts, state, &lay);
        }
    });

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_pixels_tests.rs"]
mod pixels;
