//! Pure offline Markdown (`+ ./assets/`) and single-file self-contained HTML exporters for SOP guides.
//! Strictly escapes all user/OCR text; HTML embeds base64 PNG Data URIs with zero external URLs or scripts.
use crate::{display_language::DisplayLanguage, sop_document::SopDocument};
use std::{
    io::{self, Write},
    ops::Deref,
};

/// Escape Markdown control characters so titles/notes cannot break formatting or inject links/images.
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut numeric = true;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '#' | '!' | '<' | '>' | '|' | '~'
            | '-' | '+' | '=' => {
                out.push('\\');
                out.push(ch);
            }
            '.' if numeric => out.push_str("\\."),
            '&' if chars
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '#') =>
            {
                out.push_str("\\&")
            }
            '\r' if chars.peek() == Some(&'\n') => continue,
            // Newlines in a title must not terminate its ATX heading. This tag is emitted by
            // the exporter; angle brackets in the input itself are always escaped above.
            '\r' | '\n' => out.push_str("<br>"),
            _ => out.push(ch),
        }
        numeric &= ch.is_ascii_digit();
    }
    out
}

/// Escape HTML special characters (`& < > " '`) against XSS injection.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Pure-Rust RFC 4648 base64 encoder (zero extra crate dependencies).
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Serialize `guide.md` referencing `./assets/step-XX.png`.
pub fn export_markdown(doc: &SopDocument) -> String {
    let mut out = format!("# {}\n\n", escape_markdown(doc.title.trim()));
    for (idx, step) in doc.steps.iter().enumerate() {
        let n = step.number(idx);
        let asset = idx + 1;
        out.push_str(&format!(
            "## {n}. {}\n\n",
            escape_markdown(step.title.trim())
        ));
        if !step.note.trim().is_empty() {
            out.push_str(&escape_markdown(step.note.trim()));
            out.push_str("\n\n");
        }
        out.push_str(&format!("![Step {n}](./assets/step-{asset:02}.png)\n\n"));
    }
    out
}

/// Serialize a single-file self-contained HTML guide with inline base64 PNG data URIs,
/// adaptive light/dark + print CSS, zero external URLs/CDNs, and zero `<script>` tags.
pub fn export_single_html(doc: &SopDocument, step_pngs: &[&[u8]]) -> String {
    let mut bytes = Vec::new();
    write_single_html(&mut bytes, doc, DisplayLanguage::SimplifiedChinese, |idx| {
        Ok(step_pngs.get(idx).copied().unwrap_or_default())
    })
    .expect("writing HTML to a Vec cannot fail");
    String::from_utf8(bytes).expect("HTML is written as UTF-8")
}

/// Write one asset at a time. Only the final base64 block may have padding; all preceding
/// blocks must be multiples of three bytes so large data URIs remain contiguous and valid.
pub fn write_single_html<P: Deref<Target = [u8]>>(
    writer: &mut impl Write,
    doc: &SopDocument,
    language: DisplayLanguage,
    mut load: impl FnMut(usize) -> io::Result<P>,
) -> io::Result<()> {
    let safe_title = escape_html(doc.title.trim());
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n",language.code());
    out.push_str(&format!("<title>{safe_title}</title>\n<style>\n"));
    out.push_str(
        ":root{color-scheme:light dark;--bg:#090C11;--card:#0E1218;--border:#24282E;\
         --accent:#D9FF38;--text:#F7F8EF;--muted:#9CA3AF}\n\
         @media(prefers-color-scheme:light){:root{--bg:#F8FAFC;--card:#FFFFFF;--border:#E2E8F0;\
         --accent:#111827;--text:#0F172A;--muted:#475569}}\n\
         body{margin:0;padding:32px 20px;background:var(--bg);color:var(--text);overflow-wrap:anywhere;\
         font:15px/1.55 system-ui,-apple-system,Segoe UI,sans-serif}\n\
         main{max-width:960px;margin:0 auto}\n\
         h1,h2,p.note{white-space:pre-wrap;min-width:0}\n\
         h1{font-size:26px;margin:0 0 24px;letter-spacing:-0.02em;line-height:1.3}\n\
         .step{background:var(--card);border:1px solid var(--border);border-radius:12px;\
         padding:18px;margin-bottom:20px}\n\
         .head{display:flex;align-items:flex-start;gap:12px;margin-bottom:12px}\n\
         .num{display:inline-flex;align-items:center;justify-content:center;width:28px;height:28px;\
         border-radius:999px;background:#D9FF38;color:#090C11;font-weight:700;font-size:13px;flex:none}\n\
         h2{font-size:17px;margin:0}\n\
         p.note{margin:0 0 16px;color:var(--muted)}\n\
         img{display:block;box-sizing:border-box;margin:0 auto;max-width:100%;height:auto;\
         border:1px solid var(--border);border-radius:8px}\n\
         @media(max-width:520px){body{padding:20px 10px}.step{padding:12px;margin-bottom:12px}\
         h1{font-size:21px;margin-bottom:16px}.head{gap:8px}}\n\
         @media print{:root{color-scheme:light;--bg:#fff;--card:#fff;--border:#CBD5E1;--text:#0F172A;\
         --muted:#475569}body{padding:0}.step{break-inside:avoid}.head,h1,p.note{break-after:avoid}\
         .num{border:1px solid currentColor}img{max-height:75vh;width:auto;object-fit:contain}}\n\
         </style>\n</head>\n<body>\n<main>\n",
    );
    out.push_str(&format!("<h1>{safe_title}</h1>\n"));
    writer.write_all(out.as_bytes())?;
    for (idx, step) in doc.steps.iter().enumerate() {
        let n = step.number(idx);
        out.clear();
        out.push_str("<section class=\"step\">\n<div class=\"head\">");
        out.push_str(&format!(
            "<span class=\"num\">{n}</span><h2>{}</h2></div>\n",
            escape_html(step.title.trim())
        ));
        if !step.note.trim().is_empty() {
            out.push_str(&format!(
                "<p class=\"note\">{}</p>\n",
                escape_html(step.note.trim())
            ));
        }
        writer.write_all(out.as_bytes())?;
        let png = load(idx)?;
        if !png.is_empty() {
            let alt = match language {
                DisplayLanguage::English => format!("Step {n}"),
                DisplayLanguage::SimplifiedChinese => format!("步骤 {n}"),
            };
            write!(writer, "<img alt=\"{alt}\" src=\"data:image/png;base64,")?;
            for block in png.chunks(24 * 1024) {
                writer.write_all(base64_encode(block).as_bytes())?;
            }
            writer.write_all(b"\">\n")?;
        }
        writer.write_all(b"</section>\n")?;
    }
    writer.write_all(b"</main>\n</body>\n</html>\n")
}

#[cfg(test)]
#[path = "sop_export_text_tests.rs"]
mod tests;
