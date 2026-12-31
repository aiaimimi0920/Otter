//! Reconcile standalone printed rows with WinRT fragments. A missed row
//! has no editable source index: it can only be an atomic selection target.
use super::{math, regions, Area, Kind, OcrDocument, Run};

struct Evidence {
    members: Vec<usize>,
    sources: u128,
    old: String,
}

fn evidence(runs: &[Run], area: Area) -> Option<Evidence> {
    let mut members = Vec::new();
    let mut sources = 0;
    let mut old = String::new();
    for (i, run) in runs.iter().enumerate() {
        let a = run.area;
        if a.l >= area.r || a.r <= area.l || a.t >= area.b || a.b <= area.t {
            continue;
        }
        // Never cut a word in half or swallow a neighbouring column. The
        // system's OCR boxes may include a small amount of blank paper.
        let pad = (area.height() * 0.15).clamp(2., 5.);
        // WinRT can shift an entire baseline by several pixels. Allow this
        // vertically only, and never absorb a neighbouring row by its edge.
        let vertical = (area.height() / 3.).clamp(2., 8.);
        let overlap = a.b.min(area.b) - a.t.max(area.t);
        if a.l < area.l - pad
            || a.r > area.r + pad
            || a.t < area.t - vertical
            || a.b > area.b + vertical
            || overlap * 2. < a.height()
            || run.text.contains(['@', '\\', '$'])
            || run.text.contains("://")
            || old.len() + run.text.len() > 1024
        {
            return None;
        }
        members.push(i);
        sources |= run.sources;
        old.push_str(&run.text);
    }
    // A misidentified sign can be a Han character. A whole phrase is not
    // evidence of an equation; leave mixed prose to the inline path.
    if old
        .chars()
        .filter(|c| matches!(c, '\u{4e00}'..='\u{9fff}') && *c != '一')
        .count()
        > 1
    {
        return None;
    }
    Some(Evidence {
        members,
        sources,
        old,
    })
}

fn merge(runs: &mut Vec<Run>, area: Area, evidence: Evidence, text: String) {
    let Evidence {
        members,
        sources,
        old,
    } = evidence;
    let display = text.contains(r"\frac");
    if !members.is_empty() && !math::agrees(&old, &text, display) && !sparse_relation(&old, &text) {
        return;
    }
    let at = members.first().copied().unwrap_or_else(|| {
        runs.iter()
            .position(|r| r.area.t >= area.b)
            .unwrap_or(runs.len())
    });
    // The placeholder index of an unanchored equation is never emitted as
    // an OCR row ID or used as an edit dependency (sources == 0).
    let row = members.first().map_or(0, |&i| runs[i].row);
    for i in members.into_iter().rev() {
        runs.remove(i);
    }
    runs.insert(
        at,
        Run {
            row,
            sources,
            text,
            area,
            kind: if display {
                Kind::Display
            } else {
                Kind::Formula
            },
            start: 0,
        },
    );
}

// A short relation may have just one legible anchor, e.g. a digit after
// a misread sign. Only accept a verified single variable and single digit;
// a conflicting letter, digit, longer word or equation is not missing OCR.
fn sparse_relation(old: &str, text: &str) -> bool {
    let mut chars = text.chars().filter(|c| !c.is_whitespace());
    let (Some(var), Some('≠' | '≥' | '≤'), Some(n), None) =
        (chars.next(), chars.next(), chars.next(), chars.next())
    else {
        return false;
    };
    let mut anchors = old
        .chars()
        .filter(|c| c.is_alphanumeric() && !matches!(c, '\u{4e00}'..='\u{9fff}'));
    var.is_alphabetic()
        && n.is_ascii_digit()
        && anchors.next() == Some(n)
        && anchors.next().is_none()
        && old.contains(|c| matches!(c, '\u{4e00}'..='\u{9fff}'))
}

pub(super) fn standalone(
    doc: &OcrDocument,
    pixels: &[u8],
    runs: &mut Vec<Run>,
    budget: &mut math::Budget,
) {
    for area in regions::detect(doc, pixels) {
        let Some(evidence) = evidence(runs, area) else {
            continue;
        };
        if let Some(text) = budget.equation(pixels, doc.source_width, area) {
            merge(runs, area, evidence, text);
        }
    }
}

#[cfg(test)]
#[test]
fn offline_ocr_formula_merges_only_complete_rows_and_preserves_markers() {
    let token = |row: usize, x, y, text: &str| Run {
        row,
        sources: 1 << row,
        text: text.to_owned(),
        area: Area::new(x, y, 9., 10.),
        kind: Kind::Prose,
        start: 0,
    };
    let mut runs = vec![
        token(0, 1., 10., "·"),
        token(0, 21., 10., "a"),
        token(1, 56., 10., "3"),
        token(2, 1., 90., "备注"),
    ];
    let area = Area::new(20., 9., 46., 14.);
    assert!(evidence(&runs, Area::new(25., 9., 40., 14.)).is_none());
    for (text, count) in [("a ≠ 4", 4), ("a ≠ 3", 3)] {
        let e = evidence(&runs, area).unwrap();
        merge(&mut runs, area, e, text.into());
        assert_eq!(runs.len(), count);
        assert_eq!(runs[0].text, "·");
        assert_eq!(runs.last().unwrap().text, "备注");
    }
    assert_eq!((runs[1].sources, runs[1].text.as_str()), (3, "a ≠ 3"));
    let missing = Area::new(20., 45., 84., 16.);
    let e = evidence(&runs, missing).unwrap();
    merge(&mut runs, missing, e, "m = (p ± q) / 2".into());
    assert_eq!(runs.len(), 4);
    assert!(runs[2].formula());
    assert_eq!(runs[2].sources, 0);
    assert_eq!(runs[3].row, 2);
    let mut shifted = token(3, 21., 39., "。关3");
    shifted.area = Area::new(21., 39., 46., 20.);
    let mut runs = vec![shifted, token(4, 140., 44., "0")];
    let area = Area::new(20., 45., 48., 21.);
    for (text, expected) in [
        ("a ≠ 4", "。关3"),
        ("a + b ≥ 3", "。关3"),
        ("a ≠ 3", "a ≠ 3"),
    ] {
        let e = evidence(&runs, area).unwrap();
        merge(&mut runs, area, e, text.into());
        assert_eq!(runs[0].text, expected);
        assert_eq!(runs[1].text, "0");
    }
    assert!(runs[0].formula());
    assert!(!sparse_relation("b关3", "a ≠ 3"));
    assert!(!sparse_relation("β关3", "a ≠ 3"));
}
