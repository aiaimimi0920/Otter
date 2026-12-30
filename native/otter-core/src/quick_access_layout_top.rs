//! A single horizontal row below a fixed top-center handle, in monitor coordinates.
use super::*;

pub(super) fn slots(work: WorkArea, dpi: u32) -> usize {
    let gap = scale_dip(8, dpi);
    ((work.width() + gap) / (scale_dip(196, dpi) + gap)).clamp(1, 5) as usize
}

pub(super) fn layout(model: &DockModel, work: WorkArea, dpi: u32) -> DockLayout {
    let px = |dip| scale_dip(dip, dpi);
    let centered = |width| work.left + (work.width() - width) / 2;
    let ear_width = px(64).min(work.width());
    let ear_rect = WorkArea {
        left: centered(ear_width),
        right: centered(ear_width) + ear_width,
        top: work.top,
        bottom: (work.top + px(if model.is_expanded() { 14 } else { 10 })).min(work.bottom),
    };
    let visible_slots = slots(work, dpi);
    let total = model.stack_items().count();
    let offset = model.scroll_offset.min(total.saturating_sub(visible_slots));
    let length = visible_slots.min(total - offset);
    let width = px(196).min(work.width());
    let gap = px(8);
    let start = centered(length as i32 * width + length.saturating_sub(1) as i32 * gap);
    // Locked cards stay stationary when the handle changes height.
    let top = (work.top + px(14) + gap).min(work.bottom);
    let cards = model
        .stack_items()
        .skip(offset)
        .take(length)
        .enumerate()
        .map(|(index, item)| {
            let left = start + index as i32 * (width + gap);
            CardSlot {
                id: item.id,
                locked: item.locked,
                selected: item.selected,
                rect: WorkArea {
                    left,
                    top,
                    right: left + width,
                    bottom: (top + px(128)).min(work.bottom),
                },
            }
        })
        .collect();
    DockLayout {
        ear_rect,
        cards,
        visible_slots,
        overflow_above: offset,
        overflow_below: total - offset - length,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave3_prefs::DockCorner;

    #[test]
    fn top_shelf_centers_pages_and_avoids_toasts_on_negative_monitors() {
        let mut model = DockModel::new(QuickAccessPrefs {
            corner: DockCorner::TopCenter,
            max_count: 10,
            ..Default::default()
        });
        for id in 1..=7 {
            model.push(id, 0);
        }
        for (width, dpi, capacity) in [(1920, 96, 5), (900, 144, 2), (380, 192, 1)] {
            let work = WorkArea {
                left: -width,
                top: -900,
                right: 0,
                bottom: 0,
            };
            let lay = model.layout(work, dpi);
            assert_eq!(lay.visible_slots, capacity);
            assert_eq!(lay.cards.len(), capacity);
            assert_eq!(lay.ear_rect.top, work.top);
            assert_eq!(lay.ear_rect.width(), scale_dip(64, dpi));
            assert_eq!(lay.ear_rect.height(), scale_dip(14, dpi));
            let (x, y) = model.toast_position(work, dpi, 320, 48, 10);
            let toast = WorkArea {
                left: x,
                top: y,
                right: x + 320,
                bottom: y + 48,
            };
            assert!(!toast.intersects(lay.ear_rect));
            for c in &lay.cards {
                assert!(!c.rect.intersects(lay.ear_rect) && !toast.intersects(c.rect));
                assert!(c.rect.left >= work.left && c.rect.right <= work.right);
            }
            assert!(
                (lay.cards[0].rect.left + lay.cards.last().unwrap().rect.right + width).abs() <= 1
            );
            assert!(lay
                .cards
                .windows(2)
                .all(|p| p[1].rect.left - p[0].rect.right == scale_dip(8, dpi)));
            assert!(model.scroll_by(-1, capacity));
            assert_eq!(model.layout(work, dpi).cards[0].id, 6);
            assert!(model.scroll_by(1, capacity));
        }
    }
}
