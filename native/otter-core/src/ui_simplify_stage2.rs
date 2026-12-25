//! Stage 2 of container-aware UI simplification:
//! Dual-signal hybrid foreground extraction combining OCR word/line boxes with
//! connected-component non-text UI control detection (avatars, buttons/pills, icons).
use super::{ink, InpaintError, OcrWordBox, PlaceholderKind, MAX_PLACEHOLDERS};
use crate::translation_block_layout::PixelRect;
use crate::translation_color_fit::Rgb;

#[derive(Clone, Debug)]
pub(crate) struct RawElement {
    pub rect: PixelRect,
    pub kind: PlaceholderKind,
    pub dominant_rgb: Option<Rgb>,
}

/// Extract hybrid OCR text bars and non-text UI controls inside `region` (global coordinates).
pub(crate) fn extract_elements(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
    ocr_words: &[OcrWordBox],
    granularity: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<RawElement>, Vec<PixelRect>), InpaintError> {
    let mut words = ink::word_boxes(source, size.0, region, divider_mask, cancelled)?;
    let limit = words.len() + MAX_PLACEHOLDERS * 4;
    words.extend(
        ocr_words
            .iter()
            .filter(|word| intersect(word.rect, region).is_some())
            .take(MAX_PLACEHOLDERS * 4 + 1),
    );
    if words.len() > limit {
        return Err(InpaintError::Budget);
    }
    let mut fg = super::containers::foreground(source, size.0, region, divider_mask, cancelled)?;
    let (mut controls, mut clear) = super::shapes::take_icons(
        source,
        size.0,
        region,
        divider_mask,
        &mut fg,
        &mut words,
        cancelled,
    )?;
    // Resolve labels inside controls before the coarse pass can join initials to
    // adjacent account names or merge button labels into surrounding copy.
    let mut elements = cluster_ocr_words(region, &words, granularity.min(2));
    if elements.len() > MAX_PLACEHOLDERS {
        return Err(InpaintError::Budget);
    }

    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    controls.extend(extract_components(
        source, size, region, fg, &elements, cancelled,
    )?);
    if controls.len() > MAX_PLACEHOLDERS {
        return Err(InpaintError::Budget);
    }

    let absorbed = |rect| {
        controls.iter().any(|c| {
            matches!(
                c.kind,
                PlaceholderKind::RoundedPill | PlaceholderKind::Circle
            ) && encloses(c.rect, rect)
        })
    };
    if granularity == 3 {
        words.retain(|word| !absorbed(word.rect));
        elements = cluster_ocr_words(region, &words, granularity);
    }
    elements.retain(|el| !absorbed(el.rect));
    // Interior accents (e.g. a coloured icon on a badge) belong to the face.
    elements.extend(
        controls
            .iter()
            .filter(|c| {
                !controls.iter().any(|outer| {
                    matches!(
                        outer.kind,
                        PlaceholderKind::RoundedPill | PlaceholderKind::Circle
                    ) && outer.rect != c.rect
                        && encloses(outer.rect, c.rect)
                })
            })
            .cloned(),
    );
    super::keycaps::group(
        &mut elements,
        source,
        size.0,
        region,
        divider_mask,
        cancelled,
    )?;
    // Record coherent ink before headings can swallow adjacent links. This
    // boundary is geometric even if the user later chooses a fixed palette.
    for i in 0..elements.len() {
        let el = &mut elements[i];
        if matches!(
            el.kind,
            PlaceholderKind::TitleBar | PlaceholderKind::BodyBar
        ) {
            let bg = super::stage1::sample_local_container_bg(
                source,
                size,
                region,
                divider_mask,
                el.rect,
            );
            if let Some(link) = super::tones::trailing_link(source, size.0, el, bg) {
                if elements.len() >= MAX_PLACEHOLDERS {
                    return Err(InpaintError::Budget);
                }
                elements.push(link);
            } else {
                el.dominant_rgb = super::tones::accent(source, size.0, el.rect, bg);
            }
        }
    }
    if granularity >= 2 {
        join_text_runs(&mut elements, source, size.0, region, divider_mask);
    }
    super::fragments::resolve(
        &mut elements,
        &mut clear,
        source,
        size.0,
        region,
        divider_mask,
        cancelled,
    )?;
    if elements.len() + clear.len() > MAX_PLACEHOLDERS {
        return Err(InpaintError::Budget);
    }
    Ok((elements, clear))
}

// Punctuation and mixed scripts can leave word spaces wider than the label
// threshold. Only bridge long copy, never a row of independent short labels.
fn join_text_runs(
    items: &mut Vec<RawElement>,
    source: &[u8],
    stride: usize,
    region: PixelRect,
    rules: &[bool],
) {
    use PlaceholderKind::{BodyBar, RoundedRect, TitleBar};
    items.sort_by_key(|el| el.rect.x);
    let mut i = 0;
    while i < items.len() {
        if !matches!(items[i].kind, TitleBar | BodyBar) {
            i += 1;
            continue;
        }
        let anchor = items[i].rect;
        let mut j = i + 1;
        while j < items.len() {
            let a = items[i].rect;
            let b = items[j].rect;
            let gap = b.x.saturating_sub(a.right());
            if gap > 48 {
                break;
            }
            if b.y >= a.bottom() || a.y >= b.bottom() {
                j += 1;
                continue;
            }
            let h = anchor.height.min(b.height);
            // A one-glyph label and its counter have a tighter space than
            // separate tabs. Do not chain short independent toolbar items.
            let compact = a.width < anchor.height * 2;
            let body = items[i].kind == BodyBar;
            if !matches!(items[j].kind, TitleBar | BodyBar | RoundedRect)
                || (body && (items[j].kind == RoundedRect || anchor.height.abs_diff(b.height) > 4))
                || (compact && (gap > h / 2 || b.width < h * 2 || items[j].kind != TitleBar))
                || (gap > 2
                    && items[j].kind != RoundedRect
                    && !super::tones::same_ink(items[i].dominant_rgb, items[j].dominant_rgb))
                || h < 14
                || h * 3 < anchor.height.max(b.height) * 2
                || (anchor.y + anchor.height / 2).abs_diff(b.y + b.height / 2) > h / 4
                || (items[j].kind == RoundedRect && b.width > h)
            {
                break;
            }
            if gap > (anchor.height * 4 / 5).min(24)
                && !super::fragments::missing_glyph(source, stride, a, b)
            {
                break;
            }
            if body && !super::fragments::continuous_copy(items, a, b) {
                break;
            }
            if gap > 0
                && (a.y.max(b.y)..a.bottom().min(b.bottom())).any(|y| {
                    let start = (y - region.y) * region.width + a.right() - region.x;
                    rules[start..start + gap].contains(&true)
                })
            {
                break;
            }
            items[i].rect = a.union(b);
            items.remove(j);
        }
        i += 1;
    }
}

/// Cluster horizontally adjacent OCR words sharing a baseline, controlled by granularity (1..=3).
fn cluster_ocr_words(
    region: PixelRect,
    ocr_words: &[OcrWordBox],
    granularity: u8,
) -> Vec<RawElement> {
    let mut clipped: Vec<(PixelRect, u32)> = ocr_words
        .iter()
        .filter_map(|w| {
            let r = intersect(w.rect, region)?;
            Some((r, w.text_height.max(r.height as u32)))
        })
        .collect();
    if clipped.is_empty() {
        return Vec::new();
    }
    let mut heights: Vec<u32> = clipped
        .iter()
        .filter(|(r, _)| r.height >= 4)
        .map(|&(_, h)| h)
        .collect();
    if heights.is_empty() {
        return Vec::new();
    }
    heights.sort_unstable();
    let median_h = heights[heights.len() / 2].max(8) as f32;

    clipped.sort_by_key(|(r, _)| (r.y, r.x));
    let gap_limit = match granularity {
        1 => 4,
        3 => 24,
        _ => 8,
    };

    let mut groups: Vec<(PixelRect, u32)> = Vec::new();
    for (mut rect, mut th) in clipped {
        // A recovered word can bridge two separate OCR fragments.
        for j in (0..groups.len()).rev().take(32) {
            let (gr, gth) = groups[j];
            let v_overlap = gr
                .bottom()
                .min(rect.bottom())
                .saturating_sub(gr.y.max(rect.y));
            let min_h = gr.height.min(rect.height).max(1);
            let same_baseline = v_overlap * 2 >= min_h;
            let h_gap = if rect.x >= gr.right() {
                rect.x - gr.right()
            } else if gr.x >= rect.right() {
                gr.x - rect.right()
            } else {
                0
            };
            // Include isolated punctuation only when it belongs to a text line.
            let max_gap = if min_h < 4 || rect.width < 3 || gr.width < 3 {
                12
            } else {
                gap_limit.min(gth.min(th) as usize * 2)
            };
            if same_baseline && h_gap <= max_gap {
                rect = gr.union(rect);
                th = gth.max(th);
                groups.remove(j);
            }
        }
        groups.push((rect, th));
    }

    ink::recover_table_dashes(&mut groups, region);
    groups.retain(|(r, _)| r.width >= 3 && r.height >= 4);
    // In coarse granularity (3), merge vertically tight stacked body lines into block bars.
    if granularity >= 3 {
        groups.sort_by_key(|(r, _)| r.y);
        let mut i = 0;
        while i < groups.len() {
            let mut j = i + 1;
            while j < groups.len() {
                let (a, ah) = groups[i];
                let (b, bh) = groups[j];
                let v_gap = b.y.saturating_sub(a.bottom());
                if v_gap > 10 {
                    break;
                }
                let x_close = a.x.abs_diff(b.x) <= 10;
                if x_close && v_gap <= (ah.min(bh) as usize / 2).max(4) && ah < 22 && bh < 22 {
                    groups[i] = (a.union(b), ah.max(bh));
                    groups.remove(j);
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
    }

    groups
        .into_iter()
        .map(|(rect, th)| {
            let is_title = (th as f32) >= (median_h * 1.28).max(16.) || th >= 22;
            RawElement {
                rect,
                kind: if is_title {
                    PlaceholderKind::TitleBar
                } else {
                    PlaceholderKind::BodyBar
                },
                dominant_rgb: None,
            }
        })
        .collect()
}

fn extract_components(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    fg: Vec<bool>,
    elements: &[RawElement],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<RawElement>, InpaintError> {
    let (w, h) = (region.width, region.height);
    let mut out = Vec::new();
    super::shapes::components(source, size.0, region, fg, true, cancelled, |component| {
        let super::shapes::Component {
            rect: elem_rect,
            count,
            mean,
        } = component;
        let (bw, bh) = (elem_rect.width, elem_rect.height);
        let aspect = bw as f32 / bh as f32;
        if bh > 64 || aspect > 18.0 || aspect < 1.0 / 18.0 || (bw * bh) > (w * h * 65) / 100 {
            return Ok(());
        }
        let fill_ratio = count as f32 / (bw * bh) as f32;
        let sat = mean.into_iter().max().unwrap() - mean.into_iter().min().unwrap();
        let wraps_ocr = elements.iter().any(|el| encloses(elem_rect, el.rect));
        // Do not punch OCR-shaped holes through buttons. Only a whole control
        // may replace its label; individual connected glyphs are not icons.
        if !wraps_ocr
            && elements
                .iter()
                .any(|el| intersect(elem_rect, el.rect).is_some())
        {
            return Ok(());
        }
        let pill_fill = if wraps_ocr { 0.40 } else { 0.65 };
        let kind = if !wraps_ocr
            && (12..=64).contains(&bw)
            && (12..=64).contains(&bh)
            && (0.75..=1.35).contains(&aspect)
            && (0.50..=0.88).contains(&fill_ratio)
        {
            PlaceholderKind::Circle
        } else if bw >= 28
            && bh >= 16
            && bh <= 64
            && fill_ratio >= pill_fill
            && (sat >= 24 || aspect >= 1.5 || wraps_ocr)
        {
            PlaceholderKind::RoundedPill
        } else if (12..=64).contains(&bw)
            && (12..=64).contains(&bh)
            && (0.75..=1.35).contains(&aspect)
            && fill_ratio >= 0.50
        {
            PlaceholderKind::Circle
        } else if bw >= 10 && bw <= 64 && bh >= 10 {
            // Unlike pills and avatars this fallback cannot absorb its label.
            // Never draw a second placeholder over the same glyph cluster.
            if wraps_ocr && elements.iter().any(|el| el.rect == elem_rect) {
                return Ok(());
            }
            PlaceholderKind::RoundedRect
        } else {
            return Ok(());
        };
        if out.len() >= MAX_PLACEHOLDERS {
            return Err(InpaintError::Budget);
        }
        out.push(RawElement {
            rect: elem_rect,
            kind,
            dominant_rgb: Some(mean),
        });
        Ok(())
    })?;
    Ok(out)
}

fn intersect(a: PixelRect, b: PixelRect) -> Option<PixelRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 > x0 && y1 > y0).then(|| PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

fn encloses(outer: PixelRect, inner: PixelRect) -> bool {
    intersect(outer, inner) == Some(inner)
}

#[test]
fn container_medians_resist_periodic_ink_and_do_not_leak_diagonally() {
    let region = PixelRect {
        x: 3,
        y: 2,
        width: 33,
        height: 3,
    };
    let mut image = [13, 20, 25, 255].repeat(40 * 6);
    let mut mask = vec![true; 99];
    for x in 0..32 {
        mask[x] = false;
        let i = (83 + x) * 4;
        if x % 8 != 0 {
            image[i..i + 4].copy_from_slice(&[25, 50, 100, 128]);
        }
    }
    mask[65] = false;
    mask[66..].fill(false);
    let fg = super::containers::foreground(&image, 40, region, &mask, &|| false).unwrap();
    for (i, hit) in fg.into_iter().enumerate() {
        assert_eq!(hit, i < 32 && i % 8 == 0, "index {i}");
    }
}

#[cfg(test)]
#[test]
fn only_promotes_a_dash_at_a_row_and_column_intersection() {
    let region = PixelRect {
        x: 0,
        y: 0,
        width: 240,
        height: 96,
    };
    let word = |x, y, width, height| OcrWordBox {
        rect: PixelRect {
            x,
            y,
            width,
            height,
        },
        text_height: height as u32,
    };
    let words = [
        word(32, 40, 25, 10),
        word(101, 45, 5, 1),
        word(156, 40, 28, 10),
        word(100, 16, 17, 10),
        word(101, 64, 30, 10),
    ];
    for count in [4, 5] {
        let items = cluster_ocr_words(region, &words[..count], 2);
        assert_eq!(
            items
                .iter()
                .filter(|p| p.rect.x == 101 && (p.rect.y..p.rect.bottom()).contains(&45))
                .count(),
            usize::from(count == 5)
        );
    }
}
