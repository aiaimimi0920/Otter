//! Reconcile verified formula boxes with selected OCR runs in reading order.
//! A single atomic run may span multiple expressions, or vice versa.
use super::{structured::Formula, Rect, Segment};

type Part = (String, Rect, bool);

fn area(f: &Formula) -> Rect {
    let [x, y, w, h] = f.bounds;
    Rect::from_box([x, y], [w, h])
}

// Width of the actual union, not the overall bounding box. Gaps, duplicate
// selections, and the edge of the line above must not count as selected ink.
fn coverage(target: Rect, boxes: impl Iterator<Item = Rect>) -> f32 {
    if target.empty() {
        return 0.;
    }
    let min_height = (target.bottom - target.top) * 0.3;
    let mut spans: Vec<_> = boxes
        .map(|r| target.intersect(r))
        .filter(|p| !p.empty() && p.bottom - p.top >= min_height)
        .collect();
    spans.sort_unstable_by(|a, b| a.left.total_cmp(&b.left));
    let mut edge = target.left;
    let mut covered = 0.;
    for span in spans {
        covered += (span.right - span.left.max(edge)).max(0.);
        edge = edge.max(span.right);
    }
    covered / (target.right - target.left)
}

pub(super) fn cached(
    parts: &[Part],
    boxes: &[Rect],
    mut formulas: Vec<Formula>,
    model_available: bool,
) -> Option<Vec<Segment>> {
    formulas.retain(|f| coverage(area(f), boxes.iter().copied()) >= 0.9);
    if formulas.is_empty() {
        return None;
    }
    let glyphs: Vec<_> = parts.iter().map(|p| p.1).collect();
    let (segments, count, complete) = stitch(parts, &glyphs, formulas);
    // A partial prior scan must not suppress a requested recognition of the
    // remaining atoms. Offline, preserve the unmatched runs as ordinary text.
    (count > 0 && (complete || !model_available)).then_some(segments)
}

// Formula v1 validates at most 64 boxes. One mask per cluster keeps this
// bounded even for a selection of 16K clusters on the local cache path.
fn matches(glyph: Rect, atomic: bool, areas: &[Rect]) -> u64 {
    if glyph.empty() {
        return 0;
    }
    let width = glyph.right - glyph.left;
    let height = glyph.bottom - glyph.top;
    let mut mask = 0;
    let mut best = 0.;
    for (i, &r) in areas.iter().enumerate() {
        let p = glyph.intersect(r);
        let (w, h) = (p.right - p.left, p.bottom - p.top);
        if h < height * 0.3 {
            continue;
        }
        if atomic {
            if w >= width.min(r.right - r.left) * 0.5 && w > 0. {
                mask |= 1 << i;
            }
        } else if w >= width * 0.5 && w * h > best {
            best = w * h;
            mask = 1 << i;
        }
    }
    if atomic && mask != 0 {
        // A tiny match cannot safely replace an entire indivisible OCR run.
        let candidates = areas
            .iter()
            .enumerate()
            .filter_map(|(i, &r)| (mask & (1 << i) != 0).then_some(r));
        if coverage(glyph, candidates) < 0.75 {
            return 0;
        }
    }
    mask
}

pub(super) fn stitch(
    parts: &[Part],
    glyphs: &[Rect],
    mut formulas: Vec<Formula>,
) -> (Vec<Segment>, usize, bool) {
    debug_assert_eq!(parts.len(), glyphs.len());
    debug_assert!(formulas.len() <= 64);
    // The selection determines reading order. Only within the same atomic
    // run do we need an explicit left-to-right order independent of the wire.
    formulas.sort_by(|a, b| a.bounds[0].total_cmp(&b.bounds[0]));
    let areas: Vec<_> = formulas.iter().map(area).collect();
    let mut hits = vec![0u64; parts.len()];
    let mut complete = true;
    let mut previous: Option<usize> = None;
    for (i, (text, _, atomic)) in parts.iter().enumerate() {
        if text.trim().is_empty() {
            continue;
        }
        hits[i] = matches(glyphs[i], *atomic, &areas);
        if *atomic && hits[i] == 0 {
            complete = false;
        }
        if let Some(last) = previous {
            let shared = hits[last] & hits[i];
            if shared != 0 {
                hits[last + 1..i].fill(shared);
            }
        }
        previous = Some(i);
    }
    let mut remaining: Vec<_> = formulas.into_iter().map(Some).collect();
    let mut segments = Vec::new();
    let mut count = 0;
    for ((text, _, _), mut mask) in parts.iter().zip(hits) {
        if mask == 0 {
            if let Some(Segment::Text(s)) = segments.last_mut() {
                s.push_str(text);
            } else {
                segments.push(Segment::Text(text.clone()));
            }
        }
        while mask != 0 {
            let index = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if let Some(f) = remaining[index].take() {
                // Adjacent inline math must not form an ambiguous `$$` marker.
                if matches!(segments.last(), Some(Segment::Formula { .. })) {
                    segments.push(Segment::Text(" ".into()));
                }
                segments.push(Segment::Formula {
                    latex: f.latex,
                    mathml: f.mathml,
                    display: f.display,
                });
                count += 1;
            }
        }
    }
    (segments, count, complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::structured_ocr_mathml::{latex_text, word_html};

    fn rect(x: f32, w: f32) -> Rect {
        Rect::from_box([x, 0.], [w, 10.])
    }
    fn formula(x: f32, w: f32, latex: &str) -> Formula {
        Formula {
            bounds: [x, 0., w, 10.],
            latex: latex.into(),
            mathml: None,
            display: false,
        }
    }

    #[test]
    fn ocr_selection_formula_keeps_adjacent_results_in_one_atom_in_visual_order() {
        let parts = [
            ("甲 ".into(), rect(0., 12.), false),
            ("???".into(), rect(12., 100.), true),
            ("。".into(), rect(112., 12.), false),
        ];
        let (segments, count, complete) = stitch(
            &parts,
            &parts.each_ref().map(|p| p.1),
            vec![
                formula(85., 25., r"(a\ne 0)"),
                formula(111., 5., "edge"),
                formula(12., 66., "ax^2+bx+c=0"),
            ],
        );
        assert!(complete);
        assert_eq!(count, 2);
        assert_eq!(latex_text(&segments), r"甲 $ax^2+bx+c=0$ $(a\ne 0)$。");
        assert_eq!(word_html(&segments).matches("<math ").count(), 2);
    }

    #[test]
    fn ocr_selection_formula_cache_requires_union_without_gaps_or_double_counting() {
        let parts = [
            ("x".into(), rect(0., 48.), false),
            (" ".into(), rect(48., 2.), false),
            ("=2".into(), rect(50., 50.), false),
        ];
        let hit = |boxes: &[Rect]| cached(&parts, boxes, vec![formula(0., 100., "x=2")], true);
        let segments = hit(&[rect(50., 50.), rect(0., 48.)]).unwrap();
        assert_eq!(latex_text(&segments), "$x=2$");
        assert!(hit(&[rect(0., 40.), rect(0., 40.), rect(80., 20.)]).is_none());
        assert!(hit(&[rect(0., 40.), Rect::from_box([40., 9.], [60., 10.])]).is_none());
    }

    #[test]
    fn ocr_selection_formula_cache_does_not_mask_uncovered_atoms_or_replace_edge_hits() {
        let parts = [
            ("first".into(), rect(0., 20.), true),
            (" ".into(), rect(20., 10.), false),
            ("second".into(), rect(30., 40.), true),
        ];
        let boxes = [parts[0].1, parts[2].1];
        for other in [formula(69., 10., "edge"), formula(42., 8., "tiny")] {
            let formulas = vec![formula(0., 20., "x=2"), other];
            assert!(cached(&parts, &boxes, formulas.clone(), true).is_none());
            let offline = cached(&parts, &boxes, formulas.clone(), false).unwrap();
            assert_eq!(latex_text(&offline), "$x=2$ second");
            let (segments, n, complete) = stitch(&parts, &parts.each_ref().map(|p| p.1), formulas);
            assert_eq!(segments, offline);
            assert_eq!(n, 1);
            assert!(!complete);
        }
    }
}
