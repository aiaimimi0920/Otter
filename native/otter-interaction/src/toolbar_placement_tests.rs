//! Geometry and clock regressions require no window, desktop or real timer.
use super::*;

#[test]
fn anchors_prefer_above_then_below_and_respect_negative_work_area() {
    let work = Bounds {
        left: -1920,
        top: -300,
        right: 0,
        bottom: 740,
    };
    let host = Bounds {
        left: -1800,
        top: 0,
        right: -1500,
        bottom: 200,
    };
    let frame = anchored_stack(host, work, 420, 38, 0, 0, 12);
    assert_eq!((frame.left, frame.bottom), (-1812, 0));
    let frame = anchored_stack(
        Bounds {
            top: -300,
            bottom: -100,
            ..host
        },
        work,
        420,
        38,
        0,
        0,
        12,
    );
    assert_eq!(frame.top, -100);
}

#[test]
fn edge_snap_snaps_four_edges_and_auto_collapses_after_420ms() {
    let mon = Bounds {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    for (edge, (x, y), expected, tab) in [
        (DockEdge::Top, (300, 12), (300, 0), [410, 0, 502, 10]),
        (
            DockEdge::Bottom,
            (300, 1030),
            (300, 1042),
            [410, 1070, 502, 1080],
        ),
        (DockEdge::Left, (12, 300), (0, 300), [0, 273, 10, 365]),
        (
            DockEdge::Right,
            (1600, 300),
            (1608, 300),
            [1910, 273, 1920, 365],
        ),
    ] {
        let mut snap = EdgeSnapState::default();
        let pt = snap.snap_in_bounds(mon, x, y, 312, 38, 16);
        assert_eq!((pt.x, pt.y), expected, "{edge:?}");
        assert_eq!(snap.edge, Some(edge));
        snap.mark_leave(1_000);
        assert!(!snap.tick_collapse(1_419), "{edge:?}");
        assert!(snap.tick_collapse(1_420), "{edge:?}");
        assert!(snap.collapsed);
        assert!(
            !snap.tick_collapse(1_421),
            "{edge:?}: collapse must not repeat"
        );
        let rect = snap.collapsed_rect(mon, 312, 38, 1.0);
        assert_eq!(
            [rect.left, rect.top, rect.right, rect.bottom],
            tab,
            "{edge:?}"
        );
    }
    let mut undocked = EdgeSnapState::default();
    let pt = undocked.snap_in_bounds(mon, 300, 300, 312, 38, 16);
    assert_eq!((pt.x, pt.y), (300, 300));
    assert_eq!(undocked.edge, None);
    undocked.mark_leave(1_000);
    assert!(!undocked.tick_collapse(1_420));
}

#[test]
fn owner_following_toolbar_collapses_to_edge_without_snapping_its_restore_origin() {
    let monitor = Bounds {
        left: -1920,
        top: -1080,
        right: 0,
        bottom: 0,
    };
    let bounds = Bounds {
        left: -600,
        top: -1068,
        right: -288,
        bottom: -1030,
    };
    let mut snap = EdgeSnapState::default();
    snap.track_anchored(monitor, bounds, 16);
    assert_eq!(snap.edge, Some(DockEdge::Top));
    snap.mark_leave(1000);
    assert!(snap.tick_collapse(1420));
    assert_eq!(snap.collapsed_rect(monitor, 312, 38, 1.0).top, monitor.top);
    assert_eq!((snap.origin.x, snap.origin.y), (bounds.left, bounds.top));
}

#[test]
fn secondary_row_prefers_full_stack_before_falling_back_to_primary_only() {
    let work = Bounds {
        left: 0,
        top: 0,
        right: 800,
        bottom: 600,
    };
    for (label, y, bottom, expected) in [
        ("both above at exact margin", 74, 400, 34),
        ("both below at bottom limit", 73, 530, 560),
        ("only primary above", 73, 540, 33),
        ("only primary below", 10, 540, 540),
        ("neither fits", 10, 590, 0),
    ] {
        let owner = Bounds {
            left: 700,
            top: y,
            right: 800,
            bottom,
        };
        let rect = anchored_stack(owner, work, 300, 40, 30, 4, 12);
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (500, expected, 800, expected + 40),
            "{label}"
        );
    }
}

#[test]
fn leaving_again_restarts_delay_and_repeated_ticks_do_not_extend_it() {
    let mut snap = EdgeSnapState::default();
    snap.mark_leave(100);
    snap.clear_leave();
    snap.mark_leave(500);
    snap.mark_leave(800);
    assert!(!snap.tick_collapse(499));
    assert!(!snap.tick_collapse(919));
    assert!(snap.tick_collapse(920));
    assert!(snap.collapsed);
    assert!(!snap.tick_collapse(1_500));
}

#[test]
fn screen_board_starts_free_inside_magnet_until_dragged() {
    let monitor = Bounds {
        left: -1920,
        top: -1080,
        right: 0,
        bottom: 0,
    };
    let work = Bounds {
        left: -1860,
        bottom: -40,
        ..monitor
    };
    for (dpi, inset, magnet) in [(96, 14, 16), (144, 21, 24), (192, 28, 32)] {
        let mut snap = EdgeSnapState::default();
        snap.mark_leave(100);
        let p = snap.place_screen(monitor, work, monitor, [312, 38], dpi, true);
        assert_eq!((p.x, p.y), (-1116, -1080 + inset), "dpi={dpi}");
        assert_eq!(snap.edge, None);
        assert!(!snap.tick_collapse(1_000));
        assert_eq!(snap_distance(dpi), magnet);
        let drag = snap.snap_in_bounds(monitor, p.x, p.y, 312, 38, magnet);
        assert_eq!(drag.y, monitor.top);
        assert_eq!(snap.edge, Some(DockEdge::Top));
        assert!(!snap.tick_collapse(1_001), "old timer survived placement");
        snap.mark_leave(1_001);
        assert!(snap.tick_collapse(1_421));
    }
}

#[test]
fn screen_dock_distinguishes_work_area_from_physical_edges() {
    let monitor = Bounds {
        left: 0,
        top: 0,
        right: 900,
        bottom: 600,
    };
    let mut snap = EdgeSnapState::default();
    for (top, edge, y) in [(16, Some(DockEdge::Top), 0), (17, None, 17)] {
        let work = Bounds { top, ..monitor };
        let point = snap.place_screen(monitor, work, monitor, [300, 40], 96, false);
        assert_eq!((point.x, point.y, snap.edge), (300, y, edge), "top={top}");
    }
    let work = Bounds {
        left: 30,
        top: 40,
        right: 270,
        bottom: 80,
    };
    let point = snap.place_screen(monitor, work, monitor, [320, 42], 192, true);
    assert_eq!((point.x, point.y, snap.edge), (30, 40, None));
}
