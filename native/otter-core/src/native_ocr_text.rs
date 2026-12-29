//! Pure preprocessing, tiling, CJK spacing normalization, and attachment JSON projection for built-in Windows OCR.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};
use serde_json::Value;

pub const DEFAULT_MAX_DIM: u32 = 2600;
const TINY_MAX_EDGE: u32 = 160;
const TINY_MIN_EDGE: u32 = 64;
const TINY_PAD: u32 = 16;
const MAX_BLOCKS: usize = 128;
const MAX_WORDS_PER_BLOCK: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct WordBox {
    pub byte_start: usize,
    pub byte_end: usize,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineBox {
    pub text: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub words: Vec<WordBox>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrDocument {
    pub source_width: u32,
    pub source_height: u32,
    pub full_text: String,
    pub lines: Vec<LineBox>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BandStep {
    pub src_top: u32,
    pub src_height: u32,
    pub dst_width: u32,
    pub dst_height: u32,
    pub pad: u32,
}

/// True for CJK ideographs, kana, hangul, and CJK/fullwidth punctuation that do not take inter-character spaces.
pub fn is_cjk_like(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2E80..=0x2EFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFFEF
    )
}

/// Join WinRT `OcrWord` tokens cleanly and return the joined text along with `(byte_start, byte_end)`
/// spans corresponding to each input word index (`None` for trimmed-empty words).
pub fn join_line_words_with_spans(words: &[&str]) -> (String, Vec<Option<(usize, usize)>>) {
    let mut out = String::new();
    let mut spans = Vec::with_capacity(words.len());
    let mut prev_last: Option<char> = None;
    for raw in words {
        let word = raw.trim();
        if word.is_empty() {
            spans.push(None);
            continue;
        }
        let first = word.chars().next().expect("non-empty word");
        if let Some(prev) = prev_last {
            if !(is_cjk_like(prev) || is_cjk_like(first)) {
                out.push(' ');
            }
        }
        let start = out.len();
        out.push_str(word);
        spans.push(Some((start, out.len())));
        prev_last = word.chars().last();
    }
    (out, spans)
}

/// Join WinRT `OcrWord` tokens cleanly: remove artificial spaces between CJK characters while keeping Latin word spacing.
pub fn join_line_words(words: &[&str]) -> String {
    join_line_words_with_spans(words).0
}

/// Plan bounded horizontal recognition steps respecting `max_dim`, upscaling tiny UI snippets for better accuracy.
pub fn plan_steps(width: u32, height: u32, pixels: &[u8], max_dim: u32) -> Option<Vec<BandStep>> {
    if width == 0 || height == 0 || checked_image_bytes(width, height) != Some(pixels.len()) {
        return None;
    }
    let ceiling = max_dim.clamp(256, DEFAULT_MAX_DIM);
    let upscale = width.max(height) < TINY_MAX_EDGE || width.min(height) < TINY_MIN_EDGE;
    if upscale && width.max(height).saturating_mul(2) <= ceiling - TINY_PAD * 2 {
        let pad = TINY_PAD;
        return Some(vec![BandStep {
            src_top: 0,
            src_height: height,
            dst_width: width * 2,
            dst_height: height * 2,
            pad,
        }]);
    }
    let dst_w = width.min(ceiling).max(1);
    let scale_h = |h: u32| -> u32 {
        if width <= ceiling {
            h.min(ceiling).max(1)
        } else {
            ((u64::from(h) * u64::from(dst_w) + u64::from(width) / 2) / u64::from(width))
                .clamp(1, u64::from(ceiling)) as u32
        }
    };
    if scale_h(height) <= ceiling && height <= ceiling {
        return Some(vec![BandStep {
            src_top: 0,
            src_height: height,
            dst_width: dst_w,
            dst_height: scale_h(height),
            pad: 0,
        }]);
    }
    let mut bands = Vec::new();
    let max_src_h = if width <= ceiling {
        ceiling
    } else {
        ((u64::from(ceiling) * u64::from(width)) / u64::from(dst_w)).max(256) as u32
    };
    let mut top = 0u32;
    while top < height {
        let rem = height - top;
        let h = if rem <= max_src_h {
            rem
        } else {
            choose_quiet_cut(width, pixels, top, max_src_h)
        };
        bands.push(BandStep {
            src_top: top,
            src_height: h,
            dst_width: dst_w,
            dst_height: scale_h(h),
            pad: 0,
        });
        top += h;
    }
    Some(bands)
}

/// Pick the lowest-contrast row inside the bottom 128px search window of a band so tall screenshots split between text lines.
fn choose_quiet_cut(width: u32, pixels: &[u8], top: u32, max_h: u32) -> u32 {
    let min_cut = max_h.saturating_sub(128).max(max_h / 2);
    let stride = width as usize * 4;
    let step = (width as usize / 128).max(1);
    let mut best_h = max_h;
    let mut best_cost = u32::MAX;
    for h in min_cut..=max_h {
        let y = (top + h - 1) as usize;
        let row = &pixels[y * stride..(y + 1) * stride];
        let mut cost = 0u32;
        let mut prev = &row[..3];
        for x in (step..width as usize).step_by(step) {
            let cur = &row[x * 4..x * 4 + 3];
            let diff = cur[0]
                .abs_diff(prev[0])
                .max(cur[1].abs_diff(prev[1]))
                .max(cur[2].abs_diff(prev[2]));
            if diff >= 12 {
                cost = cost.saturating_add(1);
            }
            prev = cur;
        }
        if cost < best_cost || (cost == best_cost && h > best_h) {
            best_cost = cost;
            best_h = h;
        }
    }
    best_h
}

/// Materialize one band into opaque straight-BGRA8 bytes (composited over border bg) within the shared pixel budget.
pub fn materialize_band(
    src_w: u32,
    src_h: u32,
    pixels: &[u8],
    step: BandStep,
) -> Option<(u32, u32, Pixels)> {
    if checked_image_bytes(src_w, src_h) != Some(pixels.len())
        || step.src_height == 0
        || step.src_top.checked_add(step.src_height)? > src_h
    {
        return None;
    }
    let out_w = step.dst_width.checked_add(step.pad.checked_mul(2)?)?;
    let out_h = step.dst_height.checked_add(step.pad.checked_mul(2)?)?;
    let len = checked_image_bytes(out_w, out_h)?;
    let lease = pixels::reserve(len)?;
    let bg = border_bg(src_w, step.src_top, step.src_height, pixels);
    let mut out = Vec::with_capacity(len);
    out.resize(len, 255);
    for px in out.chunks_exact_mut(4) {
        px[..3].copy_from_slice(&bg);
    }
    let ss = src_w as usize * 4;
    let ds = out_w as usize * 4;
    for dy in 0..step.dst_height {
        let sy = step.src_top
            + ((u64::from(dy) * u64::from(step.src_height)) / u64::from(step.dst_height))
                .min(u64::from(step.src_height - 1)) as u32;
        let src_row = &pixels[sy as usize * ss..(sy as usize + 1) * ss];
        let dst_off = (step.pad + dy) as usize * ds + step.pad as usize * 4;
        for dx in 0..step.dst_width {
            let sx = ((u64::from(dx) * u64::from(src_w)) / u64::from(step.dst_width))
                .min(u64::from(src_w - 1)) as usize;
            let s = &src_row[sx * 4..sx * 4 + 4];
            let d = &mut out[dst_off + dx as usize * 4..dst_off + dx as usize * 4 + 4];
            let rgb = composite_over(s, bg);
            d[..3].copy_from_slice(&rgb);
            d[3] = 255;
        }
    }
    Some((out_w, out_h, Pixels::from_reserved(out, lease)))
}

/// Map a bounding rectangle returned in band pixel space back to clamped original source image coordinates.
pub fn map_rect_to_source(
    rect: [f64; 4],
    step: BandStep,
    src_w: u32,
    src_h: u32,
) -> Option<[f64; 4]> {
    let [x, y, w, h] = rect;
    if !rect.iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let pad = f64::from(step.pad);
    let sx = f64::from(src_w) / f64::from(step.dst_width);
    let sy = f64::from(step.src_height) / f64::from(step.dst_height);
    let left = ((x - pad).max(0.0) * sx).clamp(0.0, f64::from(src_w));
    let top = (f64::from(step.src_top) + (y - pad).max(0.0) * sy).clamp(0.0, f64::from(src_h));
    let right = ((x + w - pad).max(0.0) * sx).clamp(left, f64::from(src_w));
    let bottom =
        (f64::from(step.src_top) + (y + h - pad).max(0.0) * sy).clamp(top, f64::from(src_h));
    let (rw, rh) = (right - left, bottom - top);
    (rw > 0.0 && rh > 0.0).then_some([left, top, rw, rh])
}

/// Serialize `OcrDocument` into the bounded `neuro.official/ocr.result.v1` JSON schema consumed by
/// sensitive-info scanning and `Alt`-drag redaction line snapping.
pub fn to_attachment_payload(doc: &OcrDocument) -> Value {
    let mut incomplete_words = false;
    let blocks: Vec<Value> = doc
        .lines
        .iter()
        .take(MAX_BLOCKS)
        .filter(|l| !l.text.trim().is_empty() && l.width > 0.0 && l.height > 0.0)
        .map(|l| {
            let mut obj = crate::json_obj_lit! {
                "text" => l.text.as_str(),
                "left" => l.left,
                "top" => l.top,
                "width" => l.width,
                "height" => l.height,
                "textColor" => "#ffffff",
                "backgroundColor" => "#111111",
            };
            if !l.words.is_empty() {
                let words: Vec<Value> = l
                    .words
                    .iter()
                    .take(MAX_WORDS_PER_BLOCK)
                    .filter(|w| w.width > 0.0 && w.height > 0.0 && w.byte_end > w.byte_start)
                    .map(|w| {
                        crate::json_obj_lit! {
                            "s" => w.byte_start,
                            "e" => w.byte_end,
                            "l" => w.left,
                            "t" => w.top,
                            "w" => w.width,
                            "h" => w.height,
                        }
                    })
                    .collect();
                incomplete_words |= words.len() != l.words.len();
                if !words.is_empty() {
                    if let Value::Object(map) = &mut obj {
                        map.insert("words".into(), Value::Array(words));
                    }
                }
            }
            obj
        })
        .collect();
    crate::json_obj_lit! {
        "fullText" => doc.full_text.as_str(),
        "sourceWidth" => doc.source_width,
        "sourceHeight" => doc.source_height,
        "incomplete" => incomplete_words || blocks.len() != doc.lines.len() || !doc.full_text.lines().eq(doc.lines.iter().map(|l| l.text.as_str())),
        "textBlocks" => blocks,
        "visible" => true,
    }
}

fn composite_over(px: &[u8], bg: [u8; 3]) -> [u8; 3] {
    match px[3] {
        255 => [px[0], px[1], px[2]],
        0 => bg,
        a => {
            let inv = u16::from(255 - a);
            std::array::from_fn(|i| {
                px[i].saturating_add(((u16::from(bg[i]) * inv + 127) / 255) as u8)
            })
        }
    }
}

fn border_bg(w: u32, top: u32, height: u32, pixels: &[u8]) -> [u8; 3] {
    let s = w as usize * 4;
    let first = &pixels[top as usize * s..(top as usize + 1) * s];
    let last_y = (top + height - 1) as usize;
    let last = &pixels[last_y * s..(last_y + 1) * s];
    let (mut sum, mut count) = ([0u64; 3], 0u64);
    for px in first
        .chunks_exact(4)
        .step_by(4)
        .chain(last.chunks_exact(4).step_by(4))
        .filter(|px| px[3] == 255)
    {
        for c in 0..3 {
            sum[c] += u64::from(px[c]);
        }
        count += 1;
    }
    if count == 0 {
        [255, 255, 255]
    } else {
        std::array::from_fn(|c| (sum[c] / count) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_line_words_normalizes_cjk_spacing_while_preserving_latin_words() {
        assert_eq!(join_line_words(&["你", "好", "世", "界"]), "你好世界");
        assert_eq!(
            join_line_words(&["截", "图", "Otter", "0.3.8", "版", "本"]),
            "截图Otter 0.3.8版本"
        );
        assert_eq!(
            join_line_words(&["ERR_502", "upstream", "timeout"]),
            "ERR_502 upstream timeout"
        );
        assert_eq!(join_line_words(&["  ", ""]), "");
    }

    #[test]
    fn plan_upscales_tiny_snippets_and_inverts_coordinates_cleanly() {
        let pixels = vec![240u8; 80 * 30 * 4];
        let steps = plan_steps(80, 30, &pixels, 2600).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].dst_width, 160);
        assert_eq!(steps[0].dst_height, 60);
        assert_eq!(steps[0].pad, TINY_PAD);
        let mapped = map_rect_to_source([36.0, 26.0, 40.0, 20.0], steps[0], 80, 30).unwrap();
        assert_eq!(mapped, [10.0, 5.0, 20.0, 10.0]);
    }

    #[test]
    fn plan_splits_tall_and_wide_images_within_max_dimension() {
        for (w, h, min_steps) in [
            (1600u32, 4000u32, 3usize),
            (3200, 5000, 2),
            (40, 6000, 4),
            (3000, 40, 1),
        ] {
            let pixels = vec![255u8; (w * h * 4) as usize];
            let steps = plan_steps(w, h, &pixels, 1600).unwrap();
            assert!(steps.len() >= min_steps, "{w}x{h} => {:?}", steps);
            let covered: u32 = steps.iter().map(|s| s.src_height).sum();
            assert_eq!(covered, h);
            for s in &steps {
                assert!(s.dst_width <= 1600 && s.dst_height <= 1600);
                assert!((s.dst_width * s.src_height).abs_diff(s.dst_height * w) <= w / 2);
            }
        }
    }

    #[test]
    fn attachment_payload_respects_schema_and_block_limit() {
        let doc = OcrDocument {
            source_width: 400,
            source_height: 200,
            full_text: "Bearer sk-123456".into(),
            lines: vec![LineBox {
                text: "Bearer sk-123456".into(),
                left: 12.0,
                top: 24.0,
                width: 180.0,
                height: 22.0,
                words: vec![WordBox {
                    byte_start: 7,
                    byte_end: 16,
                    left: 88.0,
                    top: 24.0,
                    width: 104.0,
                    height: 22.0,
                }],
            }],
        };
        let payload = to_attachment_payload(&doc);
        assert_eq!(payload["fullText"], "Bearer sk-123456");
        assert_eq!(payload["sourceWidth"], 400);
        assert_eq!(payload["textBlocks"][0]["left"], 12.0);
        assert_eq!(payload["textBlocks"][0]["words"][0]["s"], 7);
        assert_eq!(payload["incomplete"], false);
        let mut doc = doc;
        let word = doc.lines[0].words[0].clone();
        doc.lines[0].words.resize(MAX_WORDS_PER_BLOCK + 1, word);
        assert_eq!(to_attachment_payload(&doc)["incomplete"], true);
    }
}
