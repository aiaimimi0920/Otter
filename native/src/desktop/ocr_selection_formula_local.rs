//! Offline formatting, not a second OCR engine. Keep prose byte-for-byte,
//! recognize explicit TeX first, and never guess missing terms from a picture.
use super::Segment;
#[path = "ocr_selection_formula_symbols.rs"]
mod symbols;

const MAX_BYTES: usize = 65_536;
const MAX_FORMULAS: usize = 256;

pub(super) fn explicit(text: &str) -> bool {
    text.contains('\\') || text.matches('$').nth(1).is_some()
}

fn delimited<'a>(s: &'a str, unclosed: &mut [bool; 2]) -> Option<(usize, &'a str, bool)> {
    let (open, close, display) = if s.starts_with("$$") {
        ("$$", "$$", true)
    } else if s.starts_with('$') {
        ("$", "$", false)
    } else if s.starts_with(r"\(") {
        (r"\(", r"\)", false)
    } else if s.starts_with(r"\[") {
        (r"\[", r"\]", true)
    } else {
        return None;
    };
    // Remember missing closers: a page of malformed OCR `\(` or `\[` must
    // not rescan the remaining input on every candidate while opening a menu.
    let i = usize::from(display);
    if open.starts_with('\\') && unclosed[i] {
        return None;
    }
    let Some((body, _)) = s[open.len()..].split_once(close) else {
        if open.starts_with('\\') {
            unclosed[i] = true;
        }
        return None;
    };
    // Avoid joining two prices such as "$5 and $10" into an equation.
    if body.trim().is_empty() || (open == "$" && (body.trim() != body || body.contains('\n'))) {
        return None;
    }
    Some((open.len() + body.len() + close.len(), body, display))
}

fn function(word: &str) -> bool {
    matches!(
        word,
        "sin" | "cos" | "tan" | "log" | "lim" | "ln" | "exp" | "max" | "min"
    )
}

// Returns the next token width and whether it can be part of a math run.
// Skip a whole URL or prose word rather than examining its suffix as a variable.
fn token(s: &str) -> (usize, bool) {
    let Some(c) = s.chars().next() else {
        return (0, false);
    };
    if c.is_ascii_alphabetic() || c == '\\' {
        let skip = usize::from(c == '\\');
        let n = skip
            + s[skip..]
                .bytes()
                .take_while(u8::is_ascii_alphabetic)
                .count();
        let word = &s[skip..n];
        let rest = &s[n..];
        if rest.starts_with("://") && !word.is_empty() {
            return (
                s.find(|v: char| v.is_whitespace() || matches!(v, '，' | '。' | '；'))
                    .unwrap_or(s.len()),
                false,
            );
        }
        if skip != 0 {
            return (
                n,
                function(word)
                    || matches!(
                        word,
                        "frac"
                            | "dfrac"
                            | "tfrac"
                            | "sqrt"
                            | "sum"
                            | "int"
                            | "prod"
                            | "partial"
                            | "infty"
                            | "alpha"
                            | "beta"
                            | "gamma"
                            | "Delta"
                            | "theta"
                            | "mu"
                            | "sigma"
                            | "pi"
                            | "pm"
                            | "times"
                            | "cdot"
                            | "ne"
                            | "neq"
                            | "leq"
                            | "geq"
                            | "left"
                            | "right"
                            | "vec"
                            | "hat"
                            | "bar"
                    ),
            );
        }
        let variable = word.len() == 1
            || word.len() == 2
                && !matches!(
                    word,
                    "is" | "in" | "to" | "as" | "be" | "at" | "by" | "of" | "or" | "if" | "on"
                );
        return (n, variable || function(word) && rest.starts_with('('));
    }
    let math = c.is_ascii_digit()
        || symbols::script(c).is_some()
        || symbols::symbol(c).is_some()
        || matches!(
            c,
            ' ' | '\t'
                | '+'
                | '-'
                | '−'
                | '*'
                | '/'
                | '^'
                | '_'
                | '='
                | '<'
                | '>'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '＝'
                | '＋'
                | '－'
                | '／'
                | '∕'
        )
        || c == '.' && s.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
    (c.len_utf8(), math)
}

fn candidate(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if s.contains(['=', '＝', '\\'])
        || s.chars()
            .any(|c| symbols::script(c).is_some() || c != '·' && symbols::symbol(c).is_some())
    {
        return true;
    }
    if s.split_once('(')
        .is_some_and(|(name, _)| function(name) || matches!(name, "f" | "P"))
    {
        return true;
    }
    let mut chars = s.chars().filter(|c| !c.is_whitespace()).peekable();
    let Some(mut last) = chars.next() else {
        return false;
    };
    if s.matches(['-', '/']).nth(1).is_some()
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '/'))
    {
        return false;
    }
    let operand = |c: char| c.is_ascii_alphanumeric() || matches!(c, '(' | ')' | '{' | '}');
    while let Some(c) = chars.next() {
        if matches!(
            c,
            '+' | '-' | '−' | '*' | '/' | '^' | '_' | '<' | '>' | '＋' | '－' | '／' | '∕' | '·'
        ) && operand(last)
            && chars.peek().copied().is_some_and(operand)
        {
            return true;
        }
        last = c;
    }
    false
}

// The menu can stop at the first hint without constructing geometry or HTML.
fn visit(text: &str, mut offer: impl FnMut(usize, usize, &str, Option<bool>) -> bool) {
    let mut pos = 0;
    let mut unclosed = [false; 2];
    'scan: while pos < text.len() {
        if let Some((len, body, display)) = delimited(&text[pos..], &mut unclosed) {
            if offer(pos, pos + len, body, Some(display)) {
                return;
            }
            pos += len;
            continue;
        }
        let start = pos;
        while pos < text.len() {
            let (n, math) = token(&text[pos..]);
            if !math {
                if pos == start {
                    pos += n;
                    continue 'scan;
                }
                break;
            }
            pos += n;
        }
        let raw = &text[start..pos];
        let body = raw.trim();
        let left = start + raw.len() - raw.trim_start().len();
        if candidate(body) && offer(left, left + body.len(), body, None) {
            return;
        }
    }
}

pub(in crate::desktop) fn math_hint(text: &str) -> bool {
    let mut found = false;
    if text.len() <= MAX_BYTES {
        visit(text, |_, _, _, _| {
            found = true;
            true
        });
    }
    found
}

// A denominator made of separate number runs is ambiguous (lost powers,
// operators or layout). OCR may also have split the first run at an ideographic
// decimal point, which the prose scanner leaves outside the candidate.
fn split_denominator(source: &str, rest: &str) -> bool {
    let Some((_, denominator)) = source.rsplit_once(['/', '／', '∕']) else {
        return false;
    };
    let denominator = denominator.trim_start();
    let digits = |c: char| c.is_ascii_digit();
    if !denominator.starts_with(digits) {
        return false;
    }
    let mut tail = denominator.trim_start_matches(digits);
    if tail.is_empty() {
        if let Some(decimal) = rest.strip_prefix('。').filter(|s| s.starts_with(digits)) {
            tail = decimal.trim_start_matches(digits);
        }
    } else if let Some(decimal) = tail.strip_prefix('.') {
        tail = decimal.trim_start_matches(digits);
    }
    tail.starts_with([' ', '\t']) && tail.trim_start_matches([' ', '\t']).starts_with(digits)
}

pub(super) fn convert(text: &str) -> Option<Vec<Segment>> {
    if text.len() > MAX_BYTES || text.contains('\0') {
        return None;
    }
    let mut result = Vec::new();
    let mut cursor = 0;
    let mut count = 0;
    visit(text, |left, end, source, marked| {
        if count == MAX_FORMULAS {
            count += 1;
            return true;
        }
        let latex = if marked.is_some() {
            source.to_owned()
        } else {
            // A high recall hint should offer the menu, not manufacture a
            // valid equation from a truncated or unreadable OCR result.
            if source.starts_with(['^', '_', '=', '＝', '/', '*', '<', '>'])
                || source.ends_with(['^', '_', '=', '＝', '/', '*', '<', '>', '+', '-', '−', '√'])
                || split_denominator(source, &text[end..])
            {
                return false;
            }
            let Some(latex) = symbols::normalize(source) else {
                return false;
            };
            latex
        };
        if cursor < left {
            result.push(Segment::Text(text[cursor..left].to_owned()));
        }
        result.push(Segment::Formula {
            latex,
            mathml: None,
            display: marked.unwrap_or(false),
        });
        count += 1;
        cursor = end;
        false
    });
    if count == 0 || count > MAX_FORMULAS {
        return None;
    }
    if cursor < text.len() {
        result.push(Segment::Text(text[cursor..].to_owned()));
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::structured_ocr_mathml::{latex_text, standalone_mathml, word_html};

    #[test]
    fn ocr_selection_formula_offline_corrected_print_preserves_word_structure() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("ax² + bx + c = 0", "$ax^{2} + bx + c = 0$", &["<msup><mi>x</mi>", "<mo>=</mo><mn>0</mn>"]),
            ("(a ≠ 0)", r"$(a \neq 0)$", &["<mi>a</mi><mo>≠</mo><mn>0</mn>"]),
            ("a ≠ 0", r"$a \neq 0$", &["<mi>a</mi><mo>≠</mo><mn>0</mn>"]),
            (
                "x = (−b ± √(b² − 4ac)) / 2a",
                r"$x = (-b \pm \sqrt{b^{2} - 4ac}) / 2a$",
                &["<mo>±</mo><msqrt><mrow><msup><mi>b</mi>", "<mo>/</mo><mn>2</mn><mi>a</mi>"],
            ),
            ("Δ = b² − 4ac ≥ 0", r"$\Delta = b^{2} - 4ac \geq 0$", &["<mi>Δ</mi>", "<msup><mi>b</mi>", "<mo>≥</mo>"]),
            (
                r"f(x) = \frac{1}{σ√(2π)} e^{−(x−μ)² / 2σ²}",
                r"$f(x) = \frac{1}{\sigma\sqrt{2\pi}} e^{-{(x-\mu)}^{2} / 2\sigma^{2}}$",
                &[
                    "<mfrac><mrow><mn>1</mn></mrow><mrow><mi>σ</mi><msqrt>",
                    "<mn>2</mn><mi>π</mi></mrow></msqrt></mrow></mfrac>",
                    "<msup><mi>e</mi><mrow><mo>−</mo><msup><mrow><mo>(</mo><mi>x</mi><mo>−</mo><mi>μ</mi><mo>)</mo></mrow>",
                    "<msup><mi>σ</mi><mrow><mn>2</mn></mrow></msup></mrow></msup>",
                ],
            ),
        ];
        for &(source, want, nodes) in cases {
            assert!(math_hint(source), "{source}");
            let parts = convert(source).unwrap();
            assert_eq!(latex_text(&parts), want, "{source}");
            let html = word_html(&parts);
            let xml = standalone_mathml(&html).unwrap_or_else(|| panic!("{source}: {html}"));
            assert!(!xml.contains("<mtext>"), "{source}: {xml}");
            for &node in nodes {
                assert!(xml.contains(node), "{source}: missing {node} in {xml}");
            }
        }
    }

    #[test]
    fn ocr_selection_formula_offline_mixed_text_preserves_prose_symbols_and_existing_tex() {
        for (source, want) in [
            (
                "中文 & xₙ₊₁ = xₙ²\n结束",
                "中文 & $x_{n+1} = x_{n}^{2}$\n结束",
            ),
            (
                "When x² + y² = z² and y ≥ 0.",
                r"When $x^{2} + y^{2} = z^{2}$ and $y \geq 0$.",
            ),
            ("配比 2 / 3。", "配比 $2 / 3$。"),
            ("a / 2 x", "$a / 2 x$"),
            ("$a / 2 3$", "$a / 2 3$"),
            ("正文 $x^2$，独立\n$$y=2$$。", "正文 $x^2$，独立\n$$y=2$$。"),
            (
                r"例如 \(x^2\) 与 \[\frac{a}{b}\]。",
                r"例如 $x^2$ 与 $$\frac{a}{b}$$。",
            ),
            ("1 + αx⁻¹", r"$1 + \alpha x^{-1}$"),
            ("b ± b2一4a / 2a", r"$b \pm b2$一$4a / 2a$"),
        ] {
            assert!(math_hint(source), "{source}");
            let parts = convert(source).unwrap();
            assert_eq!(latex_text(&parts), want, "{source}");
            assert!(word_html(&parts).contains("<math "));
        }
    }

    #[test]
    fn ocr_selection_formula_offline_avoids_guessing_garbled_glyphs_and_non_math_values() {
        for source in [
            "原&x=?。",
            "当判别式^ = b2",
            "2丌",
            "1 一（x一2 / 2。2 2丌",
            "1 x 2 / 2 2丌",
            "7 ∕ 4.5 9",
            "???",
            "x=(y+",
            "残缺 √",
            "正文 & 中文 <原样>。",
            "2026-12-30 价格 $100",
            "https://arxiv.org/abs/2401.00001?x=3",
            "some_name",
            "$5 and $10",
        ] {
            assert!(convert(source).is_none(), "{source}");
        }
        assert!(convert(&"x²。".repeat(MAX_FORMULAS + 1)).is_none());
        assert!(convert(&"x=".repeat(MAX_BYTES)).is_none());
        assert!(!math_hint(&r"\(\[".repeat(MAX_BYTES / 4)));
    }
}
