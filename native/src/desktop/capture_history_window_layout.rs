//! Pure virtual-grid geometry and zero-MoveWindow scroll state for CaptureHistory.
use super::*;
use std::ops::Range;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

pub(super) fn scaled(dpi: u32, value: i32) -> i32 {
    (i64::from(value) * i64::from(dpi.max(96)) / 96) as i32
}

pub(super) fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

// Reserve a separate row for the actions when the two-line hint would be too narrow.
// Geometry is independent of language so switching it cannot move the scroll anchor.
fn stacked_actions(dpi: u32, width: i32) -> bool {
    width < scaled(dpi, 400)
}

const ACTION_ROW: i32 = 34;

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub dpi: u32,
    pub client: RECT,
    pub header_bottom: i32,
    pub footer_top: i32,
    pub viewport: RECT,
    pub top_pad: i32,
    pub margin: i32,
    pub gap: i32,
    pub chip_size: i32,
    pub chip_gap: i32,
    pub chips_per_row: i32,
    pub shots_top: i32,
    pub columns: i32,
    pub card_w: i32,
    pub card_h: i32,
    pub content_height: i32,
    pub max_scroll: i32,
}

impl Metrics {
    pub(super) fn scale(&self, dip: i32) -> i32 {
        scaled(self.dpi, dip)
    }
    pub(super) unsafe fn compute(hwnd: HWND, state: &State) -> Result<Self> {
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client)?;
        let dpi = GetDpiForWindow(hwnd).max(96);
        let (colors, shots) = {
            let f = state.filter.borrow();
            (f.colors.len(), f.shots.len())
        };
        Ok(Self::from_parts(
            client,
            dpi,
            colors,
            shots,
            state.grid.borrow().selected.len(),
            !state.status.borrow().is_empty(),
        ))
    }
    pub(super) fn from_parts(
        client: RECT,
        dpi: u32,
        colors: usize,
        shots: usize,
        selected: usize,
        has_status: bool,
    ) -> Self {
        let s = |v: i32| scaled(dpi, v);
        let header_bottom = s(44);
        let footer_h = if selected >= 2 {
            let hint = if client.right < s(230) { s(66) } else { s(46) };
            hint + if stacked_actions(dpi, client.right) {
                s(ACTION_ROW)
            } else {
                0
            }
        } else if has_status {
            if client.right < s(320) {
                s(68)
            } else {
                s(46)
            }
        } else {
            0
        };
        let footer_top = (client.bottom - footer_h).max(header_bottom);
        let viewport = rect(0, header_bottom, client.right, footer_top);
        let (margin, gap, top_pad) = (s(12), s(10), s(10));
        let inner_w = (client.right - margin * 2 - s(8)).max(s(180));
        let (chip_size, chip_gap) = (s(22), s(6));
        let chips_per_row = ((inner_w + chip_gap) / (chip_size + chip_gap)).max(1);
        let color_rows = colors.div_ceil(chips_per_row as usize) as i32;
        let colors_h = if color_rows == 0 {
            0
        } else {
            color_rows * chip_size + (color_rows - 1) * chip_gap + s(10)
        };
        let shots_top = top_pad + colors_h;
        let columns = 3;
        let card_w = ((inner_w - gap * (columns - 1)) / columns).max(s(60));
        let card_h = s(114);
        let shot_rows = shots.div_ceil(columns as usize) as i32;
        let shots_h = if shot_rows == 0 {
            0
        } else {
            shot_rows * card_h + (shot_rows - 1) * gap
        };
        let content_height = shots_top + shots_h + s(14);
        let max_scroll = (content_height - (footer_top - header_bottom).max(0)).max(0);
        Self {
            dpi,
            client,
            header_bottom,
            footer_top,
            viewport,
            top_pad,
            margin,
            gap,
            chip_size,
            chip_gap,
            chips_per_row,
            shots_top,
            columns,
            card_w,
            card_h,
            content_height,
            max_scroll,
        }
    }

    pub(super) fn search_slot(&self) -> RECT {
        let m = self.scale(10);
        rect(
            m,
            self.scale(8),
            (self.client.right - m).max(self.scale(40)),
            self.scale(36),
        )
    }

    pub(super) fn color_rect(&self, rank: usize, scroll: i32) -> RECT {
        let (col, row) = (
            rank as i32 % self.chips_per_row,
            rank as i32 / self.chips_per_row,
        );
        let l = self.margin + col * (self.chip_size + self.chip_gap);
        let t = self.header_bottom + self.top_pad + row * (self.chip_size + self.chip_gap) - scroll;
        rect(l, t, l + self.chip_size, t + self.chip_size)
    }

    pub(super) fn shot_rect(&self, rank: usize, scroll: i32) -> RECT {
        let (col, row) = (rank as i32 % self.columns, rank as i32 / self.columns);
        let l = self.margin + col * (self.card_w + self.gap);
        let t = self.header_bottom + self.shots_top + row * (self.card_h + self.gap) - scroll;
        rect(l, t, l + self.card_w, t + self.card_h)
    }

    pub(super) fn delete_rect(&self, card: RECT) -> RECT {
        let (btn, pad) = (self.scale(20), self.scale(5));
        rect(
            card.right - pad - btn,
            card.top + pad,
            card.right - pad,
            card.top + pad + btn,
        )
    }

    pub(super) fn recapture_rect(&self, card: RECT) -> RECT {
        let (btn, pad) = (self.scale(20), self.scale(5));
        let b = card.bottom - self.scale(22) - pad;
        rect(card.right - pad - btn, b - btn, card.right - pad, b)
    }

    pub(super) fn footer_text(&self, selecting: bool) -> RECT {
        let mut text = rect(
            self.margin,
            self.footer_top,
            self.client.right - self.margin,
            self.client.bottom,
        );
        if selecting {
            if stacked_actions(self.dpi, self.client.right) {
                text.bottom -= self.scale(ACTION_ROW);
            } else {
                text.right = self.footer_button(true).left - self.scale(8);
            }
        }
        text
    }

    pub(super) fn footer_button(&self, copy: bool) -> RECT {
        let (h, pin, m) = (self.scale(26), self.scale(64), self.scale(10));
        let w = if copy { self.scale(92) } else { pin };
        let r = self.client.right - m - if copy { pin + self.scale(6) } else { 0 };
        let row = if stacked_actions(self.dpi, self.client.right) {
            self.client.bottom - self.scale(ACTION_ROW)
        } else {
            self.footer_top
        };
        let row = row.max(self.footer_top);
        let h = h.min((self.client.bottom - row).max(0));
        let t = row + (self.client.bottom - row - h) / 2;
        rect((r - w).max(m), t, r, t + h)
    }

    pub(super) fn visible_shot_rows(&self, shot_count: usize, scroll: i32) -> Range<usize> {
        let total = shot_count.div_ceil(self.columns as usize);
        if total == 0 || self.footer_top <= self.header_bottom {
            return 0..0;
        }
        let pitch = (self.card_h + self.gap).max(1);
        let view_h = self.footer_top - self.header_bottom;
        let first = ((scroll - self.shots_top).max(0) / pitch) as usize;
        let last = (((scroll + view_h - self.shots_top).max(0)) / pitch + 1) as usize;
        first.min(total)..last.min(total)
    }

    pub(super) fn scrollbar_metrics(&self, scroll: i32) -> Option<(RECT, RECT, i32)> {
        let pad = self.scale(4);
        let track_h = self.footer_top - self.header_bottom - 2 * pad;
        if self.max_scroll <= 0 || track_h <= 0 {
            return None;
        }
        let track_top = self.header_bottom + pad;
        let view_h = (self.footer_top - self.header_bottom).max(1);
        let thumb_h = ((i64::from(view_h) * i64::from(track_h)) / i64::from(self.content_height))
            .clamp(i64::from(self.scale(24).min(track_h)), i64::from(track_h))
            as i32;
        let travel = (track_h - thumb_h).max(0);
        let offset = ((i64::from(scroll.clamp(0, self.max_scroll)) * i64::from(travel))
            / i64::from(self.max_scroll)) as i32;
        let r = self.client.right - self.scale(3);
        let thumb = rect(
            r - self.scale(4).max(3),
            track_top + offset,
            r,
            track_top + offset + thumb_h,
        );
        let hit_track = rect(
            (self.client.right - self.scale(12)).max(0),
            self.header_bottom,
            self.client.right,
            self.footer_top,
        );
        Some((hit_track, thumb, travel))
    }

    pub(super) fn scrollbar_thumb(&self, scroll: i32) -> Option<RECT> {
        self.scrollbar_metrics(scroll).map(|(_, thumb, _)| thumb)
    }

    pub(super) fn reveal_scroll(&self, item: RECT, scroll: i32) -> Option<i32> {
        let pad = self.scale(6);
        let delta = if item.top < self.header_bottom + pad {
            item.top - (self.header_bottom + pad)
        } else if item.bottom > self.footer_top - pad {
            item.bottom - (self.footer_top - pad)
        } else {
            0
        };
        let next = scroll.saturating_add(delta).clamp(0, self.max_scroll);
        (next != scroll).then_some(next)
    }
}

pub(super) unsafe fn resize(hwnd: HWND, state: &State) -> Result<()> {
    super::search::position(hwnd);
    clamp_and_invalidate(hwnd, state)
}

pub(super) unsafe fn clamp_and_invalidate(hwnd: HWND, state: &State) -> Result<()> {
    let metrics = Metrics::compute(hwnd, state)?;
    state
        .scroll
        .set(state.scroll.get().clamp(0, metrics.max_scroll));
    let _ = InvalidateRect(Some(hwnd), None, false);
    Ok(())
}
