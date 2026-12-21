//! Authorization-header (`Bearer`/`Basic`) and labeled-secret (`api_key=`, `密码：`) span scanners
//! with placeholder/prose rejection to keep false positives out of auto-redaction.
use super::{is_boundary_before, is_tok_byte, SensitiveKind, SensitiveSpan};

const LABELED_SECRETS: &[&str] = &[
    "authorization",
    "access_token",
    "refresh_token",
    "client_secret",
    "api_key",
    "api-key",
    "apikey",
    "password",
    "passwd",
    "secret",
    "token",
    "口令",
    "密钥",
    "密码",
];

fn preceded_by_auth_header(bytes: &[u8], mut i: usize) -> bool {
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b'"' | b'\'') {
        i -= 1;
    }
    if i == 0 || !matches!(bytes[i - 1], b':' | b'=') {
        return false;
    }
    i -= 1;
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b'"' | b'\'') {
        i -= 1;
    }
    for header in [&b"authorization"[..], &b"proxy-authorization"[..]] {
        if i >= header.len()
            && bytes[i - header.len()..i].eq_ignore_ascii_case(header)
            && is_boundary_before(bytes, i - header.len())
        {
            return true;
        }
    }
    false
}

fn is_basic_credentials_b64(val: &[u8]) -> bool {
    if val.len() < 8 || val.len() > 512 || !val.len().is_multiple_of(4) {
        return false;
    }
    let decode = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut colon = false;
    for chunk in val.chunks_exact(4) {
        let Some(a) = decode(chunk[0]) else {
            return false;
        };
        let Some(b) = decode(chunk[1]) else {
            return false;
        };
        let mut out = [(a << 2) | (b >> 4), 0, 0];
        let mut n = 1usize;
        if chunk[2] != b'=' {
            let Some(c) = decode(chunk[2]) else {
                return false;
            };
            out[1] = (b << 4) | (c >> 2);
            n = 2;
            if chunk[3] != b'=' {
                let Some(d) = decode(chunk[3]) else {
                    return false;
                };
                out[2] = (c << 6) | d;
                n = 3;
            }
        } else if chunk[3] != b'=' {
            return false;
        }
        for &byte in &out[..n] {
            if !(0x20..=0x7e).contains(&byte) {
                return false;
            }
            colon |= byte == b':';
        }
    }
    colon
}

pub(super) fn scan_auth_scheme(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    for (is_basic, scheme) in [(false, &b"bearer "[..]), (true, &b"basic "[..])] {
        let mut i = 0;
        while i + scheme.len() < bytes.len() {
            if bytes[i..i + scheme.len()].eq_ignore_ascii_case(scheme)
                && is_boundary_before(bytes, i)
            {
                let mut val_start = i + scheme.len();
                while val_start < bytes.len() && bytes[val_start].is_ascii_whitespace() {
                    val_start += 1;
                }
                let mut end = val_start;
                let mut alnum = 0usize;
                let mut has_digit = false;
                let mut has_punct = false;
                while end < bytes.len() && is_tok_byte(bytes[end]) {
                    let b = bytes[end];
                    if b.is_ascii_alphanumeric() {
                        alnum += 1;
                        has_digit |= b.is_ascii_digit();
                    } else {
                        has_punct = true;
                    }
                    end += 1;
                }
                let val = &line[val_start..end];
                let auth_hdr = preceded_by_auth_header(bytes, i);
                let valid = if is_basic {
                    (auth_hdr && alnum >= 6 && !is_placeholder_word(val))
                        || is_basic_credentials_b64(val.as_bytes())
                } else if auth_hdr {
                    alnum >= 6 && !is_placeholder_word(val)
                } else {
                    alnum >= 12 && (has_digit || (val.len() >= 16 && has_punct))
                };
                if valid {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::Credential,
                        start: val_start,
                        end,
                    });
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
    }
}

fn is_placeholder_word(val: &str) -> bool {
    const IGNORED: &[&str] = &[
        "active",
        "auto",
        "authentication",
        "authorization",
        "basic",
        "bearer",
        "boolean",
        "change",
        "configured",
        "create",
        "custom",
        "default",
        "delete",
        "denied",
        "disabled",
        "empty",
        "enabled",
        "encrypted",
        "example",
        "expired",
        "external",
        "false",
        "forgot",
        "granted",
        "header",
        "headervalue",
        "hidden",
        "inactive",
        "internal",
        "invalid",
        "jwt",
        "manual",
        "masked",
        "missing",
        "none",
        "null",
        "number",
        "oauth",
        "oauth2",
        "object",
        "option",
        "optional",
        "pending",
        "placeholder",
        "plaintext",
        "private",
        "public",
        "redacted",
        "required",
        "reset",
        "sample",
        "scheme",
        "settings",
        "standard",
        "string",
        "system",
        "token",
        "true",
        "undefined",
        "unknown",
        "unspecified",
        "update",
        "value",
        "verified",
        "visible",
    ];
    let lower = val.to_ascii_lowercase();
    IGNORED.contains(&lower.as_str())
}

fn is_password_label(label: &str) -> bool {
    matches!(label, "password" | "passwd" | "密码" | "口令")
}

fn is_credible_labeled_value(label: &str, val: &str, alnum: usize) -> bool {
    if alnum < 6 || val.len() < 6 || is_placeholder_word(val) {
        return false;
    }
    let lower = val.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ws://")
        || lower.starts_with("wss://")
        || lower.starts_with("process.env.")
        || lower.starts_with("env.")
        || lower.starts_with("os.environ")
        || val.starts_with('$')
        || val.starts_with('<')
        || val.contains("::")
        || val.contains("->")
        || val.contains("=>")
    {
        return false;
    }
    let bytes = val.as_bytes();
    let all_digits = bytes.iter().all(u8::is_ascii_digit);
    if all_digits {
        let same = bytes.iter().all(|&b| b == bytes[0]);
        return is_password_label(label) && !same;
    }
    let has_digit = bytes.iter().any(u8::is_ascii_digit);
    let has_punct = bytes.iter().any(|b| {
        matches!(
            b,
            b'_' | b'-' | b'.' | b'+' | b'/' | b'=' | b'!' | b'@' | b'#' | b'*'
        )
    });
    if is_password_label(label) {
        has_digit || has_punct || val.len() >= 10
    } else {
        has_digit || has_punct || val.len() >= 20
    }
}

pub(super) fn scan_labeled_values(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    for &label in LABELED_SECRETS {
        let lb = label.as_bytes();
        let mut i = 0;
        while i + lb.len() < bytes.len() {
            let matched = if lb[0].is_ascii() {
                bytes[i..i + lb.len()].eq_ignore_ascii_case(lb) && is_boundary_before(bytes, i)
            } else {
                &bytes[i..i + lb.len()] == lb
            };
            if matched {
                let mut j = i + lb.len();
                if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
                    j += 1;
                }
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                let sep_len = if j < bytes.len() && matches!(bytes[j], b':' | b'=') {
                    1
                } else if line.is_char_boundary(j) && line[j..].starts_with('：') {
                    '：'.len_utf8()
                } else {
                    0
                };
                if sep_len > 0 {
                    j += sep_len;
                    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'"' | b'\'') {
                        j += 1;
                    }
                    if bytes[j..].len() >= 7
                        && (bytes[j..j + 7].eq_ignore_ascii_case(b"bearer ")
                            || bytes[j..j + 6].eq_ignore_ascii_case(b"basic "))
                    {
                        i = j;
                        continue;
                    }
                    let val_start = j;
                    let mut alnum = 0usize;
                    while j < bytes.len()
                        && (0x21..=0x7e).contains(&bytes[j])
                        && !matches!(
                            bytes[j],
                            b',' | b';'
                                | b'"'
                                | b'\''
                                | b'&'
                                | b')'
                                | b']'
                                | b'}'
                                | b'('
                                | b'['
                                | b'{'
                                | b'<'
                                | b'>'
                                | b'`'
                                | b'|'
                        )
                    {
                        if bytes[j].is_ascii_alphanumeric() {
                            alnum += 1;
                        }
                        j += 1;
                    }
                    if j > val_start && is_credible_labeled_value(label, &line[val_start..j], alnum)
                    {
                        out.push(SensitiveSpan {
                            kind: SensitiveKind::Credential,
                            start: val_start,
                            end: j,
                        });
                        i = j;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
}
