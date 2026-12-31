//! Word-level sensitive-span detection; never returns or logs matched secret substrings.
#[path = "sensitive_patterns_labeled.rs"]
mod labeled;
#[path = "sensitive_patterns_ocr.rs"]
pub mod ocr;
#[path = "sensitive_patterns_pii.rs"]
mod pii;

pub use pii::sample_perimeter_rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensitiveKind {
    Credential,
    Email,
    Phone,
    IpAddress,
    IdNumber,
    BankCard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensitiveSpan {
    pub kind: SensitiveKind,
    pub start: usize,
    pub end: usize,
}

const TOKEN_PREFIXES: &[&str] = &[
    "github_pat_",
    "sk-ant-",
    "sk-proj-",
    "sk_live_",
    "rk_live_",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxo-",
    "sk-",
];

pub fn classify(line: &str) -> Option<SensitiveKind> {
    find_spans(line).into_iter().next().map(|s| s.kind)
}

/// Find non-overlapping secret value byte spans inside `line`, keeping surrounding field labels
/// (such as `Authorization: Bearer ` or `api_key=`) outside the returned mask range when possible.
pub fn find_spans(line: &str) -> Vec<SensitiveSpan> {
    let mut out = Vec::new();
    scan_jwt(line, &mut out);
    scan_aws_and_gcp(line, &mut out);
    scan_prefixed_tokens(line, &mut out);
    labeled::scan_auth_scheme(line, &mut out);
    labeled::scan_labeled_values(line, &mut out);
    scan_private_key(line, &mut out);
    pii::scan_all(line, &mut out);
    merge_spans(out)
}

pub(super) fn is_tok_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+' | b'/' | b'=')
}

pub(super) fn is_boundary_before(bytes: &[u8], i: usize) -> bool {
    i == 0 || !bytes[i - 1].is_ascii_alphanumeric()
}

fn is_token_boundary_before(bytes: &[u8], i: usize) -> bool {
    i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && !matches!(bytes[i - 1], b'_' | b'-' | b'/'))
}

fn is_token_boundary_after(bytes: &[u8], i: usize) -> bool {
    i >= bytes.len() || (!bytes[i].is_ascii_alphanumeric() && !matches!(bytes[i], b'_' | b'-'))
}

fn is_prefixed_tok_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn scan_jwt(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 20 < bytes.len() {
        if bytes[i..].starts_with(b"eyJ") && is_token_boundary_before(bytes, i) {
            let mut end = i;
            let mut dots = 0usize;
            while end < bytes.len() {
                let b = bytes[end];
                if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') {
                    end += 1;
                } else if b == b'.' && dots < 2 {
                    dots += 1;
                    end += 1;
                } else {
                    break;
                }
            }
            let trailing_ok =
                end == bytes.len() || (!bytes[end].is_ascii_alphanumeric() && bytes[end] != b'.');
            if dots == 2 && trailing_ok {
                let segs: Vec<&str> = line[i..end].split('.').collect();
                if segs.len() == 3 && segs[0].len() >= 8 && segs[1].len() >= 8 && segs[2].len() >= 6
                {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::Credential,
                        start: i,
                        end,
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn scan_aws_and_gcp(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if !is_token_boundary_before(bytes, i) {
            continue;
        }
        if (bytes[i..].starts_with(b"AKIA") || bytes[i..].starts_with(b"ASIA"))
            && i + 20 <= bytes.len()
            && bytes[i + 4..i + 20]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && bytes[i + 4..i + 20].iter().any(u8::is_ascii_digit)
            && is_token_boundary_after(bytes, i + 20)
        {
            out.push(SensitiveSpan {
                kind: SensitiveKind::Credential,
                start: i,
                end: i + 20,
            });
        } else if bytes[i..].starts_with(b"AIza") && i + 28 <= bytes.len() {
            let mut end = i + 4;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'-'))
            {
                end += 1;
            }
            if end - i >= 28 && is_token_boundary_after(bytes, end) {
                out.push(SensitiveSpan {
                    kind: SensitiveKind::Credential,
                    start: i,
                    end,
                });
            }
        }
    }
}

fn scan_prefixed_tokens(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    for &prefix in TOKEN_PREFIXES {
        let pbytes = prefix.as_bytes();
        let min_alnum = if prefix == "sk-" { 12 } else { 8 };
        if bytes.len() < pbytes.len() + min_alnum {
            continue;
        }
        let mut i = 0;
        while i + pbytes.len() <= bytes.len() {
            if bytes[i..].starts_with(pbytes) && is_token_boundary_before(bytes, i) {
                let mut end = i + pbytes.len();
                let mut alnum = 0usize;
                let mut has_alpha = false;
                let mut has_digit = false;
                while end < bytes.len() && is_prefixed_tok_byte(bytes[end]) {
                    if bytes[end].is_ascii_alphanumeric() {
                        alnum += 1;
                        has_alpha |= bytes[end].is_ascii_alphabetic();
                        has_digit |= bytes[end].is_ascii_digit();
                    }
                    end += 1;
                }
                let valid = if prefix == "sk-" {
                    alnum >= min_alnum && has_alpha && has_digit
                } else {
                    alnum >= min_alnum && (has_digit || alnum >= 16)
                };
                if valid && is_token_boundary_after(bytes, end) {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::Credential,
                        start: i,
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

fn scan_private_key(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    let begin = b"-----BEGIN ";
    let needle = b"PRIVATE KEY";
    let mut i = 0;
    while i + begin.len() + needle.len() <= bytes.len() {
        if bytes[i..].starts_with(begin) {
            let search_end = (i + 64).min(bytes.len());
            if let Some(rel) = bytes[i + begin.len()..search_end]
                .windows(needle.len())
                .position(|w| w == needle)
            {
                let mut end = i + begin.len() + rel + needle.len();
                while end < bytes.len() && bytes[end] == b'-' {
                    end += 1;
                }
                out.push(SensitiveSpan {
                    kind: SensitiveKind::Credential,
                    start: i,
                    end,
                });
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

fn merge_spans(mut spans: Vec<SensitiveSpan>) -> Vec<SensitiveSpan> {
    if spans.len() <= 1 {
        return spans;
    }
    spans.sort_by_key(|s| (s.start, std::cmp::Reverse(s.end)));
    let mut merged: Vec<SensitiveSpan> = Vec::with_capacity(spans.len());
    for s in spans {
        if let Some(last) = merged.last_mut() {
            if s.start <= last.end {
                last.end = last.end.max(s.end);
                continue;
            }
        }
        merged.push(s);
    }
    merged
}
