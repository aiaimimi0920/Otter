//! Reconcile English word boundaries and Chinese coverage in source coordinates.
//! Keep unrelated OCR consumers (capture history, redaction, etc.) single-pass.
use super::*;

#[cfg(test)]
#[path = "native_ocr_mixed_tests.rs"]
mod tests;

pub fn recognize_mixed(
    width: u32,
    height: u32,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<OcrDocument, NativeOcrError> {
    recognize_impl(width, height, pixels, prefer_zh, cancel, true)
}

fn bounded(doc: &OcrDocument) -> bool {
    doc.lines.len() <= 128
        && doc.full_text.len() <= 128 * 1024
        && doc
            .lines
            .iter()
            .all(|l| !l.words.is_empty() && l.words.len() <= 256)
        && (if doc.lines.is_empty() {
            doc.full_text.is_empty()
        } else {
            doc.full_text
                .split('\n')
                .eq(doc.lines.iter().map(|l| l.text.as_str()))
        })
}

pub(super) fn supplement(
    doc: &mut OcrDocument,
    primary: &OcrEngine,
    cancel: &AtomicBool,
    scan: impl FnOnce(&OcrEngine) -> Result<OcrDocument, NativeOcrError>,
) -> Result<(), NativeOcrError> {
    // One optional, serial pass, never a second tiled scan. The actual profile
    // language need not match the UI preference. Do not displace other languages.
    if doc.source_width.max(doc.source_height) > DEFAULT_MAX_DIM || !bounded(doc) {
        return Ok(());
    }
    let Ok(tag) = primary.RecognizerLanguage().and_then(|l| l.LanguageTag()) else {
        return Ok(());
    };
    let zh = match tag.to_string_lossy().to_ascii_lowercase().split('-').next() {
        Some("en") => false,
        Some("zh") if doc.full_text.bytes().any(|c| c.is_ascii_alphabetic()) => true,
        _ => return Ok(()),
    };
    let target = if zh { "en" } else { "zh" };
    let mut tags = available_languages();
    tags.retain(|s| {
        s.split('-')
            .next()
            .is_some_and(|p| p.eq_ignore_ascii_case(target))
    });
    tags.sort_by_key(|s| {
        !s.eq_ignore_ascii_case("en-US")
            && !s.eq_ignore_ascii_case("zh-CN")
            && !s.to_ascii_lowercase().starts_with("zh-hans")
    });
    let Some(engine) = tags.iter().find_map(|s| {
        let lang = Language::CreateLanguage(&HSTRING::from(s)).ok()?;
        OcrEngine::TryCreateFromLanguage(&lang).ok()
    }) else {
        return Ok(());
    };
    if cancel.load(Ordering::Acquire) {
        return Err(NativeOcrError::Cancelled);
    }
    match scan(&engine) {
        Err(NativeOcrError::Cancelled) => return Err(NativeOcrError::Cancelled),
        Ok(other) if bounded(&other) => merge(doc, other, zh),
        _ => {} // An unavailable or incomplete supplemental scan cannot invalidate primary text.
    }
    if cancel.load(Ordering::Acquire) {
        return Err(NativeOcrError::Cancelled);
    }
    Ok(())
}

fn same_row(a: &LineBox, b: &LineBox) -> bool {
    (a.top + a.height).min(b.top + b.height) - a.top.max(b.top) >= a.height.min(b.height) * 0.6
}

fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

fn word<'a>(line: &'a LineBox, w: &WordBox) -> &'a str {
    &line.text[w.byte_start..w.byte_end]
}

// If both recognizers agree on the Latin glyphs, use English segmentation
// (e.g. “Otter”, not “Otte r”). Never splice by byte offset across transcripts.
fn reconcile(zh: &LineBox, en: &LineBox) -> Option<LineBox> {
    let mut tokens = Vec::new();
    let mut english = en.words.iter().peekable();
    let mut chinese = zh.words.iter().peekable();
    while let Some(w) = chinese.next() {
        let text = word(zh, w);
        if text.chars().any(han) {
            tokens.push((text, w));
            continue;
        }
        let mut run = text.to_owned();
        let mut right = w.left + w.width;
        while let Some(next) = chinese.next_if(|n| !word(zh, n).chars().any(han)) {
            run.push_str(word(zh, next));
            right = next.left + next.width;
        }
        let first = english.peek()?;
        let tolerance = zh.height.min(en.height) * 0.5;
        if (first.left - w.left).abs() > tolerance {
            return None;
        }
        let mut latin = String::new();
        let mut end = first.left;
        while let Some(e) = english.next_if(|e| e.left + e.width * 0.5 < right) {
            let part = word(en, e);
            latin.push_str(part);
            tokens.push((part, e));
            end = e.left + e.width;
        }
        if run != latin || (end - right).abs() > tolerance {
            return None;
        }
    }
    if english.next().is_some() || tokens.len() > 256 {
        return None;
    }
    let (text, spans) = join_line_words_with_spans(&tokens.iter().map(|t| t.0).collect::<Vec<_>>());
    let words = tokens
        .into_iter()
        .zip(spans)
        .map(|((_, w), span)| {
            let (byte_start, byte_end) = span?;
            Some(WordBox {
                byte_start,
                byte_end,
                ..w.clone()
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let left = zh.left.min(en.left);
    let top = zh.top.min(en.top);
    Some(LineBox {
        text,
        words,
        left,
        top,
        width: (zh.left + zh.width).max(en.left + en.width) - left,
        height: (zh.top + zh.height).max(en.top + en.height) - top,
    })
}

fn merge(doc: &mut OcrDocument, other: OcrDocument, primary_zh: bool) {
    for candidate in other.lines {
        // A single isolated Han-like glyph often comes from an operator or icon.
        let has_han = candidate
            .text
            .split(|c| !han(c))
            .any(|s| s.chars().nth(1).is_some());
        if !primary_zh && !has_han {
            continue;
        }
        let mut matched = doc.lines.iter().enumerate().filter(|(_, l)| {
            same_row(l, &candidate)
                && l.left < candidate.left + candidate.width
                && candidate.left < l.left + l.width
        });
        if let Some((index, old)) = matched.next() {
            if matched.next().is_some() {
                continue;
            }
            let (zh, en) = if primary_zh {
                (old, &candidate)
            } else {
                (&candidate, old)
            };
            if let Some(line) = reconcile(zh, en) {
                doc.lines[index] = line;
            }
        } else if !primary_zh && doc.lines.len() < 128 {
            let at = doc
                .lines
                .iter()
                .position(|l| {
                    if same_row(l, &candidate) {
                        l.left > candidate.left
                    } else {
                        l.top > candidate.top
                    }
                })
                .unwrap_or(doc.lines.len());
            doc.lines.insert(at, candidate);
        }
    }
    doc.full_text = doc
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
}
