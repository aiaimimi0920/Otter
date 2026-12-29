//! Offscreen double-buffered CaptureHistory painting with strict IntersectClipRect viewport clipping.
use super::{
    card_paint, chrome,
    layout::{rect, Metrics},
    *,
};
use crate::desktop::{buffered_paint, modal_shell, strip_theme};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

#[derive(Default)]
pub(super) struct PaintCache {
    dpi: u32,
    ui_font: Option<HFONT>,
    badge_font: Option<HFONT>,
    fallback: Option<crate::software_dib::Bitmap>,
}

impl PaintCache {
    pub(super) unsafe fn ensure_fonts(&mut self, dpi: u32) -> (HFONT, HFONT) {
        let dpi = dpi.max(96);
        if self.dpi != dpi || self.ui_font.is_none() || self.badge_font.is_none() {
            self.release_fonts();
            self.dpi = dpi;
            self.ui_font = Some(make_font(layout::scaled(dpi, 13), 400));
            self.badge_font = Some(make_font(layout::scaled(dpi, 12), 600));
        }
        (self.ui_font.unwrap(), self.badge_font.unwrap())
    }

    fn ensure_fallback(&mut self, width: u32, height: u32) -> Option<&crate::software_dib::Bitmap> {
        let reuse = self
            .fallback
            .as_ref()
            .is_some_and(|b| b.size.width == width && b.size.height == height);
        if !reuse {
            self.fallback = crate::software_dib::Bitmap::new(D2D_SIZE_U { width, height }).ok();
        }
        self.fallback.as_ref()
    }

    unsafe fn release_fonts(&mut self) {
        let stock = GetStockObject(DEFAULT_GUI_FONT);
        for font in [self.ui_font.take(), self.badge_font.take()]
            .into_iter()
            .flatten()
        {
            if font.0 != stock.0 {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

impl Drop for PaintCache {
    fn drop(&mut self) {
        unsafe {
            self.release_fonts();
        }
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
    let font = CreateFontW(
        -height.max(8),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
        w!("Microsoft YaHei UI"),
    );
    if font.is_invalid() {
        HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
    } else {
        font
    }
}

pub(super) unsafe fn apply_search_font(hwnd: HWND, state: &State) {
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
    let (ui_font, _) = state.paint.borrow_mut().ensure_fonts(dpi);
    if let Ok(edit) = GetDlgItem(Some(hwnd), search::ID as i32) {
        SendMessageW(
            edit,
            WM_SETFONT,
            Some(WPARAM(ui_font.0 as usize)),
            Some(LPARAM(1)),
        );
    }
}

pub(super) unsafe fn paint(hwnd: HWND, state: &State) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    render_to_dc(hwnd, state, dc);
    let _ = EndPaint(hwnd, &ps);
}

pub(super) unsafe fn render_to_dc(hwnd: HWND, state: &State, target_dc: HDC) {
    let Ok(metrics) = Metrics::compute(hwnd, state) else {
        return;
    };
    let (w, h) = (
        metrics.client.right - metrics.client.left,
        metrics.client.bottom - metrics.client.top,
    );
    if w <= 0 || h <= 0 {
        return;
    }
    let (ui_font, badge_font) = state.paint.borrow_mut().ensure_fonts(metrics.dpi);
    let search_focused =
        GetDlgItem(Some(hwnd), search::ID as i32).is_ok_and(|edit| GetFocus() == edit);
    if let Ok(Some(frame)) = buffered_paint::Frame::begin(target_dc, &metrics.client) {
        render_scene(
            state,
            frame.dc,
            &metrics,
            ui_font,
            badge_font,
            search_focused,
        );
        if frame.commit().is_ok() {
            return;
        }
    }
    let mut cache = state.paint.borrow_mut();
    if let Some(dib) = cache.ensure_fallback(w as u32, h as u32) {
        render_scene(
            state,
            dib.dc(),
            &metrics,
            ui_font,
            badge_font,
            search_focused,
        );
        let _ = BitBlt(target_dc, 0, 0, w, h, Some(dib.dc()), 0, 0, SRCCOPY);
    }
}

#[cfg(test)]
pub(super) unsafe fn render_offscreen(hwnd: HWND, state: &State) -> crate::software_dib::Bitmap {
    let m = Metrics::compute(hwnd, state).unwrap();
    let size = D2D_SIZE_U {
        width: m.client.right.max(1) as u32,
        height: m.client.bottom.max(1) as u32,
    };
    let bitmap = crate::software_dib::Bitmap::new(size).unwrap();
    render_to_dc(hwnd, state, bitmap.dc());
    let _ = GdiFlush();
    bitmap
}

unsafe fn render_scene(
    state: &State,
    dc: HDC,
    m: &Metrics,
    ui_font: HFONT,
    badge_font: HFONT,
    search_focused: bool,
) {
    let c = strip_theme::current().colors();
    modal_shell::aa::fill(dc, m.client, c.background);
    let grid = state.grid.borrow();
    let (hover, focus, selected) = (grid.hover, grid.focus, &grid.selected);
    chrome::draw_header(dc, m, search_focused);
    let scroll = state.scroll.get();
    let data = state.data.borrow();
    let filter = state.filter.borrow();
    let (colors, shots) = (&filter.colors, &filter.shots);
    let mut color_tip = None;
    let mut recap_tip = None;
    let saved = SaveDC(dc);
    if saved != 0 {
        if IntersectClipRect(dc, 0, m.header_bottom, m.client.right, m.footer_top)
            != GDI_REGION_TYPE(0)
        {
            let ctx = card_paint::CardContext {
                metrics: m,
                font: ui_font,
                badge_font,
                hover,
                focus,
                selected,
            };
            color_tip = chrome::draw_colors(dc, &data, colors, &ctx, scroll);
            let view = state.view.borrow();
            let library = state.library.as_ref().map(|lib| lib.rows.borrow());
            for row in m.visible_shot_rows(shots.len(), scroll) {
                for col in 0..m.columns as usize {
                    let rank = row * m.columns as usize + col;
                    let Some(&slot) = shots.get(rank) else { break };
                    let size;
                    let item = if let Some(rows) = &library {
                        let Some(row) = rows.entries.get(slot) else {
                            continue;
                        };
                        card_paint::Card {
                            key: &rows.keys[slot],
                            caption: &row.label,
                            preview: rows
                                .thumbs
                                .iter()
                                .find(|(index, _)| *index == slot)
                                .map(|(_, t)| t),
                            annotated: false,
                            recapture: false,
                        }
                    } else if let Some(shot) = data.screenshots.get(slot) {
                        size = format!("{}×{}", shot.width, shot.height);
                        card_paint::Card {
                            key: &shot.key,
                            caption: &size,
                            preview: view.previews.get(shot).map(|p| &p.small),
                            annotated: shot.vector_digest.is_some()
                                || shot.pending_vectors.is_some(),
                            recapture: shot.region.is_some(),
                        }
                    } else {
                        continue;
                    };
                    if let Some(rec) = card_paint::draw_card(dc, rank, item, &ctx, scroll) {
                        recap_tip = Some(rec);
                    }
                }
            }
            drop(view);
            if shots.is_empty() && colors.is_empty() {
                let y = m.header_bottom + m.shots_top + m.scale(24);
                let empty_rc = rect(m.margin, y, m.client.right - m.margin, y + m.scale(32));
                let key = state.library.as_ref().map_or_else(
                    || state.page().empty(filter.filtered),
                    |lib| lib.empty(filter.filtered),
                );
                let msg = crate::ui_text::text_for(state.language.get(), key);
                card_paint::draw_text(dc, ui_font, empty_rc, msg, c.muted, DT_CENTER);
            }
            chrome::draw_scrollbar(dc, m, scroll, grid.scroll_drag.is_some(), grid.scroll_hover);
        }
        let _ = RestoreDC(dc, saved);
    }
    chrome::draw_footer(dc, state, m, ui_font, badge_font, selected, hover);
    chrome::draw_hover_overlay(
        dc,
        m,
        badge_font,
        state.language.get(),
        color_tip,
        recap_tip,
    );
}
