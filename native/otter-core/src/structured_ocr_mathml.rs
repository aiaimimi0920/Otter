//! Plain text and Windows HTML representations of one reading-ordered OCR selection.
use roxmltree::{Document, ParsingOptions};

#[path = "structured_ocr_latex.rs"]
mod latex;

const MATHML: &str = "http://www.w3.org/1998/Math/MathML";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Formula {
        latex: String,
        mathml: Option<String>,
        display: bool,
    },
}

pub fn latex_text(segments: &[Segment]) -> String {
    let mut output = String::new();
    for segment in segments {
        match segment {
            Segment::Text(text) => output.push_str(text),
            Segment::Formula { latex, display, .. } => {
                let mark = if *display { "$$" } else { "$" };
                output.push_str(mark);
                output.push_str(latex);
                output.push_str(mark);
            }
        }
    }
    output
}

/// Escape text nodes, not attributes. In particular do not quote or reinterpret prose.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Retain the original bytes, including unknown math layout and styling attributes.
/// A foreign document or active HTML is not a mathematical fragment: fall back to
/// rendering the LaTeX rather than losing the formula or inserting executable markup.
fn math_fragment(source: &str) -> bool {
    let xml = source.trim();
    if xml.len() > 1024 * 1024 || !xml.starts_with("<math") || !xml.ends_with("</math>") {
        return false;
    }
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: 65_536,
        entity_resolver: None,
    };
    let Ok(doc) = Document::parse_with_options(xml, options) else {
        return false;
    };
    let root = doc.root_element();
    if root.tag_name().name() != "math" || root.range() != (0..xml.len()) {
        return false;
    }
    for node in doc.descendants() {
        if node.is_pi() {
            return false;
        }
        if !node.is_element() {
            continue;
        }
        let tag = node.tag_name();
        if tag.namespace().is_some_and(|uri| uri != MATHML)
            || matches!(
                tag.name().to_ascii_lowercase().as_str(),
                "script"
                    | "style"
                    | "link"
                    | "meta"
                    | "base"
                    | "iframe"
                    | "frame"
                    | "object"
                    | "embed"
                    | "svg"
                    | "img"
                    | "audio"
                    | "video"
                    | "source"
                    | "form"
                    | "input"
                    | "textarea"
                    | "xmp"
                    | "plaintext"
                    | "noscript"
                    | "html"
                    | "body"
                    | "head"
            )
        {
            return false;
        }
        for attr in node.attributes() {
            let name = attr.name().to_ascii_lowercase();
            if name.starts_with("on")
                || matches!(name.as_str(), "src" | "srcdoc" | "action")
                || (name == "href" && !attr.value().starts_with('#'))
            {
                return false;
            }
            if name == "style" {
                let style = attr.value().to_ascii_lowercase();
                if ["url", "expression", "@import", "\\", "/*"]
                    .iter()
                    .any(|key| style.contains(key))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// Unbalanced input still produces a closed math object with legible source text.
pub fn latex_to_mathml(source: &str, display: bool) -> String {
    let body = latex::render(source, display)
        .unwrap_or_else(|| format!("<mtext>{}</mtext>", escape(source)));
    let mode = if display { "block" } else { "inline" };
    format!(r#"<math xmlns="{MATHML}" display="{mode}">{body}</math>"#)
}

fn header(start: usize, end: usize, first: usize, last: usize) -> String {
    format!(
        "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\n\
        StartFragment:{first:010}\r\nEndFragment:{last:010}\r\n"
    )
}

/// Word prefers a standalone MathML clipboard format over HTML. Offer it only if
/// it represents the *entire* selection; otherwise Word could drop surrounding prose.
pub fn standalone_mathml(html: &str) -> Option<&str> {
    let (_, tail) = html.split_once("<!--StartFragment-->")?;
    let fragment = tail.strip_suffix("<!--EndFragment--></body></html>")?;
    (fragment == fragment.trim() && math_fragment(fragment)).then_some(fragment)
}

/// CF_HTML offsets are UTF-8 byte indices from the beginning of the complete payload,
/// excluding the NUL appended by the clipboard owner. Retain the original MathML bytes.
pub fn word_html(segments: &[Segment]) -> String {
    const BEFORE: &str = r#"<html><head><meta charset="utf-8"></head><body style="white-space:pre-wrap"><!--StartFragment-->"#;
    const AFTER: &str = "<!--EndFragment--></body></html>";
    let mut output = header(0, 0, 0, 0);
    let start = output.len();
    output.push_str(BEFORE);
    let first = output.len();
    for item in segments {
        match item {
            Segment::Text(text) => output.push_str(&escape(text)),
            Segment::Formula {
                latex,
                mathml,
                display,
            } => {
                if let Some(fragment) = mathml.as_deref().filter(|s| math_fragment(s)) {
                    output.push_str(fragment);
                } else {
                    output.push_str(&latex_to_mathml(latex, *display));
                }
            }
        }
    }
    let last = output.len();
    output.push_str(AFTER);
    output.replace_range(..start, &header(start, output.len(), first, last));
    output
}

#[cfg(test)]
#[path = "structured_ocr_mathml_tests.rs"]
mod tests;
