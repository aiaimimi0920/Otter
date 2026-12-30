//! Work-area-relative stack geometry and collision-free toast placement.
use super::*;
impl DockModel {
    pub fn layout(&self, work: WorkArea, dpi: u32) -> DockLayout {
        if self.corner == crate::wave3_prefs::DockCorner::TopCenter {
            return top::layout(self, work, dpi);
        }
        let card_w = scale_dip(CARD_W_DIP, dpi);
        let card_h = scale_dip(CARD_H_DIP, dpi);
        let gap = scale_dip(CARD_GAP_DIP, dpi);
        let margin_t = scale_dip(MARGIN_TOP_DIP, dpi);
        let margin_b = scale_dip(MARGIN_BOTTOM_DIP, dpi);
        let ear_h = scale_dip(EAR_H_DIP, dpi);
        let ear_w = scale_dip(
            if self.is_expanded() {
                EAR_EXPANDED_W_DIP
            } else {
                EAR_COLLAPSED_W_DIP
            },
            dpi,
        );
        let min_cy = work.top + margin_t + ear_h / 2;
        let max_cy = (work.bottom - margin_b - ear_h / 2).max(min_cy);
        let left = self.corner.left();
        let top_down = self.corner.top();
        let first_y = if top_down {
            work.top + margin_t
        } else {
            work.bottom - margin_b - card_h
        };
        let ear_cy = (first_y + card_h / 2).clamp(min_cy, max_cy);
        let ear_x = if left { work.left } else { work.right - ear_w };
        let ear_top = ear_cy - ear_h / 2;
        let ear_rect = WorkArea {
            left: ear_x,
            top: ear_top,
            right: ear_x + ear_w,
            bottom: ear_top + ear_h,
        };
        let visible_slots = self.visible_slots_for(work, dpi);
        let count = self.stack_items().count();
        let max_offset = count.saturating_sub(visible_slots);
        let offset = self.scroll_offset.min(max_offset);
        let end = (offset + visible_slots).min(count);
        let inset = scale_dip(EAR_EXPANDED_W_DIP + EAR_CARD_GAP_DIP, dpi);
        let card_w = card_w.min((work.width() - inset - scale_dip(8, dpi)).max(1));
        let card_left = if left {
            work.left + inset
        } else {
            work.right - inset - card_w
        };
        let card_right = card_left + card_w;
        let mut cards = Vec::with_capacity(end - offset);
        for (slot, item) in self
            .stack_items()
            .skip(offset)
            .take(visible_slots)
            .enumerate()
        {
            let dy = slot as i32 * (card_h + gap);
            let top = if top_down { first_y + dy } else { first_y - dy };
            let bottom = top + card_h;
            cards.push(CardSlot {
                id: item.id,
                rect: WorkArea {
                    left: card_left,
                    top,
                    right: card_right,
                    bottom,
                },
                locked: item.locked,
                selected: item.selected,
            });
        }
        DockLayout {
            ear_rect,
            cards,
            visible_slots,
            overflow_above: if top_down { offset } else { count - end },
            overflow_below: if top_down { count - end } else { offset },
        }
    }

    pub fn toast_position(
        &self,
        work: WorkArea,
        dpi: u32,
        toast_w: i32,
        toast_h: i32,
        margin: i32,
    ) -> (i32, i32) {
        let default_x = (work.right - toast_w - margin).max(work.left + margin);
        let default_y = (work.bottom - toast_h - margin).max(work.top + margin);
        if self.items.is_empty() || self.is_suspended() {
            return (default_x, default_y);
        }
        let lay = self.layout(work, dpi);
        let side = lay.cards.first().map_or(lay.ear_rect, |c| c.rect);
        let x = if self.corner.left() {
            side.right + margin
        } else {
            side.left - toast_w - margin
        };
        let y = lay.cards.last().map_or(default_y, |c| {
            if self.corner.top() {
                c.rect.bottom + margin
            } else {
                c.rect.top - toast_h - margin
            }
        });
        for (x, y) in [
            (default_x, default_y),
            (x, default_y),
            (default_x, y),
            (work.left + margin, work.top + margin),
        ] {
            let r = WorkArea {
                left: x,
                top: y,
                right: x + toast_w,
                bottom: y + toast_h,
            };
            if x >= work.left
                && y >= work.top
                && r.right <= work.right
                && r.bottom <= work.bottom
                && !r.intersects(lay.ear_rect)
                && !lay.cards.iter().any(|c| r.intersects(c.rect))
            {
                return (x, y);
            }
        }
        (default_x, default_y)
    }
}
