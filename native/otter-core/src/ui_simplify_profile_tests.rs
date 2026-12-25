//! Profile-like layouts: a disk crossing two papers and a row of capsule controls.
use super::*;
use crate::magic_inpaint::composite_patch;

const W: usize = 528;
const H: usize = 328;

fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

fn paint(buf: &mut [u8], r: PixelRect, shade: u8) {
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let i = (y * W + x) * 4;
            buf[i..i + 3].fill(shade);
        }
    }
}

fn run(
    buf: &[u8],
    scope: SimplifyScope,
    grain: u8,
    words: &[PixelRect],
) -> (Vec<Placeholder>, Vec<u8>) {
    let target = match scope {
        SimplifyScope::Region => rect(3, 2, W - 6, H - 2),
        SimplifyScope::InvertFocus => rect(230, 26, 68, 54),
    };
    let src = Pixels::from(buf.to_vec());
    let size = (W as u32, H as u32);
    let ocr: Vec<_> = words
        .iter()
        .map(|&rect| OcrWordBox {
            rect,
            text_height: rect.height as u32,
        })
        .collect();
    let res = simplify(
        &src,
        size,
        target,
        scope,
        SimplifyPalette::Auto,
        grain,
        &ocr,
        || false,
    )
    .unwrap();
    let mut restored = res.placeholders.clone();
    for p in &mut restored {
        p.radius = p.radius.min(64.0);
    }
    let replay = render_placeholders(&src, size, target, scope, &restored).unwrap();
    let compose = |patches: &[InpaintPatch]| {
        let mut out = buf.to_vec();
        for patch in patches {
            composite_patch(&mut out, W, patch);
        }
        out
    };
    let out = compose(&res.patches);
    assert!(out == compose(&replay), "replay differs");
    for (i, p) in out.chunks_exact(4).enumerate() {
        let inside = (target.x..target.right()).contains(&(i % W))
            && (target.y..target.bottom()).contains(&(i / W));
        if inside == (scope == SimplifyScope::InvertFocus) {
            assert_eq!(p, &buf[4 * i..4 * i + 4], "protected {i}");
        }
    }
    (res.placeholders, out)
}

#[test]
fn isolated_disks_own_their_interiors_but_not_the_banner_corners() {
    let mut buf = vec![255; W * H * 4];
    paint(&mut buf, rect(0, 12, W, 98), 230);
    let disks = [rect(20, 14, 192, 192), rect(320, 140, 60, 60)];
    for r in disks {
        let rad = r.width / 2;
        for y in r.y - 4..r.bottom() + 4 {
            for x in r.x - 4..r.right() + 4 {
                let d = (x.abs_diff(r.x + rad) as f32).hypot(y.abs_diff(r.y + rad) as f32);
                if d <= rad as f32 + 4.0 {
                    paint(
                        &mut buf,
                        rect(x, y, 1, 1),
                        if d < rad as f32 { 100 } else { 255 },
                    );
                }
            }
        }
        paint(&mut buf, rect(r.x + rad - 11, r.y + rad - 10, 21, 18), 25);
        // A disconnected badge inside the portrait must not become another face.
        if rad > 60 {
            paint(&mut buf, rect(r.x + rad - 21, r.y + rad + 18, 42, 42), 255);
            paint(&mut buf, rect(r.x + rad - 16, r.y + rad + 23, 32, 32), 35);
        }
    }
    paint(&mut buf, rect(394, 130, 98, 98), 70);
    for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
        for grain in 1..=3 {
            let (items, out) = run(
                &buf,
                scope,
                grain,
                &[rect(96, 96, 32, 14), rect(344, 162, 15, 11)],
            );
            assert_eq!(items.len(), 2, "{scope:?} {grain} {items:?}");
            for r in disks {
                let p = items
                    .iter()
                    .find(|p| p.rect.width.abs_diff(r.width) <= 2)
                    .unwrap_or_else(|| panic!("{r:?} {items:?}"));
                assert_eq!(p.kind, PlaceholderKind::Circle);
                for y in r.y + 10..r.bottom() - 10 {
                    assert_eq!(out[4 * (y * W + r.x + r.width / 2)], p.fill[2]);
                }
            }
            assert_eq!(out[4 * (22 * W + 24)], 230);
            assert_eq!(out[4 * (152 * W + 410)], 70);
        }
    }
}

fn capsule(buf: &mut [u8], r: PixelRect, outline: bool) {
    let rad = r.height / 2;
    for v in 0..r.height {
        for u in 0..r.width {
            let dx = (2 * rad).saturating_sub(2 * u.min(r.width - 1 - u) + 1);
            let dy = (2 * v + 1).abs_diff(2 * rad);
            let d = dx * dx + dy * dy;
            if d <= r.height.pow(2) && (!outline || d > (r.height - 2).pow(2)) {
                paint(
                    buf,
                    rect(r.x + u, r.y + v, 1, 1),
                    if outline { 215 } else { 20 },
                );
            }
        }
    }
    for x in (r.x + r.width / 2 - 18..r.x + r.width / 2 + 18).step_by(5) {
        paint(
            buf,
            rect(x, r.y + rad - 8, 2, 16),
            if outline { 20 } else { 255 },
        );
    }
}

#[test]
fn capsule_rims_join_but_unconnected_rules_and_card_frames_survive() {
    let mut buf = vec![255; W * H * 4];
    let buttons = [
        rect(14, 88, 242, 60),
        rect(270, 88, 242, 60),
        rect(14, 220, 498, 72),
    ];
    for (i, r) in buttons.into_iter().enumerate() {
        capsule(&mut buf, r, i == 0);
    }
    paint(&mut buf, rect(341, 269, 34, 59), 115);
    for y in [30, 72, 182] {
        paint(&mut buf, rect(10, y, 500, 1), 215);
    }
    for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
        for grain in 1..=3 {
            let (items, out) = run(&buf, scope, grain, &[]);
            let visible: Vec<_> = items.iter().filter(|p| p.fill != p.container_bg).collect();
            assert_eq!(visible.len(), 3, "{scope:?} {grain} {items:?}");
            let tone = |r| visible.iter().find(|p| p.rect == r).unwrap().fill[0];
            assert!(tone(buttons[0]) > tone(buttons[1]));
            for r in buttons {
                let p = visible.iter().find(|p| p.rect == r).unwrap();
                assert_eq!(p.kind, PlaceholderKind::RoundedPill);
                assert_eq!(out[4 * (r.y * W + r.x + r.width / 2)], 255);
                assert_eq!(
                    out[4 * ((r.y + r.height / 2) * W + r.x + r.width / 2)],
                    p.fill[2]
                );
            }
            for y in [30, 72, 182] {
                for x in 10..510 {
                    assert_eq!(out[4 * (y * W + x)], 215);
                }
            }
            assert_eq!(out[4 * (322 * W + 352)], 255);
        }
    }
}

#[test]
fn faint_copy_behind_a_heading_is_not_a_row_of_tiny_icons() {
    let heading = rect(168, 130, 180, 32);
    for paper in [255u8, 16] {
        let mut buf = [paper, paper, paper, 255].repeat(W * H);
        for x in (48..468).step_by(8) {
            for y in 130..148 {
                let delta = 31 - ((y - 130) * 4 / 3) as u8;
                let ink = if paper == 255 {
                    paper - delta
                } else {
                    paper + delta
                };
                paint(
                    &mut buf,
                    rect(x, y, if y == 130 || y == 136 { 5 } else { 2 }, 1),
                    ink,
                );
            }
        }
        for x in (heading.x..heading.right()).step_by(6) {
            paint(&mut buf, rect(x, 132, 3, 28), 255 - paper);
        }
        paint(&mut buf, rect(22, 186, 470, 1), 97);
        let (items, out) = run(&buf, SimplifyScope::Region, 2, &[heading]);
        assert_eq!(
            items.iter().filter(|p| p.fill != p.container_bg).count(),
            1,
            "{items:?}"
        );
        for x in (48..156).chain(362..470) {
            for y in 130..148 {
                assert_eq!(out[4 * (y * W + x)], paper, "{x},{y}");
            }
            assert_eq!(out[4 * (186 * W + x)], 97);
        }
        assert_ne!(out[4 * (146 * W + 250)], paper);
    }
}

#[test]
fn inline_dots_join_the_paragraph_and_detached_icon_strokes_share_one_face() {
    let mut buf = vec![255; W * H * 4];
    for y in 0..26 {
        paint(&mut buf, rect(60 - y / 2, 20 + y, 3, 1), 25);
        paint(&mut buf, rect(72 - y / 2, 20 + y, 3, 1), 25);
    }
    for x in [160, 166, 172] {
        paint(&mut buf, rect(x, 148, 3, 3), 20);
    }
    let words = [
        rect(40, 100, 360, 20),
        rect(40, 131, 114, 21),
        rect(181, 130, 212, 22),
        rect(40, 161, 207, 21),
    ];
    let (items, out) = run(&buf, SimplifyScope::Region, 2, &words);
    assert_eq!(items.len(), 4, "{items:?}");
    let lines: Vec<_> = items.iter().filter(|p| p.rect.y > 80).collect();
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|p| p.kind == PlaceholderKind::BodyBar));
    for x in [160, 166, 172] {
        assert_ne!(out[4 * (149 * W + x)], 20);
    }
    for y in 0..26 {
        for x in [60, 72] {
            assert_ne!(out[4 * ((20 + y) * W + x - y / 2)], 25);
        }
    }
}

#[test]
fn paragraph_spaces_join_across_tier_noise_but_not_between_columns() {
    let buf = [7, 7, 7, 255].repeat(W * H);
    let words = [
        rect(20, 40, 95, 20),
        rect(129, 39, 325, 23),
        rect(20, 70, 105, 21),
        rect(139, 70, 160, 21),
        rect(314, 70, 134, 21),
        rect(20, 100, 135, 21),
        rect(20, 180, 98, 20),
        rect(132, 180, 96, 20),
    ];
    for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
        let (items, _) = run(&buf, scope, 2, &words);
        assert_eq!(items.len(), 5, "{items:?}");
        for (y, end) in [(50, 454), (80, 448), (110, 155)] {
            let bar = items
                .iter()
                .find(|p| p.rect.y <= y && y < p.rect.bottom())
                .unwrap();
            assert_eq!(
                (bar.rect.x, bar.rect.right(), bar.kind),
                (20, end, PlaceholderKind::BodyBar)
            );
        }
        let (fine, _) = run(&buf, scope, 1, &words);
        assert_eq!(fine.len(), words.len());
    }
}

#[test]
fn outline_menu_and_square_badge_keep_their_silhouettes_without_splitting_text() {
    let mut buf = [7, 7, 7, 255].repeat(W * H);
    let menu = rect(420, 18, 54, 54);
    for y in 0..54i32 {
        for x in 0..54i32 {
            let d = (2 * x - 53).pow(2) + (2 * y - 53).pow(2);
            if (2600..=2916).contains(&d) {
                paint(
                    &mut buf,
                    rect(menu.x + x as usize, menu.y + y as usize, 1, 1),
                    72,
                );
            }
        }
    }
    for x in [437, 445, 453] {
        paint(&mut buf, rect(x, 43, 4, 4), 230);
    }
    let name = rect(20, 130, 64, 23);
    paint(&mut buf, rect(20, 130, 26, 4), 230);
    paint(&mut buf, rect(28, 130, 4, 23), 230);
    for x in [48, 57, 66, 80] {
        paint(&mut buf, rect(x, 130, 4, 23), 230);
    }
    let badge = rect(107, 130, 22, 22);
    paint(&mut buf, badge, 230);
    for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
        let (items, _) = run(&buf, scope, 2, &[name, rect(436, 41, 22, 10), badge]);
        assert_eq!(items.len(), 3, "{items:?}");
        for (r, kind) in [
            (name, PlaceholderKind::TitleBar),
            (badge, PlaceholderKind::RoundedRect),
            (menu, PlaceholderKind::Circle),
        ] {
            assert!(
                items.iter().any(|p| p.rect == r && p.kind == kind),
                "{r:?}: {items:?}"
            );
        }
    }
}

#[test]
fn dim_logo_backing_and_coloured_link_survive_a_single_ocr_run() {
    let logo = rect(20, 34, 36, 36);
    let mark = rect(25, 39, 26, 26);
    let line = rect(70, 42, 230, 20);
    let mut buf = [7, 7, 7, 255].repeat(W * H);
    paint(&mut buf, logo, 0);
    paint(&mut buf, mark, 215);
    paint(&mut buf, rect(28, 42, 20, 20), 0);
    for x in (70..210).step_by(5) {
        paint(&mut buf, rect(x, 42, 2, 20), 180);
    }
    for x in (216..300).step_by(5) {
        for y in 42..62 {
            let at = (y * W + x) * 4;
            buf[at..at + 3].copy_from_slice(&[235, 148, 12]);
        }
    }
    let (items, _) = run(&buf, SimplifyScope::Region, 2, &[mark, line]);
    assert_eq!(items.len(), 3, "{items:?}");
    assert!(items
        .iter()
        .any(|p| p.kind == PlaceholderKind::RoundedRect && p.rect == logo));
    let link = items.iter().find(|p| p.rect.x == 216).unwrap();
    assert!(link.fill[2] > link.fill[0] + 60);
    assert!(items
        .iter()
        .any(|p| p.rect.x == 70 && p.rect.right() <= 210 && p.fill[2].abs_diff(p.fill[0]) < 10));
}

#[test]
fn only_a_printed_glyph_can_bridge_an_extra_wide_gap() {
    let mut buf = [7, 7, 7, 255].repeat(W * H);
    let a = rect(50, 150, 180, 20);
    let b = rect(263, 150, 176, 20);
    assert!(!fragments::missing_glyph(&buf, W, a, b));
    paint(&mut buf, rect(235, 150, 21, 20), 210);
    assert!(fragments::missing_glyph(&buf, W, a, b));
    paint(&mut buf, rect(231, 0, 1, H), 210);
    assert!(!fragments::missing_glyph(&buf, W, a, b));
}
