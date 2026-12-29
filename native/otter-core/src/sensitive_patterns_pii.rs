//! PII span scanners (emails, phones, IPv4, validated CN IDs, Luhn bank cards) and 1px exterior
//! perimeter color sampling for auto-match solid redaction.
use super::{is_boundary_before, SensitiveKind, SensitiveSpan};
use crate::viewport::checked_image_bytes;

pub(super) fn scan_all(line: &str, out: &mut Vec<SensitiveSpan>) {
    scan_emails(line, out);
    scan_phones(line, out);
    scan_ipv4(line, out);
    scan_cn_id(line, out);
    scan_bank_cards(line, out);
}

const ASSET_EXTS: &[&str] = &[
    "avif", "bak", "bat", "bmp", "cjs", "cmd", "cpp", "css", "csv", "dll", "exe", "ftl", "gif",
    "go", "gz", "hpp", "htm", "html", "ico", "java", "jpeg", "jpg", "js", "json", "jsx", "kt",
    "less", "lock", "log", "map", "md", "mjs", "mov", "mp3", "mp4", "msi", "pdb", "pdf", "png",
    "ps1", "py", "rar", "rs", "scss", "sh", "sql", "svg", "swift", "tar", "tmp", "toml", "ts",
    "tsx", "txt", "wasm", "wav", "webp", "xml", "yaml", "yml", "zip",
];

fn valid_email_domain(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > 253 || domain.contains('@') {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    for label in &labels {
        let b = label.as_bytes();
        if b.is_empty()
            || b.len() > 63
            || !b[0].is_ascii_alphanumeric()
            || !b[b.len() - 1].is_ascii_alphanumeric()
            || !b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        {
            return false;
        }
    }
    let tld = labels[labels.len() - 1];
    (2..=24).contains(&tld.len())
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
        && !ASSET_EXTS.contains(&tld.to_ascii_lowercase().as_str())
}

fn scan_emails(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let is_mail =
        |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'@' | b'_' | b'+' | b'-');
    while i < bytes.len() {
        if is_mail(bytes[i]) {
            let raw_start = i;
            while i < bytes.len() && is_mail(bytes[i]) {
                i += 1;
            }
            let raw = &line[raw_start..i];
            let trim_l = raw
                .bytes()
                .take_while(|b| matches!(b, b'.' | b'-' | b'_' | b'+'))
                .count();
            let start = raw_start + trim_l;
            let word = line[start..i].trim_end_matches(|c| matches!(c, '.' | '-' | '_' | '+'));
            let end = start + word.len();
            if word.is_empty()
                || (start > 0 && matches!(bytes[start - 1], b'/' | b'@'))
                || (end < bytes.len() && bytes[end].is_ascii_alphanumeric())
            {
                continue;
            }
            if let Some((local, domain)) = word.split_once('@') {
                let lb = local.as_bytes();
                let local_ok = !lb.is_empty()
                    && lb.len() <= 64
                    && !local.contains("..")
                    && lb[0].is_ascii_alphanumeric()
                    && lb[lb.len() - 1].is_ascii_alphanumeric();
                if local_ok && valid_email_domain(domain) {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::Email,
                        start,
                        end,
                    });
                }
            }
        } else {
            i += 1;
        }
    }
}

fn digit_groups(s: &str) -> Vec<usize> {
    let mut groups = Vec::new();
    let mut run = 0usize;
    for b in s.bytes() {
        if b.is_ascii_digit() {
            run += 1;
        } else if run > 0 {
            groups.push(run);
            run = 0;
        }
    }
    if run > 0 {
        groups.push(run);
    }
    groups
}

fn valid_phone_parens(s: &str) -> bool {
    let mut open = false;
    let mut parens = 0usize;
    let mut inside = 0usize;
    for b in s.bytes() {
        match b {
            b'(' => {
                if open || parens >= 1 {
                    return false;
                }
                open = true;
                inside = 0;
            }
            b')' => {
                if !open || !(2..=5).contains(&inside) {
                    return false;
                }
                open = false;
                parens += 1;
            }
            b'0'..=b'9' if open => inside += 1,
            _ if open => return false,
            _ => {}
        }
    }
    !open
}

// OCR may put unrelated numbers on either side of a match. Bound lookahead
// per start and try whole space-separated prefixes, never part of a digit run.
fn number_candidates(line: &str, allowed: fn(u8) -> bool) -> impl Iterator<Item = &str> {
    let b = line.as_bytes();
    let end = (1..b.len().min(48))
        .find(|&i| {
            !allowed(b[i])
                || b[i..].starts_with(b"  ")
                || b[i..].starts_with(b"--")
                || b[i..].starts_with(b" - ")
        })
        .unwrap_or(b.len().min(48));
    (1..=end).rev().filter_map(move |i| {
        (b[i - 1].is_ascii_digit() && (i == end || matches!(b[i], b' ' | b')'))).then(|| &line[..i])
    })
}

fn number_start(bytes: &[u8], i: usize) -> bool {
    i == 0
        || (!bytes[i - 1].is_ascii_alphanumeric()
            && !matches!(bytes[i - 1], b'.' | b'_' | b'-' | b'/'))
        || (i >= 2 && bytes[i - 1] == b'-' && bytes[i - 2].is_ascii_digit())
}

fn scan_phones(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let is_ph = |b: u8| b.is_ascii_digit() || matches!(b, b'-' | b' ' | b'(' | b')');
    while i < bytes.len() {
        if number_start(bytes, i) && (bytes[i].is_ascii_digit() || bytes[i] == b'+') {
            let start = i;
            i += 1;
            for trimmed in number_candidates(&line[start..], is_ph) {
                if !valid_phone_parens(trimmed) {
                    continue;
                }
                let end = start + trimmed.len();
                let right_ok = end == bytes.len()
                    || (!bytes[end].is_ascii_alphanumeric()
                        && !matches!(bytes[end], b'.' | b'_' | b'/'));
                if !right_ok {
                    continue;
                }
                let digits: Vec<u8> = trimmed.bytes().filter(u8::is_ascii_digit).collect();
                let groups = digit_groups(trimmed);
                let cn11 = digits.len() == 11
                    && digits[0] == b'1'
                    && matches!(digits[1], b'3'..=b'9')
                    && (groups.as_slice() == [11] || groups.as_slice() == [3, 4, 4]);
                let cn13 = digits.len() == 13
                    && digits.starts_with(b"86")
                    && digits[2] == b'1'
                    && matches!(digits[3], b'3'..=b'9')
                    && matches!(groups.as_slice(), [13] | [2, 11] | [2, 3, 4, 4]);
                let is_iso_date = groups.as_slice() == [4, 2, 2] && trimmed.contains('-');
                let intl = trimmed.starts_with('+')
                    && digits.first().copied().is_some_and(|d| d != b'0')
                    && !is_iso_date
                    && ((groups.len() >= 2 && (9..=15).contains(&digits.len()))
                        || (groups.len() == 1 && (10..=15).contains(&digits.len())));
                if cn11 || cn13 || intl {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::Phone,
                        start,
                        end,
                    });
                    i = end;
                    break;
                }
            }
        } else {
            i += 1;
        }
    }
}

fn preceded_by_version_hint(line: &str, start: usize) -> bool {
    let prefix = line[..start].trim_end_matches(|c: char| matches!(c, ' ' | '\t' | ':' | '='));
    if prefix.ends_with("版本") {
        return true;
    }
    let word = prefix
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        word.as_str(),
        "v" | "ver" | "version" | "release" | "build" | "sdk" | "app" | "client"
    )
}

fn scan_ipv4(line: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let left_ok = i == 0
            || (!bytes[i - 1].is_ascii_alphanumeric()
                && !matches!(bytes[i - 1], b'.' | b'_' | b'-'));
        if bytes[i].is_ascii_digit() && left_ok {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let seg = &line[start..i];
            if seg.starts_with('.') || seg.ends_with('.') {
                continue;
            }
            let right_ok = i == bytes.len()
                || (!bytes[i].is_ascii_alphanumeric() && !matches!(bytes[i], b'.' | b'_'));
            if !right_ok || preceded_by_version_hint(line, start) {
                continue;
            }
            let parts: Vec<&str> = seg.split('.').collect();
            if parts.len() == 4
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.len() <= 3 && (p.len() == 1 || !p.starts_with('0')))
            {
                let parsed: Option<Vec<u8>> = parts.iter().map(|p| p.parse::<u8>().ok()).collect();
                if let Some(o) = parsed {
                    let excluded = o[0] == 0
                        || o == [127, 0, 0, 1]
                        || (o[0] == 255 && o[1] == 255 && o[2] == 255);
                    if !excluded {
                        out.push(SensitiveSpan {
                            kind: SensitiveKind::IpAddress,
                            start,
                            end: i,
                        });
                    }
                }
            }
        } else {
            i += 1;
        }
    }
}

fn valid_cn_province(p: u32) -> bool {
    matches!(
        p,
        11..=15 | 21..=23 | 31..=37 | 41..=46 | 50..=54 | 61..=65 | 71 | 81 | 82
    )
}

fn valid_cn_birth(y: u32, m: u32, d: u32) -> bool {
    if !(1900..=2030).contains(&y) || !(1..=12).contains(&m) || d == 0 {
        return false;
    }
    let leap = (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    d <= max_d
}

fn scan_cn_id(line: &str, out: &mut Vec<SensitiveSpan>) {
    const W: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHK: [u8; 11] = *b"10X98765432";
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 18 <= bytes.len() {
        let left_ok = is_boundary_before(bytes, i) && (i == 0 || bytes[i - 1] != b'_');
        let right_ok = i + 18 == bytes.len()
            || (!bytes[i + 18].is_ascii_alphanumeric() && bytes[i + 18] != b'_');
        if bytes[i].is_ascii_digit()
            && left_ok
            && right_ok
            && bytes[i..i + 17].iter().all(u8::is_ascii_digit)
            && (bytes[i + 17].is_ascii_digit() || matches!(bytes[i + 17], b'X' | b'x'))
        {
            let prov = line[i..i + 2].parse::<u32>().unwrap_or(0);
            let y = line[i + 6..i + 10].parse::<u32>().unwrap_or(0);
            let m = line[i + 10..i + 12].parse::<u32>().unwrap_or(0);
            let d = line[i + 12..i + 14].parse::<u32>().unwrap_or(0);
            if valid_cn_province(prov) && valid_cn_birth(y, m, d) {
                let sum: u32 = bytes[i..i + 17]
                    .iter()
                    .zip(W)
                    .map(|(&b, w)| u32::from(b - b'0') * w)
                    .sum();
                let expected = CHK[(sum % 11) as usize];
                if bytes[i + 17].to_ascii_uppercase() == expected {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::IdNumber,
                        start: i,
                        end: i + 18,
                    });
                    i += 18;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn valid_card_iin(d: &[u8]) -> bool {
    let len = d.len();
    let d2 = u16::from(d[0]) * 10 + u16::from(d[1]);
    let d3 = d2 * 10 + u16::from(d[2]);
    let d4 = d3 * 10 + u16::from(d[3]);
    (d[0] == 4 && matches!(len, 16 | 19))
        || (((51..=55).contains(&d2) || (2221..=2720).contains(&d4)) && len == 16)
        || (matches!(d2, 34 | 37) && len == 15)
        || (d2 == 62 && (16..=19).contains(&len))
        || ((d4 == 6011 || (644..=649).contains(&d3) || d2 == 65) && (16..=19).contains(&len))
        || ((3528..=3589).contains(&d4) && (16..=19).contains(&len))
}

fn valid_card_grouping(groups: &[usize], total: usize) -> bool {
    groups == [total]
        || matches!(
            groups,
            [4, 4, 4, 4] | [4, 4, 4, 4, 1..=3] | [4, 6, 5] | [4, 4, 4, 3] | [6, 10..=13]
        )
}

fn scan_bank_cards(line: &str, out: &mut Vec<SensitiveSpan>) {
    let is_card = |b: u8| b.is_ascii_digit() || matches!(b, b' ' | b'-');
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'2'..=b'6') && number_start(bytes, i) {
            let start = i;
            i += 1;
            for trimmed in number_candidates(&line[start..], is_card) {
                let end = start + trimmed.len();
                let right_ok = end == bytes.len()
                    || (!bytes[end].is_ascii_alphanumeric()
                        && !matches!(bytes[end], b'.' | b'_' | b'-' | b'/'));
                if !right_ok {
                    continue;
                }
                let digits: Vec<u8> = trimmed
                    .bytes()
                    .filter(u8::is_ascii_digit)
                    .map(|b| b - b'0')
                    .collect();
                let groups = digit_groups(trimmed);
                let all_same = digits
                    .first()
                    .is_some_and(|first| digits.iter().all(|d| d == first));
                if (15..=19).contains(&digits.len())
                    && !all_same
                    && valid_card_grouping(&groups, digits.len())
                    && valid_card_iin(&digits)
                    && luhn_ok(&digits)
                {
                    out.push(SensitiveSpan {
                        kind: SensitiveKind::BankCard,
                        start,
                        end,
                    });
                    i = end;
                    break;
                }
            }
        } else {
            i += 1;
        }
    }
}

fn luhn_ok(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (idx, &d) in digits.iter().rev().enumerate() {
        let v = if idx % 2 == 1 {
            let doubled = d * 2;
            if doubled > 9 {
                doubled - 9
            } else {
                doubled
            }
        } else {
            d
        };
        sum += u32::from(v);
    }
    sum % 10 == 0
}

/// Sample the 1px exterior perimeter around `rect` (`[x0, y0, x1, y1]`) on a top-down 32bpp PBGRA
/// buffer to estimate a clean matching fill color without ever reading hidden interior pixels.
pub fn sample_perimeter_rgb(pixels: &[u8], width: u32, height: u32, rect: [f32; 4]) -> [u8; 3] {
    if width == 0 || height == 0 || checked_image_bytes(width, height) != Some(pixels.len()) {
        return [0, 0, 0];
    }
    let (w, h) = (width as i32, height as i32);
    let x0 = (rect[0].floor() as i32).clamp(0, w - 1);
    let y0 = (rect[1].floor() as i32).clamp(0, h - 1);
    let x1 = (rect[2].ceil() as i32 - 1).clamp(x0, w - 1);
    let y1 = (rect[3].ceil() as i32 - 1).clamp(y0, h - 1);
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    let mut push = |x: i32, y: i32| {
        if x < 0 || x >= w || y < 0 || y >= h {
            return;
        }
        let off = ((y as usize) * (width as usize) + (x as usize)) * 4;
        let a = pixels[off + 3];
        if a == 0 {
            return;
        }
        let unpre =
            |c: u8| ((u16::from(c) * 255 + u16::from(a) / 2) / u16::from(a)).min(255) as u64;
        sum[0] += unpre(pixels[off + 2]);
        sum[1] += unpre(pixels[off + 1]);
        sum[2] += unpre(pixels[off]);
        count += 1;
    };
    let step_x = ((x1 - x0) / 32).max(1) as usize;
    let step_y = ((y1 - y0) / 16).max(1) as usize;
    if y0 > 0 {
        for x in (x0..=x1).step_by(step_x) {
            push(x, y0 - 1);
        }
    }
    if y1 + 1 < h {
        for x in (x0..=x1).step_by(step_x) {
            push(x, y1 + 1);
        }
    }
    if x0 > 0 {
        for y in (y0..=y1).step_by(step_y) {
            push(x0 - 1, y);
        }
    }
    if x1 + 1 < w {
        for y in (y0..=y1).step_by(step_y) {
            push(x1 + 1, y);
        }
    }
    if count == 0 {
        [0, 0, 0]
    } else {
        std::array::from_fn(|i| (sum[i] / count) as u8)
    }
}

#[cfg(test)]
#[path = "sensitive_patterns_tests.rs"]
mod tests;
