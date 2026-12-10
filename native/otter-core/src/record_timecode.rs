//! Bidirectional `MM:SS.d` / pure-millisecond parsing, export scaling,
//! human-readable byte sizes, and single-segment safe filename validation.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScalePreset {
    #[default]
    Original,
    Scale75,
    Scale50,
}

impl ScalePreset {
    pub fn percent(self) -> u32 {
        match self {
            Self::Original => 100,
            Self::Scale75 => 75,
            Self::Scale50 => 50,
        }
    }

    pub fn target_size(self, [w, h]: [u32; 2]) -> [u32; 2] {
        if self == Self::Original || w == 0 || h == 0 {
            return [w, h];
        }
        let pct = self.percent();
        let even = |v: u32| ((v * pct / 100) & !1).max(2);
        [even(w), even(h)]
    }
}

pub fn format_timecode(ms: u32) -> String {
    let mins = ms / 60_000;
    let secs = (ms / 1000) % 60;
    let tenths = (ms / 100) % 10;
    format!("{mins:02}:{secs:02}.{tenths}")
}

/// Parse either `MM:SS(.d)` or 1..=6 digit pure milliseconds (`"0"`, `"250"`, `"125000"`).
pub fn parse_timecode_or_ms(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((m_str, rest)) = s.split_once(':') {
        if m_str.is_empty() || !m_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mins: u32 = m_str.parse().ok()?;
        let (sec_str, tenth) = match rest.split_once('.') {
            Some((ss, ds)) => {
                if ds.len() != 1 || !ds.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                (ss, ds.parse::<u32>().ok()?)
            }
            None => (rest, 0),
        };
        if sec_str.is_empty() || !sec_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let secs: u32 = sec_str.parse().ok()?;
        if secs >= 60 {
            return None;
        }
        return mins
            .checked_mul(60_000)?
            .checked_add(secs.checked_mul(1000)?)?
            .checked_add(tenth * 100);
    }
    if !(1..=6).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", b / GB)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", b / MB)
    } else if bytes >= 1024 {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn sanitize_recording_stem(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.len() > 120
        || raw == "."
        || raw == ".."
        || raw.contains("..")
        || raw.starts_with('.')
        || raw.ends_with(['.', ' '])
    {
        return None;
    }
    if raw.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return None;
    }
    let mut trimmed = raw;
    for ext in [".apng", ".png", ".webp", ".gif", ".mp4"] {
        let Some(at) = trimmed.len().checked_sub(ext.len()) else {
            continue;
        };
        if trimmed
            .get(at..)
            .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        {
            trimmed = &trimmed[..at];
            break;
        }
    }
    if trimmed.is_empty() || trimmed.starts_with('.') || trimmed.ends_with(['.', ' ']) {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let stem_part = upper
        .split('.')
        .next()
        .unwrap_or(&upper)
        .trim_end_matches(' ');
    if matches!(
        stem_part,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
            | "COM¹"
            | "COM²"
            | "COM³"
            | "LPT¹"
            | "LPT²"
            | "LPT³"
    ) {
        return None;
    }
    Some(trimmed.to_owned())
}
