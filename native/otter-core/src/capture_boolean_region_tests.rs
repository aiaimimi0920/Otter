use super::*;

#[test]
fn overlapping_unions_hide_internal_edges_and_islands_compute_outer_bounds() {
    let mut region = BooleanRegion::new([300, 200]);
    assert!(region.push_step(Step {
        op: BooleanOp::Union,
        rect: [10, 10, 60, 60],
    }));
    assert!(region.push_step(Step {
        op: BooleanOp::Union,
        rect: [40, 30, 90, 80],
    }));
    let merged = region.evaluate(None);
    assert_eq!(merged.outer_bounds, Some([10, 10, 90, 80]));
    assert!(merged.is_non_rectangular());
    // Internal edges inside the overlap region must not appear in contour_edges.
    for edge in &merged.contour_edges {
        let on_internal_left = edge[0] == 40 && edge[2] == 40 && edge[1] >= 30 && edge[3] <= 60;
        let on_internal_right = edge[0] == 60 && edge[2] == 60 && edge[1] >= 30 && edge[3] <= 60;
        let on_internal_top = edge[1] == 30 && edge[3] == 30 && edge[0] >= 40 && edge[2] <= 60;
        let on_internal_bottom = edge[1] == 60 && edge[3] == 60 && edge[0] >= 40 && edge[2] <= 60;
        assert!(
            !on_internal_left && !on_internal_right && !on_internal_top && !on_internal_bottom,
            "unexpected internal edge {edge:?}"
        );
    }

    assert!(region.push_step(Step {
        op: BooleanOp::Subtract,
        rect: [20, 20, 35, 35],
    }));
    assert!(region.push_step(Step {
        op: BooleanOp::Union,
        rect: [120, 10, 160, 50],
    }));
    let evaluated = region.evaluate(None);
    assert_eq!(evaluated.outer_bounds, Some([10, 10, 160, 80]));
    assert!(evaluated.is_non_rectangular());
    assert!(!evaluated.contains(25, 25));
    assert!(evaluated.contains(15, 15));
    assert!(evaluated.contains(130, 30));
    assert!(!evaluated.contains(105, 30));
    assert!(evaluated.contour_edges.contains(&[20, 20, 35, 20]));
    assert!(evaluated.contour_edges.contains(&[20, 35, 35, 35]));
}

#[test]
fn smart_alt_op_subtracts_inside_kept_pixels_and_unions_outside_or_inside_hole() {
    let mut region = BooleanRegion::new([300, 200]);
    region.push_step(Step {
        op: BooleanOp::Union,
        rect: [10, 10, 90, 80],
    });
    region.push_step(Step {
        op: BooleanOp::Subtract,
        rect: [20, 20, 35, 35],
    });
    assert_eq!(region.smart_alt_op(15, 15), BooleanOp::Subtract);
    assert_eq!(region.smart_alt_op(70, 70), BooleanOp::Subtract);
    assert_eq!(region.smart_alt_op(5, 5), BooleanOp::Union);
    assert_eq!(region.smart_alt_op(150, 100), BooleanOp::Union);
    // Inside a previously cut-out hole, Alt must add back (Union).
    assert_eq!(region.smart_alt_op(25, 25), BooleanOp::Union);
}

#[test]
fn outer_resize_locks_privacy_subtract_holes_in_original_screen_position() {
    let mut region = BooleanRegion::new([300, 300]);
    region.push_step(Step {
        op: BooleanOp::Union,
        rect: [10, 10, 100, 100],
    });
    region.push_step(Step {
        op: BooleanOp::Subtract,
        rect: [30, 40, 70, 55],
    });

    // Pull right edge (handle 3) to 150, bottom edge (handle 5) to 140, shrink left edge (handle 7) to 20.
    let s1 = resize_outer(region.steps(), [10, 10, 100, 100], 3, 50, 0, [300, 300]);
    let s2 = resize_outer(&s1, [10, 10, 150, 100], 5, 0, 40, [300, 300]);
    let s3 = resize_outer(&s2, [10, 10, 150, 140], 7, 10, 0, [300, 300]);
    let eval = evaluate_steps(&s3, [300, 300], None);
    assert_eq!(eval.outer_bounds, Some([20, 10, 150, 140]));

    for y in 40..55 {
        for x in 30..70 {
            assert!(
                !eval.contains(x, y),
                "hole pixel ({x}, {y}) must remain excluded at original coordinate"
            );
        }
    }
    assert!(eval.contains(25, 45));
    assert!(eval.contains(140, 130));

    // Shrinking into a pure hole cannot collapse the selection to None; retains >= 1 px.
    let mut covered = BooleanRegion::new([100, 100]);
    covered.push_step(Step {
        op: BooleanOp::Union,
        rect: [10, 10, 50, 50],
    });
    covered.push_step(Step {
        op: BooleanOp::Subtract,
        rect: [20, 10, 50, 50],
    });
    let clamped = resize_outer(covered.steps(), [10, 10, 50, 50], 7, 30, 0, [100, 100]);
    let clamped_eval = evaluate_steps(&clamped, [100, 100], None);
    assert!(clamped_eval.outer_bounds.is_some());
}

#[test]
fn outer_resize_does_not_extend_a_refill_into_the_remaining_cutout() {
    let limit = [100, 100];
    let mut region = BooleanRegion::new(limit);
    for (op, rect) in [
        (BooleanOp::Union, [0, 0, 90, 90]),
        (BooleanOp::Subtract, [40, 0, 90, 90]),
        (BooleanOp::Union, [40, 20, 50, 40]),
    ] {
        assert!(region.push_step(Step { op, rect }));
    }
    let before = region.evaluate(None).outer_bounds.unwrap();
    let next = resize_outer(region.steps(), before, 3, 25, 0, limit);
    let eval = evaluate_steps(&next, limit, None);
    assert_eq!(next[1], region.steps()[1]);
    assert_eq!(eval.outer_bounds, Some(before));
    assert!(eval.contains(45, 30) && !eval.contains(55, 30));
}

#[test]
fn apply_mask_bgra_preserves_selected_bytes_and_fills_gaps_per_mode() {
    let mut region = BooleanRegion::new([100, 100]);
    region.push_step(Step {
        op: BooleanOp::Union,
        rect: [10, 10, 14, 14],
    });
    region.push_step(Step {
        op: BooleanOp::Subtract,
        rect: [11, 11, 13, 13],
    });
    region.push_step(Step {
        op: BooleanOp::Union,
        rect: [16, 10, 18, 14],
    });
    let eval = region.evaluate(None);
    assert_eq!(eval.outer_bounds, Some([10, 10, 18, 14]));
    let (w, h) = (8u32, 4u32);
    let source: Vec<u8> = (0..(w * h * 4) as usize)
        .map(|i| ((i % 251) as u8).saturating_add(1))
        .collect();

    for (gap, expected_fill) in [
        (GapFill::Transparent, [0, 0, 0, 0]),
        (GapFill::White, [255, 255, 255, 255]),
        (GapFill::DarkSlate, [39, 24, 17, 255]),
    ] {
        let mut pixels = source.clone();
        apply_mask_bgra(&eval, &mut pixels, (w, h), gap);
        for y in 0..4i32 {
            for x in 0..8i32 {
                let off = (y as usize * 8 + x as usize) * 4;
                if eval.contains(10 + x, 10 + y) {
                    assert_eq!(&pixels[off..off + 4], &source[off..off + 4]);
                } else {
                    assert_eq!(&pixels[off..off + 4], &expected_fill);
                }
            }
        }
    }
}

#[test]
fn undo_history_step_limits_and_translation_remain_bounded() {
    let mut region = BooleanRegion::new([200, 150]);
    for i in 0..(MAX_UNDO + 10) {
        assert!(region.push_step(Step {
            op: BooleanOp::Union,
            rect: [i as i32, 0, i as i32 + 2, 10],
        }));
    }
    let mut undos = 0;
    while region.undo() {
        undos += 1;
    }
    assert_eq!(undos, MAX_UNDO);

    let single = evaluate_steps(
        &[Step {
            op: BooleanOp::Union,
            rect: [10, 10, 50, 40],
        }],
        [200, 150],
        None,
    );
    assert!(!single.is_non_rectangular());

    let translated = translate_steps(
        &[
            Step {
                op: BooleanOp::Union,
                rect: [10, 10, 50, 40],
            },
            Step {
                op: BooleanOp::Subtract,
                rect: [20, 20, 30, 30],
            },
        ],
        [10, 10, 50, 40],
        500,
        -50,
        [200, 150],
    );
    assert_eq!(translated[0].rect, [160, 0, 200, 30]);
    assert_eq!(translated[1].rect, [170, 10, 180, 20]);
    assert_eq!(GapFill::Transparent.next(), GapFill::White);
    assert_eq!(GapFill::White.next(), GapFill::DarkSlate);
    assert_eq!(GapFill::DarkSlate.next(), GapFill::Transparent);
}
