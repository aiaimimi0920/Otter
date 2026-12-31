//! A bounded presentation parser for OCR formulas. No macro definitions, expansion,
//! I/O or TeX execution; unfamiliar commands survive as literal, escaped math text.
use super::escape;

#[path = "structured_ocr_latex_symbols.rs"]
mod symbols;

pub(super) fn render(input: &str, display: bool) -> Option<String> {
    if input.len() > 256 * 1024 {
        return None;
    }
    let mut parser = Parser {
        rest: input,
        display,
    };
    let body = parser.row(0, Stop::End)?;
    parser.rest.is_empty().then_some(body)
}

#[derive(Clone, Copy)]
enum Stop {
    End,
    Brace,
    Index,
    Cell,
}

struct Parser<'a> {
    rest: &'a str,
    display: bool,
}

impl<'a> Parser<'a> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn consume(&mut self, s: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(s) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn next(&mut self) -> Option<&'a str> {
        let width = self.rest.chars().next()?.len_utf8();
        let (ch, rest) = self.rest.split_at(width);
        self.rest = rest;
        Some(ch)
    }

    fn name(&mut self) -> Option<&'a str> {
        let n = self
            .rest
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        if n == 0 {
            return self.next();
        }
        let (name, rest) = self.rest.split_at(n);
        self.rest = rest;
        Some(name)
    }

    fn group_text(&mut self) -> Option<&'a str> {
        self.skip();
        if !self.consume("{") {
            return None;
        }
        let mut depth = 1;
        let mut escaped = false;
        for (pos, c) in self.rest.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                let (text, rest) = self.rest.split_at(pos);
                self.rest = &rest[1..];
                return Some(text);
            }
        }
        None
    }

    fn row(&mut self, depth: u8, stop: Stop) -> Option<String> {
        let mut body = String::from("<mrow>");
        loop {
            self.skip();
            let done = match stop {
                Stop::End => self.rest.is_empty(),
                Stop::Brace => self.consume("}"),
                Stop::Index => self.consume("]"),
                Stop::Cell => {
                    self.rest.starts_with('&')
                        || self.rest.starts_with(r"\\")
                        || self.rest.starts_with(r"\end{")
                }
            };
            if done {
                break;
            }
            let mut limits = self.display
                && self.rest.strip_prefix('\\').is_some_and(|s| {
                    let name = s
                        .split(|c: char| !c.is_ascii_alphabetic())
                        .next()
                        .unwrap_or_default();
                    matches!(
                        name,
                        "sum" | "prod" | "coprod" | "lim" | "max" | "min" | "bigcup" | "bigcap"
                    )
                });
            let base = self.atom(depth, false)?;
            self.skip();
            if self.consume(r"\limits") {
                limits = true;
            } else if self.consume(r"\nolimits") {
                limits = false;
            }
            let (mut lower, mut upper) = (None, None);
            loop {
                self.skip();
                if lower.is_none() && self.consume("_") {
                    lower = Some(self.atom(depth + 1, true)?);
                } else if upper.is_none() && self.consume("^") {
                    upper = Some(self.atom(depth + 1, true)?);
                } else {
                    break;
                }
            }
            let tag = match (limits, lower.is_some(), upper.is_some()) {
                (_, false, false) => {
                    body.push_str(&base);
                    continue;
                }
                (true, true, true) => "munderover",
                (true, true, false) => "munder",
                (true, false, true) => "mover",
                (false, true, true) => "msubsup",
                (false, true, false) => "msub",
                (false, false, true) => "msup",
            };
            body.push_str(&format!(
                "<{tag}>{base}{}{}</{tag}>",
                lower.unwrap_or_default(),
                upper.unwrap_or_default()
            ));
        }
        body.push_str("</mrow>");
        Some(body)
    }

    /// TeX arguments without braces consume just one token: `\frac12` is 1 over 2.
    fn atom(&mut self, depth: u8, argument: bool) -> Option<String> {
        if depth > 32 {
            return None;
        }
        self.skip();
        let token = self.next()?;
        match token {
            "{" => self.row(depth + 1, Stop::Brace),
            "}" | "^" | "_" => None,
            "\\" => {
                let name = self.name()?;
                self.command(name, depth + 1)
            }
            "-" => Some("<mo>−</mo>".into()),
            "'" => Some("<mo>′</mo>".into()),
            _ => {
                let c = token.chars().next()?;
                if c.is_ascii_digit() {
                    let n = if argument {
                        0
                    } else {
                        self.rest.bytes().take_while(u8::is_ascii_digit).count()
                    };
                    let (tail, rest) = self.rest.split_at(n);
                    self.rest = rest;
                    return Some(format!("<mn>{token}{tail}</mn>"));
                }
                let tag = if c.is_alphabetic() { "mi" } else { "mo" };
                Some(format!("<{tag}>{}</{tag}>", escape(token)))
            }
        }
    }

    fn command(&mut self, name: &str, depth: u8) -> Option<String> {
        if let Some((tag, symbol)) = symbols::symbol(name) {
            return Some(format!("<{tag}>{symbol}</{tag}>"));
        }
        Some(match name {
            "frac" | "dfrac" | "tfrac" => {
                let numerator = self.atom(depth, true)?;
                let denominator = self.atom(depth, true)?;
                format!("<mfrac>{numerator}{denominator}</mfrac>")
            }
            "sqrt" => {
                self.skip();
                if self.consume("[") {
                    let index = self.row(depth, Stop::Index)?;
                    format!("<mroot>{}{index}</mroot>", self.atom(depth, true)?)
                } else {
                    format!("<msqrt>{}</msqrt>", self.atom(depth, true)?)
                }
            }
            "mathbf" | "mathbb" | "mathcal" | "mathit" | "mathrm" | "mathsf" | "mathfrak" => {
                let style = match name {
                    "mathbf" => "bold",
                    "mathbb" => "double-struck",
                    "mathcal" => "script",
                    "mathit" => "italic",
                    "mathsf" => "sans-serif",
                    "mathfrak" => "fraktur",
                    _ => "normal",
                };
                format!(
                    r#"<mstyle mathvariant="{style}">{}</mstyle>"#,
                    self.atom(depth, true)?
                )
            }
            "text" | "mbox" | "operatorname" => {
                let text = self
                    .group_text()?
                    .replace(r"\&", "&")
                    .replace(r"\%", "%")
                    .replace(r"\$", "$");
                let tag = if name == "operatorname" {
                    "mo"
                } else {
                    "mtext"
                };
                format!("<{tag}>{}</{tag}>", escape(&text))
            }
            "hat" | "bar" | "overline" | "vec" | "tilde" | "dot" | "ddot" => {
                let accent = match name {
                    "hat" => "^",
                    "vec" => "→",
                    "dot" => "˙",
                    "ddot" => "¨",
                    "tilde" => "~",
                    _ => "¯",
                };
                format!(
                    r#"<mover accent="true">{}<mo>{accent}</mo></mover>"#,
                    self.atom(depth, true)?
                )
            }
            "begin" => self.matrix(depth)?,
            "left" | "right" => {
                self.skip();
                let fence = if self.consume("\\") {
                    symbols::symbol(self.name()?)?.1
                } else {
                    self.next()?
                };
                if fence == "." {
                    String::new()
                } else {
                    format!(r#"<mo stretchy="true">{}</mo>"#, escape(fence))
                }
            }
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan"
            | "ln" | "log" | "exp" | "lim" | "min" | "max" | "det" | "gcd" | "sup" | "inf" => {
                format!("<mo>{name}</mo>")
            }
            "quad" | "qquad" | "," | ":" | ";" | "!" | " " => {
                let width = match name {
                    "quad" => "1em",
                    "qquad" => "2em",
                    "!" => "-0.167em",
                    "," => "0.167em",
                    _ => "0.25em",
                };
                format!(r#"<mspace width="{width}"/>"#)
            }
            "&" | "%" | "$" | "#" | "_" => format!("<mo>{}</mo>", escape(name)),
            "displaystyle" | "textstyle" => String::new(),
            _ => format!("<mtext>\\{}</mtext>", escape(name)),
        })
    }

    fn matrix(&mut self, depth: u8) -> Option<String> {
        let env = self.group_text()?;
        let (left, right) = match env {
            "matrix" | "smallmatrix" | "aligned" => ("", ""),
            "bmatrix" => ("[", "]"),
            "Bmatrix" => ("{", "}"),
            "pmatrix" => ("(", ")"),
            "vmatrix" => ("|", "|"),
            "Vmatrix" => ("‖", "‖"),
            "cases" => ("{", ""),
            _ => return None,
        };
        let end = format!(r"\end{{{env}}}");
        let mut table = String::from("<mtable>");
        loop {
            table.push_str("<mtr>");
            loop {
                table.push_str("<mtd>");
                table.push_str(&self.row(depth, Stop::Cell)?);
                table.push_str("</mtd>");
                if !self.consume("&") {
                    break;
                }
            }
            table.push_str("</mtr>");
            if self.consume(r"\\") {
                self.skip();
                if !self.rest.starts_with(r"\end{") {
                    continue;
                }
            }
            if !self.consume(&end) {
                return None;
            }
            break;
        }
        table.push_str("</mtable>");
        let fence = |s: &str| {
            if s.is_empty() {
                String::new()
            } else {
                format!(r#"<mo stretchy="true">{s}</mo>"#)
            }
        };
        Some(format!(
            "<mrow>{}{}{}</mrow>",
            fence(left),
            table,
            fence(right)
        ))
    }
}
