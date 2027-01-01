//! Build-time comment and insignificant-whitespace compaction for embedded QuickJS bootstrap modules.
//! Keeps all 30 handwritten `src/surface_javascript_*.js` modules untouched on disk while verifying
//! 100% lexical token-stream equivalence (`lex_tokens(raw) == lex_tokens(compacted)`) at build time.
use std::{fs, path::PathBuf};

const MODULES: &[&str] = &[
    "surface_javascript_bootstrap.js",
    "surface_javascript_tree.js",
    "surface_javascript_attributes.js",
    "surface_javascript_selectors.js",
    "surface_javascript_markup.js",
    "surface_javascript_json.js",
    "surface_javascript_css_grid_tracks.js",
    "surface_javascript_css_grid.js",
    "surface_javascript_css_spatial.js",
    "surface_javascript_css_values.js",
    "surface_javascript_css_selectors.js",
    "surface_javascript_css_declarations.js",
    "surface_javascript_css_sheets.js",
    "surface_javascript_css_projection.js",
    "surface_javascript_geometry.js",
    "surface_javascript_animation.js",
    "surface_javascript_timers.js",
    "surface_javascript_resize.js",
    "surface_javascript_canvas.js",
    "surface_javascript_canvas_context.js",
    "surface_javascript_canvas_path.js",
    "surface_javascript_css_fonts.js",
    "surface_javascript_event_target.js",
    "surface_javascript_form.js",
    "surface_javascript_focus.js",
    "surface_javascript_hover.js",
    "surface_javascript_css_borders.js",
    "surface_javascript_services.js",
    "surface_javascript_result.js",
    "surface_javascript_images.js",
];

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' || !ch.is_ascii()
}

fn is_regex_prev_kw(w: &str) -> bool {
    matches!(
        w,
        "return"
            | "typeof"
            | "instanceof"
            | "in"
            | "of"
            | "void"
            | "delete"
            | "throw"
            | "case"
            | "new"
    )
}

fn is_regex_prev_punct(ch: char) -> bool {
    matches!(
        ch,
        '\0' | '('
            | ','
            | '='
            | ':'
            | '['
            | '!'
            | '&'
            | '|'
            | '?'
            | '{'
            | '}'
            | ';'
            | '+'
            | '-'
            | '~'
            | '^'
            | '%'
            | '<'
            | '>'
    )
}

fn lex_tokens(src: &str) -> Vec<String> {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut out = Vec::new();
    let mut last_punct = '\0';
    let mut last_word = String::new();
    while i < n {
        let ch = chars[i];
        if ch.is_ascii_whitespace() {
            i += 1;
        } else if ch == '/' && i + 1 < n && chars[i + 1] == '/' {
            i += 2;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && i + 1 < n && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            assert!(i + 1 < n, "unterminated block comment in JS bootstrap");
            i += 2;
        } else if matches!(ch, '\'' | '"' | '`') {
            let start = i;
            let quote = ch;
            i += 1;
            while i < n {
                let c = chars[i];
                i += 1;
                if c == '\\' && i < n {
                    i += 1;
                } else if c == quote {
                    break;
                }
            }
            out.push(chars[start..i].iter().collect());
            last_punct = quote;
            last_word.clear();
        } else if ch == '/' && (is_regex_prev_punct(last_punct) || is_regex_prev_kw(&last_word)) {
            let start = i;
            i += 1;
            let mut in_class = false;
            while i < n {
                let c = chars[i];
                i += 1;
                if c == '\\' && i < n {
                    i += 1;
                } else if c == '[' {
                    in_class = true;
                } else if c == ']' {
                    in_class = false;
                } else if c == '/' && !in_class {
                    while i < n && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    break;
                }
            }
            out.push(chars[start..i].iter().collect());
            last_punct = '/';
            last_word.clear();
        } else if is_ident_char(ch) {
            let start = i;
            while i < n && is_ident_char(chars[i]) {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            last_punct = chars[i - 1];
            last_word.clone_from(&word);
            out.push(word);
        } else {
            out.push(ch.to_string());
            last_punct = ch;
            last_word.clear();
            i += 1;
        }
    }
    out
}

fn compact_line(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut buf = String::with_capacity(line.len());
    let mut last_punct = '\0';
    let mut last_word = String::new();
    while i < n {
        let ch = chars[i];
        if matches!(ch, '\'' | '"' | '`') {
            let quote = ch;
            buf.push(ch);
            i += 1;
            while i < n {
                let c = chars[i];
                buf.push(c);
                i += 1;
                if c == '\\' && i < n {
                    buf.push(chars[i]);
                    i += 1;
                } else if c == quote {
                    break;
                }
            }
            last_punct = quote;
            last_word.clear();
        } else if ch == '/' && i + 1 < n && chars[i + 1] == '/' {
            break;
        } else if ch == '/' && (is_regex_prev_punct(last_punct) || is_regex_prev_kw(&last_word)) {
            buf.push(ch);
            i += 1;
            let mut in_class = false;
            while i < n {
                let c = chars[i];
                buf.push(c);
                i += 1;
                if c == '\\' && i < n {
                    buf.push(chars[i]);
                    i += 1;
                } else if c == '[' {
                    in_class = true;
                } else if c == ']' {
                    in_class = false;
                } else if c == '/' && !in_class {
                    while i < n && chars[i].is_ascii_alphabetic() {
                        buf.push(chars[i]);
                        i += 1;
                    }
                    break;
                }
            }
            last_punct = '/';
            last_word.clear();
        } else if ch == ' ' || ch == '\t' {
            while i < n && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            if i < n {
                if let Some(prev) = buf.chars().last() {
                    let nxt = chars[i];
                    let need = (is_ident_char(prev) && is_ident_char(nxt))
                        || (prev == '+' && nxt == '+')
                        || (prev == '-' && nxt == '-')
                        || (prev == '/' && nxt == '/');
                    if need {
                        buf.push(' ');
                    }
                }
            }
        } else if is_ident_char(ch) {
            let start = i;
            while i < n && is_ident_char(chars[i]) {
                buf.push(chars[i]);
                i += 1;
            }
            last_word = chars[start..i].iter().collect();
            last_punct = chars[i - 1];
        } else {
            buf.push(ch);
            last_punct = ch;
            last_word.clear();
            i += 1;
        }
    }
    buf
}

pub fn generate() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    println!("cargo:rerun-if-changed=build_support/js_bootstrap.rs");
    let mut raw = String::from("(");
    for (idx, name) in MODULES.iter().enumerate() {
        let rel = format!("src/{name}");
        println!("cargo:rerun-if-changed={rel}");
        let body = fs::read_to_string(manifest.join(&rel)).expect("read JS bootstrap module");
        assert!(
            !body.contains("/*"),
            "unexpected block comment in {name}; keep single-line // comments"
        );
        if idx == 0 {
            raw.push_str(&body);
            raw.push_str(")(");
        } else {
            if idx > 1 {
                raw.push(',');
            }
            raw.push_str(&body);
        }
    }
    raw.push(')');

    let mut lines = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_matches([' ', '\t', '\r']);
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let compacted = compact_line(trimmed);
        if !compacted.is_empty() {
            lines.push(compacted);
        }
    }
    let mut compact = String::with_capacity(raw.len());
    for (idx, ln) in lines.iter().enumerate() {
        if idx > 0 {
            let prev_end = lines[idx - 1].chars().last().unwrap_or('\n');
            if !matches!(prev_end, ';' | '{' | ',' | '(') {
                compact.push('\n');
            }
        }
        compact.push_str(ln);
    }
    assert_eq!(
        lex_tokens(&raw),
        lex_tokens(&compact),
        "JS bootstrap compaction altered lexical token stream"
    );
    fs::write(out.join("surface_javascript_bootstrap_raw.js"), &raw).unwrap();
    fs::write(out.join("surface_javascript_bootstrap.js"), &compact).unwrap();
}
