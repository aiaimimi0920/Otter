//! Declarative in-place OCR overlay Surface scene builder for built-in Windows OCR.
//! Matches Loom's `neuro.official/ocr` overlay geometry, per-block sampled colors, WCAG contrast,
//! and responsive `cqh`/`cqw` typography so standalone pins render selectable text right over the image.
use crate::{
    native_ocr_text::{LineBox, OcrDocument},
    viewport::checked_image_bytes,
};
use serde_json::Value;

const MAX_BLOCKS: usize = 128;
const MAX_BLOCK_TEXT_BYTES: usize = 1024;
const MAX_SCENE_BYTES: usize = 200 * 1024;
const HEIGHT_RATIO: f32 = 0.74;
const WIDTH_SAFETY_RATIO: f32 = 0.94;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rgb {
    r: u8,
    g: u8,
    b: u8,
}

impl Rgb {
    const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

fn luminance(c: Rgb) -> f64 {
    let lin = |ch: u8| {
        let v = f64::from(ch) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let la = luminance(a);
    let lb = luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Preserve sampled text color when WCAG AA readable against `fill`, else pick high-contrast neutral.
fn readable_text_color(fg: Rgb, fill: Rgb) -> Rgb {
    if contrast_ratio(fg, fill) >= 4.5 {
        return fg;
    }
    let light = Rgb::new(248, 250, 252);
    let dark = Rgb::new(6, 8, 13);
    if contrast_ratio(light, fill) >= contrast_ratio(dark, fill) {
        light
    } else {
        dark
    }
}

fn pixel_rgb(bgra: &[u8], width: u32, x: u32, y: u32) -> Option<Rgb> {
    let off = (y as usize * width as usize + x as usize) * 4;
    let px = bgra.get(off..off + 4)?;
    let a = px[3];
    if a == 0 {
        return None;
    }
    if a == 255 {
        return Some(Rgb::new(px[2], px[1], px[0]));
    }
    let unpremul = |c: u8| ((u16::from(c) * 255 + u16::from(a) / 2) / u16::from(a)).min(255) as u8;
    Some(Rgb::new(unpremul(px[2]), unpremul(px[1]), unpremul(px[0])))
}

/// Sample local background color along the box perimeter and foreground color from contrasting interior pixels.
pub fn sample_block_colors(
    width: u32,
    height: u32,
    bgra: &[u8],
    line: &LineBox,
) -> (String, String) {
    let (bg, fg) = sample_rect_colors(
        width,
        height,
        bgra,
        [line.left, line.top, line.width, line.height],
    );
    // Contrast correction is a Surface readability policy, not a recoloring
    // operation on glyphs the user types into the source screenshot.
    let rgb = |[r, g, b]: [u8; 3]| Rgb::new(r, g, b);
    let hex = |Rgb { r, g, b }| format!("#{r:02x}{g:02x}{b:02x}");
    (hex(rgb(bg)), hex(readable_text_color(rgb(fg), rgb(bg))))
}

/// Sample original paper and ink. Use a readable neutral only when there is no stroke.
pub fn sample_rect_colors(
    width: u32,
    height: u32,
    bgra: &[u8],
    [left, top, w, h]: [f64; 4],
) -> ([u8; 3], [u8; 3]) {
    if width == 0 || height == 0 || checked_image_bytes(width, height) != Some(bgra.len()) {
        return ([17, 24, 39], [248, 250, 252]);
    }
    let x0 = (left.floor().max(0.0) as u32).min(width - 1);
    let y0 = (top.floor().max(0.0) as u32).min(height - 1);
    let x1 = ((left + w).ceil().max(1.0) as u32).min(width) - 1;
    let y1 = ((top + h).ceil().max(1.0) as u32).min(height) - 1;
    let step_x = ((x1.saturating_sub(x0)) / 24).max(1);
    let step_y = ((y1.saturating_sub(y0)) / 8).max(1);
    // Tight line boxes often cut through antialiased strokes at the edge.
    // The median keeps a flat screenshot background from acquiring their tint.
    let mut samples = [Vec::new(), Vec::new(), Vec::new()];
    let mut add = |x: u32, y: u32| {
        if let Some(c) = pixel_rgb(bgra, width, x, y) {
            for (channel, value) in samples.iter_mut().zip([c.r, c.g, c.b]) {
                channel.push(value);
            }
        }
    };
    let top_y = y0.saturating_sub(1);
    let bot_y = (y1 + 1).min(height - 1);
    let mut x = x0;
    while x <= x1 {
        add(x, top_y);
        add(x, bot_y);
        x = x.saturating_add(step_x);
    }
    let left_x = x0.saturating_sub(1);
    let right_x = (x1 + 1).min(width - 1);
    let mut y = y0;
    while y <= y1 {
        add(left_x, y);
        add(right_x, y);
        y = y.saturating_add(step_y);
    }
    let bg = if samples[0].is_empty() {
        Rgb::new(17, 24, 39)
    } else {
        let [r, g, b] = samples.map(|mut channel| {
            let mid = channel.len() / 2;
            *channel.select_nth_unstable(mid).1
        });
        Rgb::new(r, g, b)
    };
    let paper = [bg.r, bg.g, bg.b];
    let rect = crate::translation_block_layout::PixelRect {
        x: x0 as usize,
        y: y0 as usize,
        width: (x1 + 1).saturating_sub(x0) as usize,
        height: (y1 + 1).saturating_sub(y0) as usize,
    };
    let ink = crate::translation_color_fit::ocr::sample(bgra, width as usize, rect, paper)
        .unwrap_or_else(|| {
            let fg = readable_text_color(bg, bg);
            [fg.r, fg.g, fg.b]
        });
    (paper, ink)
}

fn percent(value: f64, maximum: u32) -> String {
    format!(
        "{:.5}%",
        (value / f64::from(maximum.max(1)) * 100.0).clamp(0.0, 100.0)
    )
}

fn char_advance(ch: char) -> f32 {
    if ch.is_whitespace() {
        0.32
    } else if matches!(ch, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}') {
        1.0
    } else if matches!(ch, 'M' | 'W' | 'm' | 'w' | '@' | '%') {
        0.9
    } else if matches!(ch, 'i' | 'l' | 'I' | '1' | 't' | 'f') {
        0.4
    } else if ch.is_ascii_uppercase() {
        0.66
    } else if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
        0.56
    } else if ch == '_' {
        0.58
    } else if ch.is_ascii_punctuation() {
        0.38
    } else {
        0.86
    }
}

fn scene_typography(
    text: &str,
    width: f64,
    height: f64,
    src_w: u32,
    src_h: u32,
) -> (String, String) {
    let max_adv = text
        .lines()
        .map(|l| l.chars().map(char_advance).sum::<f32>())
        .fold(1.0f32, f32::max);
    let h_pct = (height as f32 / src_h.max(1) as f32 * 100.0).clamp(0.001, 100.0);
    let h_bound = (h_pct * HEIGHT_RATIO).clamp(0.001, 100.0);
    let w_bound = (width as f32 / src_w.max(1) as f32 * 100.0 / max_adv * WIDTH_SAFETY_RATIO)
        .clamp(0.001, 100.0);
    (
        format!("min({h_bound:.4}cqh, {w_bound:.4}cqw)"),
        format!("{h_pct:.4}cqh"),
    )
}

fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes.min(value.len());
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

/// Build an `ocr-overlay-root` Surface scene placing selectable text nodes at exact OCR line coordinates.
pub fn build_surface_scene(doc: &OcrDocument, bgra: &[u8]) -> Value {
    let lines = doc
        .lines
        .iter()
        .filter(|l| !l.text.trim().is_empty() && l.width > 0.0 && l.height > 0.0);
    indexed_scene(
        doc.source_width.max(1),
        doc.source_height.max(1),
        lines.enumerate().map(|(i, line)| (i, line, None)),
        Some(bgra),
    )
}

/// Keep the original row IDs when committed replacements leave holes in the selection layer.
pub fn selection_scene<'a>(
    width: u32,
    height: u32,
    lines: impl Iterator<Item = (usize, &'a LineBox)>,
) -> Value {
    selection_scene_with_fonts(width, height, lines.map(|(i, line)| (i, line, None)))
}

/// Host-computed glyph geometry. Never read font metadata from OCR payloads.
pub struct SelectionFont {
    pub family: &'static str,
    pub weight: u16,
    pub em: f64,
    pub line_height: f64,
    pub wrap: bool,
}

pub fn selection_scene_with_fonts<'a>(
    width: u32,
    height: u32,
    lines: impl Iterator<Item = (usize, &'a LineBox, Option<SelectionFont>)>,
) -> Value {
    indexed_scene(width.max(1), height.max(1), lines, None)
}

fn indexed_scene<'a>(
    src_w: u32,
    src_h: u32,
    lines: impl Iterator<Item = (usize, &'a LineBox, Option<SelectionFont>)>,
    bgra: Option<&[u8]>,
) -> Value {
    let mut children = Vec::new();
    let mut used_bytes = 512usize;
    for (index, line, font) in lines.take(MAX_BLOCKS) {
        let text = if font.is_some() {
            line.text.as_str()
        } else {
            line.text.trim()
        };
        // A committed edit can be longer than the OCR evidence. Keep the
        // complete bounded replacement selectable, including the last wrap.
        let max_bytes = if font.is_some() {
            4 * crate::translation_block_layout::MAX_TEXT_CHARS
        } else {
            MAX_BLOCK_TEXT_BYTES
        };
        let text = truncate_utf8(text, max_bytes);
        let (bg, fg) = bgra.map_or_else(
            || ("transparent".into(), "transparent".into()),
            |pixels| sample_block_colors(src_w, src_h, pixels, line),
        );
        let (font_size, line_height) =
            scene_typography(text, line.width, line.height, src_w, src_h);
        let mut node = crate::json_obj_lit! {
            "id" => format!("ocr-block-{index}"),
            "type" => "stack",
            "layout" => crate::json_obj_lit! {
                "position" => "absolute",
                "left" => percent(line.left, src_w),
                "top" => percent(line.top, src_h),
                "width" => percent(line.width, src_w),
                "height" => percent(line.height, src_h),
            },
            "style" => crate::json_obj_lit! {
                "background" => bg,
            },
            "children" => vec![crate::json_obj_lit! {
                "id" => format!("ocr-text-{index}"),
                "type" => "text",
                "props" => crate::json_obj_lit! {
                    "text" => text,
                    "selectable" => true,
                },
                "layout" => crate::json_obj_lit! {
                    "width" => "100%",
                    "height" => "100%",
                },
                "style" => crate::json_obj_lit! {
                    "color" => fg,
                    "fontSize" => font_size,
                    "lineHeight" => line_height,
                    "whiteSpace" => "nowrap",
                },
            }],
        };
        if let Some(font) = font {
            // Preserve the actual horizontal advances across reflow, including
            // typed spaces. The generic safety inset would lose the last glyphs.
            let style = &mut node["children"][0]["style"];
            let em_pct = (font.em * 100. / f64::from(src_w)).clamp(0.000001, 1000.);
            style["fontSize"] = format!("{em_pct:.6}cqw").into();
            style["fontFamily"] = font.family.into();
            style["fontWeight"] = font.weight.into();
            let pitch = (font.line_height * 100. / f64::from(src_h)).clamp(0.000001, 100.);
            style["lineHeight"] = format!("{pitch:.6}cqh").into();
            // Even a single visible row can be the clipped start of a paragraph.
            style["whiteSpace"] = if font.wrap { "pre-wrap" } else { "pre" }.into();
        }
        let approx = serde_json::to_vec(&node).map_or(usize::MAX, |b| b.len());
        if used_bytes.saturating_add(approx) > MAX_SCENE_BYTES {
            break;
        }
        used_bytes += approx;
        children.push(node);
    }
    crate::json_obj_lit! {
        "id" => "ocr-overlay-root",
        "type" => "stack",
        "props" => crate::json_obj_lit! { "visible" => true },
        "layout" => crate::json_obj_lit! {
            "position" => "relative",
            "width" => "100%",
            "height" => "100%",
            "overflowX" => "hidden",
            "overflowY" => "hidden",
        },
        "children" => children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_scene_samples_background_enforces_contrast_and_positions_blocks() {
        // 100x50 dark blue background (#141824 -> BGRA 0x24, 0x18, 0x14, 0xFF) with white stroke inside box
        let mut bgra = vec![0u8; 100 * 50 * 4];
        for px in bgra.chunks_exact_mut(4) {
            px.copy_from_slice(&[0x24, 0x18, 0x14, 0xFF]);
        }
        for y in 18..24 {
            for x in 20..60 {
                let off = (y * 100 + x) * 4;
                bgra[off..off + 4].copy_from_slice(&[0xF0, 0xF5, 0xFA, 0xFF]);
            }
        }
        let doc = OcrDocument {
            source_width: 100,
            source_height: 50,
            full_text: "Hello 世界".into(),
            lines: vec![LineBox {
                text: "Hello 世界".into(),
                left: 10.0,
                top: 15.0,
                width: 60.0,
                height: 20.0,
                words: Vec::new(),
            }],
        };
        let scene = build_surface_scene(&doc, &bgra);
        assert_eq!(scene["id"], "ocr-overlay-root");
        assert_eq!(scene["props"]["visible"], true);
        let block = &scene["children"][0];
        assert_eq!(block["id"], "ocr-block-0");
        assert_eq!(block["layout"]["left"], "10.00000%");
        assert_eq!(block["layout"]["top"], "30.00000%");
        assert_eq!(block["layout"]["width"], "60.00000%");
        assert_eq!(block["layout"]["height"], "40.00000%");
        assert_eq!(block["style"]["background"], "#141824");
        assert!(block["style"].get("borderColor").is_none());
        assert!(block["style"].get("borderWidth").is_none());
        let text = &block["children"][0];
        assert_eq!(text["props"]["text"], "Hello 世界");
        assert_eq!(text["props"]["selectable"], true);
        assert_eq!(text["style"]["color"], "#faf5f0");
        assert!(text["style"]["fontSize"]
            .as_str()
            .unwrap()
            .starts_with("min("));
    }

    #[test]
    fn low_contrast_foreground_falls_back_to_accessible_neutral() {
        let mut bgra = vec![0u8; 40 * 20 * 4]; // uniform opaque dark gray (#303030)
        for px in bgra.chunks_exact_mut(4) {
            px.copy_from_slice(&[0x30, 0x30, 0x30, 0xFF]);
        }
        let (bg, fg) = sample_block_colors(
            40,
            20,
            &bgra,
            &LineBox {
                text: "Test".into(),
                left: 4.0,
                top: 4.0,
                width: 30.0,
                height: 12.0,
                words: Vec::new(),
            },
        );
        assert_eq!(bg, "#303030");
        assert_eq!(fg, "#f8fafc");
    }
}
