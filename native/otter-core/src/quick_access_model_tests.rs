use super::*;
use crate::wave3_prefs::{AfterCaptureAction, AutoFoldTimeout};

const FHD: WorkArea = WorkArea {
    left: 0,
    top: 0,
    right: 1920,
    bottom: 1032,
};

#[test]
fn fifo_eviction_on_push_and_max_count_shrink() {
    let mut model = DockModel::new(QuickAccessPrefs {
        after_capture: AfterCaptureAction::QuickAccess,
        max_count: 3,
        corner: Default::default(),
        auto_fold: AutoFoldTimeout::Seconds8,
        ..Default::default()
    });
    assert!(model.push(1, 0).is_empty());
    assert!(model.push(2, 10).is_empty());
    assert!(model.push(3, 20).is_empty());
    assert_eq!(model.push(4, 30), vec![1]);
    assert_eq!(
        model.items().iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![4, 3, 2]
    );
    let evicted = model.apply_prefs(
        QuickAccessPrefs {
            after_capture: AfterCaptureAction::QuickAccess,
            max_count: 1,
            corner: Default::default(),
            auto_fold: AutoFoldTimeout::Seconds8,
            ..Default::default()
        },
        40,
    );
    assert_eq!(evicted, vec![2, 3]);
    assert_eq!(model.len(), 1);
    assert_eq!(model.items()[0].id, 4);
}

#[test]
fn shared_countdown_resets_on_hover_and_folds_without_deleting() {
    let mut model = DockModel::default();
    model.push(10, 1_000);
    model.push(20, 1_000);
    assert!(model.is_expanded());
    assert_eq!(model.tick(5_000), TickOutcome::Tick(0.5));
    model.set_hover_card(true, 5_000);
    assert_eq!(model.tick(12_000), TickOutcome::Tick(1.0));
    model.set_hover_card(false, 12_000);
    assert_eq!(model.tick(16_000), TickOutcome::Tick(0.5));
    model.set_hover_ear(true, 16_000);
    assert_eq!(model.tick(30_000), TickOutcome::Tick(1.0));
    model.set_hover_ear(false, 30_000);
    match model.tick(37_999) {
        TickOutcome::Tick(frac) => assert!((frac - 1.0 / 8_000.0).abs() < 1e-6),
        other => panic!("expected Tick, got {other:?}"),
    }
    assert_eq!(model.tick(38_000), TickOutcome::Folded);
    assert!(!model.is_expanded());
    assert_eq!(model.len(), 2);
}

#[test]
fn suspended_push_reveals_new_card_with_fresh_timeout_on_resume() {
    let mut model = DockModel::default();
    model.suspend(0);
    model.push(1, 1);
    assert!(model.is_suspended());
    model.resume(50_000);
    assert!(model.is_expanded());
    assert_eq!(model.tick(54_000), TickOutcome::Tick(0.5));
}

#[test]
fn lock_drag_ocr_and_suspend_freeze_shared_countdown() {
    let mut model = DockModel::default();
    model.push(1, 0);
    model.toggle_lock(1, 2_000);
    assert_eq!(model.tick(20_000), TickOutcome::Tick(1.0));
    model.toggle_lock(1, 20_000);
    assert_eq!(model.tick(24_000), TickOutcome::Tick(0.5));

    model.suspend(24_000);
    model.suspend(25_000);
    assert!(model.is_suspended());
    assert_eq!(model.tick(40_000), TickOutcome::Tick(1.0));
    model.resume(40_000);
    assert!(model.is_suspended());
    model.resume(44_000);
    assert!(!model.is_suspended());
    assert!((model.remaining_fraction(44_000) - 0.5).abs() < 0.01);

    model.set_dragging(true, 45_000);
    assert_eq!(model.remaining_fraction(60_000), 1.0);
    model.set_dragging(false, 60_000);
    model.set_ocr_busy(true, 62_000);
    assert_eq!(model.remaining_fraction(90_000), 1.0);
    model.set_ocr_busy(false, 90_000);
    assert_eq!(model.tick(98_000), TickOutcome::Folded);
}

#[test]
fn mixed_stack_folds_only_unlocked_items_and_scrolls_locked_overflow() {
    let mut model = DockModel::new(QuickAccessPrefs {
        max_count: 10,
        ..Default::default()
    });
    for id in 1..=7 {
        model.push(id, 0);
        if id != 3 && id != 6 {
            model.toggle_lock(id, 0);
        }
    }
    model.set_hover_card(true, 3000);
    assert_eq!(model.tick(12_000), TickOutcome::Tick(1.0));
    model.set_hover_card(false, 12_000);
    assert_eq!(model.tick(16_000), TickOutcome::Tick(0.5));
    assert_eq!(model.tick(20_000), TickOutcome::Folded);
    let ids = |m: &DockModel| {
        m.layout(FHD, 96)
            .cards
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&model), [7, 5, 4, 2]);
    assert_eq!(model.layout(FHD, 96).overflow_above, 1);
    assert!(model.scroll_by(8, 4));
    assert_eq!(ids(&model), [5, 4, 2, 1]);
    assert!(!model.scroll_by(1, 4));
    assert_eq!(model.toggle_lock(1, 21_000), Some(false));
    assert_eq!(ids(&model), [7, 5, 4, 2]);
    assert!(model.toggle_ear(22_000));
    assert_eq!(ids(&model), [7, 6, 5, 4]);
    assert_eq!(model.len(), 7);
    model.toggle_ear(23_000);
    assert_eq!(ids(&model), [7, 5, 4, 2]);
}

#[test]
fn click_stays_open_but_hover_folds_after_leaving() {
    let mut m = DockModel::default();
    m.push_folded(1, 0);
    assert!(m.toggle_ear(1));
    m.set_hover_ear(true, 2);
    m.set_hover_ear(false, 3);
    m.push_folded(2, 4);
    m.tick(60_000);
    assert!(m.is_expanded());
    assert!(m.toggle_ear(60_001));
    m.set_hover_ear(true, 60_002);
    assert!(m.consume_hover(60_200));
    m.expand_hover(60_200);
    assert!(m.is_expanded());
    m.set_hover_ear(false, 60_300);
    m.tick(80_300);
    assert!(!m.is_expanded());
    assert_eq!(m.len(), 2);
    m.set_hover_ear(true, 81_000);
    assert!(m.consume_hover(81_150));
    m.expand_hover(81_150);
    assert_eq!(m.expansion(), Expansion::Hover);
    assert!(m.toggle_ear(81_160));
    m.set_hover_ear(false, 81_180);
    m.push_folded(3, 81_200);
    m.tick(120_000);
    assert_eq!(m.expansion(), Expansion::Locked);
    assert!(m.items().iter().all(|item| !item.locked));
    m.set_hover_ear(true, 120_005);
    assert!(m.toggle_ear(120_010));
    assert_eq!(m.expansion(), Expansion::Folded);
    assert!(!m.consume_hover(130_000));
}

#[test]
fn same_spot_ear_containment_across_dpis() {
    for dpi in [96, 120, 144, 192] {
        let mut model = DockModel::default();
        model.push(1, 0);
        let expanded = model.layout(FHD, dpi);
        assert!(model.toggle_ear(10));
        let collapsed = model.layout(FHD, dpi);
        assert!(!model.is_expanded());
        assert_eq!(collapsed.ear_rect.right, expanded.ear_rect.right);
        assert_eq!(collapsed.ear_rect.top, expanded.ear_rect.top);
        assert_eq!(collapsed.ear_rect.bottom, expanded.ear_rect.bottom);
        let cx = (collapsed.ear_rect.left + collapsed.ear_rect.right) / 2;
        let cy = (collapsed.ear_rect.top + collapsed.ear_rect.bottom) / 2;
        assert!(collapsed.ear_rect.contains(cx, cy), "dpi={dpi}");
        assert!(expanded.ear_rect.contains(cx, cy), "dpi={dpi}");
        assert!(model.toggle_ear(20));
        assert!(model.is_expanded());
        assert_eq!(model.len(), 1);
    }
}

#[test]
fn wheel_scroll_tracks_overflow_counts() {
    let mut model = DockModel::new(QuickAccessPrefs {
        max_count: 10,
        ..Default::default()
    });
    for id in 1..=7 {
        model.push(id, id * 10);
    }
    let lay0 = model.layout(FHD, 96);
    assert_eq!(lay0.visible_slots, 4);
    assert_eq!(lay0.cards.len(), 4);
    assert_eq!(lay0.overflow_above, 3);
    assert_eq!(lay0.overflow_below, 0);
    assert!(model.scroll_by(2, lay0.visible_slots));
    let lay1 = model.layout(FHD, 96);
    assert_eq!(
        lay1.cards.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![5, 4, 3, 2]
    );
    assert_eq!(lay1.overflow_above, 1);
    assert_eq!(lay1.overflow_below, 2);
    assert!(model.scroll_by(10, lay0.visible_slots));
    assert_eq!(model.scroll_offset(), 3);
    assert!(!model.scroll_by(1, lay0.visible_slots));
    assert!(model.scroll_by(-10, lay0.visible_slots));
    assert_eq!(model.scroll_offset(), 0);
}

#[test]
fn four_dock_corners_keep_the_ear_aligned_and_stack_inwards() {
    let work = WorkArea {
        left: -1920,
        top: -1080,
        right: 0,
        bottom: -480,
    };
    let mut model = DockModel::default();
    for id in 1..=5 {
        model.push(id, id);
    }
    let slots = model.visible_slots_for(work, 144);
    assert_eq!(slots, 2);
    model.toggle_lock(2, 6);
    model.toggle_select(1);
    assert!(model.scroll_by(3, slots));
    for corner in crate::wave3_prefs::DockCorner::ALL
        .into_iter()
        .filter(|c| *c != crate::wave3_prefs::DockCorner::TopCenter)
    {
        model.apply_prefs(
            QuickAccessPrefs {
                corner,
                ..Default::default()
            },
            7,
        );
        let lay = model.layout(work, 144);
        assert_eq!((lay.cards[0].id, lay.cards[1].id), (2, 1));
        assert!(lay.cards[0].locked && lay.cards[1].selected);
        assert_eq!(
            (lay.overflow_above, lay.overflow_below),
            if corner.top() { (3, 0) } else { (0, 3) }
        );
        assert_eq!(lay.ear_rect.left == work.left, corner.left());
        assert_eq!(lay.cards[0].rect.top < lay.cards[1].rect.top, corner.top());
        assert!(
            lay.cards[0].rect.top < lay.ear_rect.top
                && lay.cards[0].rect.bottom > lay.ear_rect.bottom
        );
        assert!(!lay.cards[0].rect.intersects(lay.ear_rect));
        let mut folded = model.clone();
        folded.toggle_ear(8);
        assert_eq!(folded.layout(work, 144).ear_rect.top, lay.ear_rect.top);
    }
}
#[test]
fn silent_push_respects_locks_and_hover_is_one_shot() {
    let mut m = DockModel::new(QuickAccessPrefs {
        max_count: 2,
        ..Default::default()
    });
    assert_eq!(m.push_folded(1, 0), None);
    assert!(!m.is_expanded());
    assert_eq!(m.layout(FHD, 96).cards.len(), 0);
    m.toggle_lock(1, 1);
    m.push_folded(2, 2);
    assert_eq!(m.push_folded(3, 3), Some(2));
    assert_eq!(m.layout(FHD, 96).cards[0].id, 1);
    m.toggle_lock(3, 4);
    assert_eq!(m.push_folded(4, 5), Some(4));
    assert_eq!(m.items().iter().map(|it| it.id).collect::<Vec<_>>(), [3, 1]);
    m.set_hover_ear(true, 10);
    assert!(!m.consume_hover(149));
    m.set_hover_ear(false, 149);
    assert!(!m.consume_hover(150));
    m.set_hover_ear(true, 200);
    assert!(m.consume_hover(340));
    assert!(!m.consume_hover(341));
    m.toggle_ear(342);
    m.toggle_lock(3, 343);
    m.push_folded(5, 344);
    assert!(m.is_expanded());
    m.toggle_ear(345);
    m.set_hover_ear(true, 346);
    assert!(!m.hover_pending());
    m.set_hover_ear(false, 347);
    m.set_hover_ear(true, 348);
    m.suspend(349);
    assert!(!m.hover_pending());
    m.resume(350);
    m.apply_prefs(
        QuickAccessPrefs {
            hover_expand: false,
            ..Default::default()
        },
        351,
    );
    m.set_hover_ear(false, 352);
    m.set_hover_ear(true, 353);
    assert!(!m.hover_pending());
}

#[test]
fn toast_position_never_overlaps_cards_or_ear() {
    let narrow = WorkArea {
        left: 0,
        top: 0,
        right: 520,
        bottom: 640,
    };
    for work in [FHD, narrow] {
        let mut model = DockModel::default();
        model.push(1, 0);
        model.push(2, 1);
        for expanded in [true, false] {
            if model.is_expanded() != expanded {
                model.toggle_ear(10);
            }
            let lay = model.layout(work, 96);
            let (tx, ty) = model.toast_position(work, 96, 336, 54, 16);
            let toast = WorkArea {
                left: tx,
                top: ty,
                right: tx + 336,
                bottom: ty + 54,
            };
            assert!(
                !toast.intersects(lay.ear_rect),
                "work={work:?} expanded={expanded}"
            );
            for card in &lay.cards {
                assert!(
                    !toast.intersects(card.rect),
                    "work={work:?} expanded={expanded} card={:?}",
                    card.rect
                );
            }
        }
    }
}
