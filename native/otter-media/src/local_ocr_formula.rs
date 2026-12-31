//! WinRT sometimes splits one equation into unrelated lines, or puts prose at
//! either end of it. Build *one* hit per equation, not a second layer of text.
//! Only the selection scene changes. Keep the original transcript for editing and indexing.
use otter_core::{
    native_ocr_scene,
    native_ocr_text::{LineBox, OcrDocument, WordBox},
};
use serde_json::Value;

#[path = "local_ocr_fraction.rs"]
mod fraction;
#[path = "local_ocr_math.rs"]
mod math;
#[path = "local_ocr_math_recover.rs"]
mod recover;
#[path = "local_ocr_math_regions.rs"]
mod regions;
#[path = "local_ocr_formula_retain.rs"]
mod retain;
pub use retain::retain_unedited;

#[derive(Clone, Copy)]
struct Area {
    l: f64,
    t: f64,
    r: f64,
    b: f64,
}
impl Area {
    fn new(l: f64, t: f64, w: f64, h: f64) -> Self {
        Self {
            l,
            t,
            r: l + w,
            b: t + h,
        }
    }
    fn line(v: &LineBox) -> Self {
        Self::new(v.left, v.top, v.width, v.height)
    }
    fn words(words: &[WordBox]) -> Self {
        words
            .iter()
            .map(|w| Self::new(w.left, w.top, w.width, w.height))
            .reduce(Self::union)
            .expect("nonempty OCR span")
    }
    fn union(self, v: Self) -> Self {
        Self {
            l: self.l.min(v.l),
            t: self.t.min(v.t),
            r: self.r.max(v.r),
            b: self.b.max(v.b),
        }
    }
    fn height(self) -> f64 {
        self.b - self.t
    }
    fn line_box(self, text: String) -> LineBox {
        LineBox {
            text,
            left: self.l,
            top: self.t,
            width: self.r - self.l,
            height: self.height(),
            words: vec![],
        }
    }
}

struct Run {
    row: usize,
    sources: u128,
    text: String,
    area: Area,
    kind: Kind,
    start: usize,
}
#[derive(PartialEq)]
enum Kind {
    Prose,
    Candidate,
    Formula,
    Display,
}
impl Run {
    fn formula(&self) -> bool {
        matches!(self.kind, Kind::Formula | Kind::Display)
    }
}

fn marker(ch: char) -> bool {
    matches!(ch,'='|'＝'|'±'|'×'|'÷'|'²'|'³'|'¹'|'∓'|'⁰'..='₟'|'∀'..='⋿'|'＋'|'^'|'+')
}
fn word(s: &str, w: &WordBox) -> bool {
    // A thin 一 in a mathematical run is often a horizontal stroke. Keep
    // its literal recognized character, not a guessed minus sign.
    if s == "一" {
        return w.width > 2. * w.height;
    }
    if matches!(s, "。" | "." | "!") {
        return false;
    }
    s.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || marker(c)
            || matches!(
                c,
                'Α'..='ω'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '（'
                    | '）'
                    | '.'
                    | '。'
                    | '／'
                    | '：'
                    | '/'
                    | '-'
                    | '−'
                    | '—'
                    | '_'
                    | '*'
                    | '<'
                    | '>'
                    | '\\'
                    | '|'
                    | '!'
                    | '$'
                    | '#'
            )
    }) && (!s.chars().all(|c| c.is_ascii_alphabetic()) || s.len() <= 3)
}

fn math(s: &str) -> bool {
    let operand = |c: char| c.is_ascii_alphanumeric() || matches!(c, 'Α'..='ω');
    (s.contains(marker) && s.contains(operand))
        || s.starts_with("f(")
        || s.contains("\\frac")
        || s.contains("\\sqrt")
        || (s.contains(['/', '／', '*', '−'])
            && s.chars().any(|c| c.is_ascii_alphabetic())
            && s.chars().any(|c| c.is_ascii_digit()))
}

// A missing radical, relation or exponent can leave a wide hole in the word
// list. Split only on a genuine gutter, not on the width of that hole alone.
fn gutter(a: &WordBox, b: &WordBox, band: Area, raster: Option<&fraction::Raster<'_>>) -> bool {
    let left = a.left + a.width;
    let gap = b.left - left;
    let em = band.height();
    if gap < em * 0.75 || em < 5. {
        return false;
    }
    if gap > em * 3. || em > 96. {
        return true;
    }
    let Some(raster) = raster else {
        return gap > em * 1.3;
    };
    let margin = (em * 0.1).ceil();
    !((left + margin) as usize..(b.left - margin) as usize).any(|x| raster.ink(x, band))
}

// An independent, parenthesized condition can contain a misread relation.
// Tolerate one small, unknown mark between operands. Keep its exact text;
// neither a missing nor a damaged glyph tells us which relation it was.
fn condition(text: &str, words: &[WordBox], em: f64) -> Option<usize> {
    let token = |w: &WordBox| &text[w.byte_start..w.byte_end];
    if !token(&words[0]).starts_with(['(', '（']) {
        return None;
    }
    let n = words
        .iter()
        .take(12)
        .position(|w| token(w).ends_with([')', '）']))?
        + 1;
    let body = &text[words[0].byte_start..words[n - 1].byte_end];
    if body.chars().skip(1).any(|c| matches!(c, '(' | '（')) {
        return None;
    }
    let mut unknown = false;
    for (i, w) in words[..n].iter().enumerate() {
        let s = token(w);
        if !word(s, w) {
            if i == 0
                || i + 1 == n
                || unknown
                || w.width.max(w.height) > em * 0.75
                || s.chars().count() != 1
                || !s.chars().all(char::is_alphabetic)
            {
                return None;
            }
            unknown = true;
        }
    }
    (math(body)
        || body.chars().any(|c| c.is_ascii_digit())
            && body
                .chars()
                .any(|c| c.is_ascii_alphabetic() || matches!(c, 'Α'..='ω')))
    .then_some(n)
}

fn split(row: usize, line: &LineBox, raster: Option<&fraction::Raster<'_>>, out: &mut Vec<Run>) {
    let text = &line.text;
    let plain = |kind| Run {
        row,
        sources: 1 << row,
        text: text.clone(),
        area: Area::line(line),
        kind,
        start: 0,
    };
    if text.contains("://")
        || text.contains('@')
        || text.starts_with("www.")
        || line.words.len() > 256
        || text.len() > 1024
    {
        out.push(plain(Kind::Prose));
        return;
    }
    if line.words.is_empty() {
        out.push(plain(if math(text) {
            Kind::Formula
        } else {
            Kind::Prose
        }));
        return;
    }
    let candidate = |w: &WordBox| word(&text[w.byte_start..w.byte_end], w);
    let band = Area::line(line);
    let append = |out: &mut Vec<Run>, words: &[WordBox], detached: bool| {
        let s = &text[words[0].byte_start..words.last().unwrap().byte_end];
        let kind = if detached || candidate(&words[0]) && math(s) {
            Kind::Formula
        } else if candidate(&words[0]) {
            Kind::Candidate
        } else {
            Kind::Prose
        };
        let mut area = Area::words(words);
        // A leading binary operator may be the first *legible* token after
        // a highlight. Follow nearby ink only as far as the preceding word.
        if kind == Kind::Formula && s.starts_with(['+', '＋', '=', '＝', '±', '×', '÷']) {
            if let Some(image) = raster.filter(|_| (5.0..=96.).contains(&line.height)) {
                let edge = out
                    .last()
                    .filter(|r| r.row == row)
                    .map_or(band.l, |r| r.area.r);
                let start = edge.max(area.l - 2. * line.height).ceil() as usize;
                for x in (start..area.l as usize).rev() {
                    if area.l - x as f64 > line.height * 0.35 + 1. {
                        break;
                    }
                    if image.ink(x, band) {
                        area.l = x as f64;
                        area.t = band.t;
                        area.b = band.b;
                    }
                }
            }
        }
        out.push(Run {
            row,
            sources: 1 << row,
            text: s.into(),
            area,
            start: words[0].byte_start,
            kind,
        });
    };
    let contiguous =
        |a: &WordBox, b: &WordBox| !(candidate(a) && candidate(b) && gutter(a, b, band, raster));
    for mut section in line.words.chunk_by(contiguous) {
        if out
            .last()
            .is_some_and(|prev| prev.row == row && prev.formula())
        {
            if let Some(n) = condition(text, section, line.height) {
                append(out, &section[..n], true);
                section = &section[n..];
            }
        }
        for words in section.chunk_by(|a, b| candidate(a) == candidate(b)) {
            append(out, words, false);
        }
    }
}

/// Group by proximity in source pixels rather than the engine's line order.
/// Never cross a prose fragment, a paragraph boundary or a wide column gap.
fn inline(runs: &mut Vec<Run>) {
    let mut i = 0;
    while i < runs.len() {
        if runs[i].kind != Kind::Formula {
            i += 1;
            continue;
        }
        let a = runs[i].area;
        let near = |b: Area| {
            let overlap = a.b.min(b.b) - a.t.max(b.t);
            let gap = a.l.max(b.l) - a.r.min(b.r);
            overlap >= a.height().min(b.height()) * 0.5
                && gap >= -1.
                && gap <= a.height().max(b.height()) * 1.3
        };
        let adjacent = [false, true].into_iter().find_map(|left| {
            runs.iter()
                .enumerate()
                .filter(|(j, r)| i != *j && (r.area.l < a.l) == left && near(r.area))
                .min_by(|(_, l), (_, r)| {
                    let gap = |b: Area| a.l.max(b.l) - a.r.min(b.r);
                    gap(l.area).total_cmp(&gap(r.area))
                })
                // Never undo an explicit boundary in a single WinRT row.
                .filter(|(_, r)| {
                    runs[i].sources & r.sources == 0
                        && matches!(r.kind, Kind::Candidate | Kind::Formula)
                })
        });
        let Some((j, _)) = adjacent else {
            i += 1;
            continue;
        };
        let (first, last) = (i.min(j), i.max(j));
        let next = runs.remove(last);
        let prev = &mut runs[first];
        if prev.area.l > next.area.l {
            prev.text = format!("{} {}", next.text, prev.text);
        } else {
            prev.text.push(' ');
            prev.text.push_str(&next.text);
        }
        prev.area = prev.area.union(next.area);
        prev.sources |= next.sources;
        prev.kind = Kind::Formula;
        i = first;
    }
}

/// Input is the validated local OCR document, never a raw external scene.
pub fn selection_scene(doc: &OcrDocument, pixels: &[u8]) -> Value {
    let fallback = || native_ocr_scene::build_surface_scene(doc, pixels);
    let mut runs = Vec::new();
    let raster = fraction::Raster::new(doc, pixels);
    for (row, line) in doc.lines.iter().take(128).enumerate() {
        split(row, line, raster.as_ref(), &mut runs);
        if runs.len() > 256 {
            return fallback();
        }
    }
    if let Some(image) = raster.as_ref() {
        fraction::group(doc, image, &mut runs);
    }
    inline(&mut runs);
    // Verify independent rows before folding, while list markers and
    // adjoining prose still have their own non-overlapping word boxes.
    let mut budget = math::Budget::new();
    recover::standalone(doc, pixels, &mut runs, &mut budget);
    if !runs.iter().any(Run::formula) {
        return fallback();
    }
    // Restore each untouched row exactly, including spaces and its editable
    // payload ID. Split nodes never obscure a second, unsplit copy of the row.
    let mut folded: Vec<Run> = Vec::new();
    for run in runs {
        if let Some(prior) = folded
            .last_mut()
            .filter(|r| r.row == run.row && !r.formula() && !run.formula())
        {
            let original = &doc.lines[run.row].text;
            if original[prior.start + prior.text.len()..run.start]
                .trim()
                .is_empty()
            {
                prior.text = original[prior.start..run.start + run.text.len()].into();
                prior.area = prior.area.union(run.area);
                continue;
            }
        }
        folded.push(run);
    }
    let mut rows = Vec::new();
    let mut ids = Vec::new();
    let mut parts = [0usize; 128];
    let groups = retain::groups(&folded);
    math::refine(doc, pixels, &mut folded, &mut budget);
    for run in folded {
        let row = run.row;
        let n = rows.len();
        let id = if run.formula() {
            format!("ocr-formula-local-{n}")
        } else {
            parts[row] += 1;
            if parts[row] == 1 {
                format!("ocr-text-{row}")
            } else {
                format!("ocr-text-{row}-part-{}", parts[row])
            }
        };
        rows.push(run.area.line_box(run.text));
        ids.push((id, if run.sources == 0 { 0 } else { groups[row] }));
    }
    if rows.len() > 128 || rows.iter().any(|r| r.text.len() > 1024) {
        return fallback();
    }
    let mut scene = native_ocr_scene::selection_scene(
        doc.source_width,
        doc.source_height,
        rows.iter().enumerate(),
    );
    let children = scene["children"].as_array_mut().expect("host scene");
    if children.len() != ids.len() {
        return fallback();
    }
    for (n, (block, (id, group))) in children.iter_mut().zip(ids).enumerate() {
        if group != 0 {
            block["id"] = format!("ocr-block-{n}-local-{group:x}").into();
        }
        block["children"][0]["id"] = id.into();
    }
    scene
}

/// Host gesture fixtures need the same union rule, not access to private run state.
#[cfg(feature = "test-support")]
pub fn fixture_line(text: String, words: Vec<WordBox>) -> LineBox {
    let mut line = Area::words(&words).line_box(text);
    line.words = words;
    line
}

#[test]
fn missing_pixels_preserve_plain_selection_and_the_editable_transcript() {
    let doc = OcrDocument {
        source_width: 120,
        source_height: 32,
        full_text: "plain text".into(),
        lines: vec![Area::new(2., 3., 90., 18.).line_box("plain text".into())],
    };
    let scene = selection_scene(&doc, &[]);
    assert_eq!(scene, native_ocr_scene::build_surface_scene(&doc, &[]));
    let node = &scene["children"][0]["children"][0];
    assert_eq!(node["id"], "ocr-text-0");
    assert_eq!(node["props"]["text"], doc.full_text);
}
