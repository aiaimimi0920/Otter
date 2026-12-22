//! Pure offline Markdown (`+ ./assets/`) and single-file self-contained HTML exporters for SOP guides.
//! Strictly escapes all user/OCR text; HTML embeds base64 PNG Data URIs with zero external URLs or scripts.
use crate::sop_document::SopDocument;

/// Escape Markdown control characters so titles/notes cannot break formatting or inject links/images.
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '#' | '!' | '<' | '>' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            '\r' => {}
            _ => out.push(ch),
        }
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
        let n = idx + 1;
        out.push_str(&format!(
            "## {n}. {}\n\n",
            escape_markdown(step.title.trim())
        ));
        if !step.note.trim().is_empty() {
            for line in step.note.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    out.push_str(&format!("{}\n\n", escape_markdown(trimmed)));
                }
            }
        }
        out.push_str(&format!("![Step {n}](./assets/step-{n:02}.png)\n\n"));
    }
    out
}

/// Serialize a single-file self-contained HTML guide with inline base64 PNG data URIs,
/// adaptive light/dark + print CSS, zero external URLs/CDNs, and zero `<script>` tags.
pub fn export_single_html(doc: &SopDocument, step_pngs: &[&[u8]]) -> String {
    let safe_title = escape_html(doc.title.trim());
    let mut out = String::from(
        "<!DOCTYPE html>\n<html lang=\"zh-Hans\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n",
    );
    out.push_str(&format!("<title>{safe_title}</title>\n<style>\n"));
    out.push_str(
        ":root{color-scheme:light dark;--bg:#090C11;--card:#0E1218;--border:#24282E;\
         --accent:#D9FF38;--text:#F7F8EF;--muted:#9CA3AF}\n\
         @media(prefers-color-scheme:light){:root{--bg:#F8FAFC;--card:#FFFFFF;--border:#E2E8F0;\
         --accent:#111827;--text:#0F172A;--muted:#475569}}\n\
         @media print{:root{--bg:#FFFFFF;--card:#FFFFFF;--border:#CBD5E1;--text:#0F172A;\
         --muted:#475569}.step{break-inside:avoid}}\n\
         body{margin:0;padding:32px 20px;background:var(--bg);color:var(--text);\
         font:15px/1.55 system-ui,-apple-system,Segoe UI,sans-serif}\n\
         main{max-width:860px;margin:0 auto}\n\
         h1{font-size:26px;margin:0 0 24px;letter-spacing:-0.02em}\n\
         .step{background:var(--card);border:1px solid var(--border);border-radius:12px;\
         padding:18px;margin-bottom:20px}\n\
         .head{display:flex;align-items:center;gap:12px;margin-bottom:10px}\n\
         .num{display:inline-flex;align-items:center;justify-content:center;width:28px;height:28px;\
         border-radius:999px;background:#D9FF38;color:#090C11;font-weight:700;font-size:13px;flex:none}\n\
         h2{font-size:17px;margin:0}\n\
         p.note{margin:0 0 12px;color:var(--muted);white-space:pre-wrap}\n\
         img{display:block;max-width:100%;height:auto;border:1px solid var(--border);border-radius:8px}\n\
         </style>\n</head>\n<body>\n<main>\n",
    );
    out.push_str(&format!("<h1>{safe_title}</h1>\n"));
    for (idx, step) in doc.steps.iter().enumerate() {
        let n = idx + 1;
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
        if let Some(png) = step_pngs.get(idx).filter(|b| !b.is_empty()) {
            let encoded = base64_encode(png);
            out.push_str(&format!(
                "<img alt=\"Step {n}\" src=\"data:image/png;base64,{encoded}\">\n"
            ));
        }
        out.push_str("</section>\n");
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

#[cfg(test)]
#[path = "sop_export_text_tests.rs"]
mod tests;
