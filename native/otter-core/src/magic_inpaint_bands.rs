//! Rectangular repairs from opposing, opaque border samples. The erased
//! area supplies alpha only; no interior ink participates in colour selection.
use super::{pixels, InpaintEngine, InpaintError, InpaintPatch, PixelRect, Pixels};

#[path = "magic_inpaint_paper.rs"]
mod paper;

type Pixel = [u8; 4];

fn contrast(a: Pixel, b: Pixel) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

struct Border<'a> {
    src: &'a [u8],
    origin: usize,
    step: usize,
    across: usize,
    span: usize,
    len: usize,
}

impl Border<'_> {
    fn at(&self, index: usize) -> Pixel {
        self.src[index..index + 4].try_into().unwrap()
    }

    fn sample(&self, k: usize) -> Pixel {
        self.at(self.origin + k * self.step - self.across)
    }

    // The caller checks the padding before any outward reads. Every line
    // must match, not just lines that happen to look like a divider.
    fn agrees(&self) -> bool {
        (0..self.len).all(|k| {
            let i = self.origin + k * self.step;
            let sample = self.sample(k);
            let end = i + self.span * self.across;
            sample[3] == 255
                && [i - 2 * self.across, end, end + self.across]
                    .into_iter()
                    .all(|j| {
                        let p = self.at(j);
                        p[3] == 255 && contrast(sample, p) <= 1
                    })
        })
    }

    // Mixing both axes is safe only for sparse rules on a common paper.
    fn sparse(&self, paper: Pixel) -> Option<usize> {
        let (mut run, mut ink) = (0, 0);
        for k in 0..self.len {
            if contrast(self.sample(k), paper) <= 1 {
                run = 0;
            } else {
                run += 1;
                ink += 1;
                if run > 4 || ink * 3 > self.len {
                    return None;
                }
            }
        }
        Some(ink)
    }

    // Two matching rows can be aligned glyph fragments. Require a third
    // sample on at least one end of each rule, not on unrelated paper pixels.
    fn supported(&self, paper: Pixel) -> bool {
        (0..self.len).all(|k| {
            let sample = self.sample(k);
            let i = self.origin + k * self.step;
            contrast(sample, paper) <= 1
                || [i - 3 * self.across, i + (self.span + 2) * self.across]
                    .into_iter()
                    .any(|j| {
                        let p = self.at(j);
                        p[3] == 255 && contrast(sample, p) <= 1
                    })
        })
    }

    // The first face must be mostly paper. Vote for a candidate; the full
    // check below verifies it independently on all four sides.
    fn paper(&self) -> Pixel {
        let mut candidate = self.sample(0);
        let mut votes = 0;
        for k in 0..self.len {
            let p = self.sample(k);
            if votes == 0 {
                candidate = p;
            }
            if candidate == p {
                votes += 1;
            } else {
                votes -= 1;
            }
        }
        candidate
    }

    fn far(&self, k: usize) -> Pixel {
        self.at(self.origin + self.step * k + self.span * self.across)
    }

    // An entire 1px cell frame may lie immediately outside the selection.
    // Do not drag it in: both rows behind each uniform edge must be paper.
    fn framed(&self, paper: Pixel) -> bool {
        let a = self.sample(0);
        let b = self.far(0);
        a[3] == 255
            && b[3] == 255
            && (0..self.len).all(|k| {
                let i = self.origin + k * self.step;
                let j = i + self.span * self.across;
                self.sample(k) == a
                    && self.far(k) == b
                    && (1..=2).all(|d| {
                        self.at(i - (1 + d) * self.across) == paper
                            && self.at(j + d * self.across) == paper
                    })
            })
    }

    // Require exact paper on >= 2/3 of each 3px strip. At most 1/8 of an
    // inner edge may be stray ink, and every rule needs six matching pixels.
    fn form_rules(&self, paper: Pixel) -> Option<(usize, bool)> {
        let (mut rules, mut run) = (0, 0);
        let mut noise = [0, 0];
        let mut ink = [0, 0];
        for k in 0..self.len {
            let i = self.origin + self.step * k;
            let j = i + self.span * self.across;
            let a = self.sample(k);
            let b = self.far(k);
            for d in 0..3 {
                let pair = [
                    self.at(i - (d + 1) * self.across),
                    self.at(j + d * self.across),
                ];
                for side in 0..2 {
                    if pair[side][3] != 255 {
                        return None;
                    }
                    ink[side] += usize::from(pair[side] != paper);
                }
                if a != paper && b != paper && pair != [a, a] {
                    return None;
                }
            }
            if a != paper && b != paper {
                rules += 1;
                run += 1;
                if run > 4 {
                    return None;
                }
            } else {
                run = 0;
                noise[0] += usize::from(a != paper);
                noise[1] += usize::from(b != paper);
            }
            if ink[0].max(ink[1]) > self.len
                || rules * 4 > self.len
                || noise[0] + noise[1] > self.len / 8
                || (noise[0] != 0 && noise[1] != 0)
            {
                return None;
            }
        }
        Some((rules, noise != [0, 0]))
    }

    fn form_sample(&self, k: usize, paper: Pixel, pattern: Pattern) -> Pixel {
        if matches!(pattern, Pattern::Printed(_)) {
            return self.print_sample(k, paper);
        }
        let p = self.sample(k);
        if p != paper && p == self.far(k) {
            p
        } else {
            paper
        }
    }
}

#[derive(Clone, Copy)]
enum Pattern {
    Rows,
    Columns,
    Grid(Pixel),
    Table(Pixel),
    Glyph(Pixel),
    Form(Pixel),
    Printed(Pixel),
    Cell(Pixel),
}

// Only the opaque Auto shortcut can override a complete profile, and
// only to restore a missing rule from the other direction.
fn form_pattern(
    rows: &Border<'_>,
    columns: &Border<'_>,
    fallback: Option<Pattern>,
) -> Option<Pattern> {
    if fallback.is_none() {
        let paper = rows.at(rows.origin - 2 * rows.across);
        if paper[3] == 255 && rows.framed(paper) && columns.framed(paper) {
            return Some(Pattern::Cell(paper));
        }
    }
    let paper = if rows.len <= columns.len {
        rows.paper()
    } else {
        columns.paper()
    };
    let (h, left_or_right) = rows.form_rules(paper)?;
    let (v, top_or_bottom) = columns.form_rules(paper)?;
    if (left_or_right && top_or_bottom)
        || (matches!(fallback, Some(Pattern::Rows)) && v == 0)
        || (matches!(fallback, Some(Pattern::Columns)) && h == 0)
    {
        return None;
    }
    Some(Pattern::Form(paper))
}

pub(super) struct Plan<'a> {
    rows: Border<'a>,
    columns: Border<'a>,
    rect: PixelRect,
    target: PixelRect,
    pattern: Pattern,
    fallback: Option<Pattern>,
}

impl<'a> Plan<'a> {
    pub(super) fn detect(
        src: &'a [u8],
        width: usize,
        rect: PixelRect,
        target: PixelRect,
        engine: InpaintEngine,
    ) -> Option<Self> {
        let origin = (target.y * width + target.x) * 4;
        let pitch = width * 4;
        let rows = Border {
            src,
            origin,
            step: pitch,
            across: 4,
            span: target.width,
            len: target.height,
        };
        let columns = Border {
            src,
            origin,
            step: 4,
            across: pitch,
            span: target.height,
            len: target.width,
        };
        let dx = (target.x - rect.x).min(rect.right() - target.right());
        let dy = (target.y - rect.y).min(rect.bottom() - target.bottom());
        let row_match = dx >= 2 && rows.agrees();
        let col_match = dy >= 2
            && (!row_match || (engine == InpaintEngine::Auto && dy >= 3))
            && columns.agrees();
        let fallback = if row_match {
            // Preserve row priority for ambiguous fills and explicit engines.
            let grid = || {
                if !col_match {
                    return None;
                }
                let paper = rows.at(origin - pitch - 4);
                if paper[3] != 255 || columns.sparse(paper)? == 0 || !columns.supported(paper) {
                    return None;
                }
                rows.sparse(paper)?;
                Some(Pattern::Grid(paper))
            };
            Some(grid().unwrap_or(Pattern::Rows))
        } else if col_match {
            Some(Pattern::Columns)
        } else {
            None
        };
        let form = if engine == InpaintEngine::Auto
            && dx >= 3
            && dy >= 3
            && target.width.max(target.height) <= 4096
        {
            paper::pattern(&rows, &columns, fallback, row_match && col_match)
        } else {
            None
        };
        Some(Self {
            rows,
            columns,
            rect,
            target,
            pattern: form.or(fallback)?,
            fallback,
        })
    }

    fn row<'b>(&self, out: &'b mut [u8], y: usize) -> &'b mut [u8] {
        let i =
            ((self.target.y + y - self.rect.y) * self.rect.width + self.target.x - self.rect.x) * 4;
        &mut out[i..i + self.target.width * 4]
    }

    pub(super) fn direct(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<InpaintPatch>, InpaintError> {
        for y in 0..self.target.height {
            if y % 64 == 0 && cancelled() {
                return Err(InpaintError::Cancelled);
            }
            let i = self.rows.origin + y * self.rows.step;
            // One branch per eight BGRA pixels. AND stays 255 only if every
            // alpha is opaque; the tail must not cross into the next row.
            let (blocks, tail) = self.rows.src[i..i + self.target.width * 4].as_chunks::<32>();
            if blocks
                .iter()
                .any(|p| p[3] & p[7] & p[11] & p[15] & p[19] & p[23] & p[27] & p[31] != 255)
                || tail.chunks_exact(4).any(|p| p[3] != 255)
            {
                return Ok(None);
            }
        }
        let len = self.rect.width * self.rect.height * 4;
        let lease = pixels::reserve(len).ok_or(InpaintError::Budget)?;
        let mut out = vec![0; len];
        for y in 0..self.target.height {
            if y % 64 == 0 && cancelled() {
                return Err(InpaintError::Cancelled);
            }
            let row = self.row(&mut out, y);
            match self.pattern {
                Pattern::Cell(paper) => row.as_chunks_mut::<4>().0.fill(paper),
                Pattern::Glyph(paper) => row
                    .as_chunks_mut::<4>()
                    .0
                    .fill(self.rows.print_sample(y, paper)),
                Pattern::Form(paper) | Pattern::Printed(paper) => {
                    row.as_chunks_mut::<4>()
                        .0
                        .fill(self.rows.form_sample(y, paper, self.pattern));
                }
                Pattern::Rows | Pattern::Table(_) => {
                    row.as_chunks_mut::<4>().0.fill(self.rows.sample(y))
                }
                Pattern::Columns => {
                    let i = self.columns.origin - self.columns.across;
                    row.copy_from_slice(&self.columns.src[i..i + row.len()]);
                }
                Pattern::Grid(paper) => {
                    let h = self.rows.sample(y);
                    let strength = contrast(h, paper).max(1);
                    for (x, p) in row.chunks_exact_mut(4).enumerate() {
                        let v = self.columns.sample(x);
                        p.copy_from_slice(if contrast(v, paper) > strength {
                            &v
                        } else {
                            &h
                        });
                    }
                }
            }
        }
        if let Pattern::Form(paper) | Pattern::Printed(paper) | Pattern::Table(paper) = self.pattern
        {
            for x in 0..self.target.width {
                let v = self.columns.form_sample(x, paper, self.pattern);
                if v == paper {
                    continue;
                }
                if cancelled() {
                    return Err(InpaintError::Cancelled);
                }
                for y in 0..self.target.height {
                    let p = &mut self.row(&mut out, y).as_chunks_mut::<4>().0[x];
                    if matches!(self.pattern, Pattern::Table(_))
                        || contrast(v, paper) > contrast(*p, paper)
                    {
                        *p = v;
                    }
                }
            }
        }
        Ok(Some(InpaintPatch {
            rect: self.rect,
            pixels: Pixels::from_reserved(out, lease),
            used_fmm: false,
        }))
    }

    pub(super) fn paint_opaque(&self, out: &mut [u8]) {
        // Explicit engines and translucent selections keep legacy axis priority.
        let Some(pattern) = &self.fallback else {
            return;
        };
        for y in 0..self.target.height {
            for (x, p) in self.row(out, y).chunks_exact_mut(4).enumerate() {
                if p[3] == 255 {
                    let sample = match pattern {
                        Pattern::Columns => self.columns.sample(x),
                        _ => self.rows.sample(y),
                    };
                    p.copy_from_slice(&sample);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{composite_patch, inpaint_region, MaskShape};
    use super::*;

    #[test]
    fn neighboring_labels_do_not_erase_form_rules_or_tint_paper() {
        let target = PixelRect {
            x: 18,
            y: 10,
            width: 140,
            height: 36,
        };
        for (case, rows, columns, left_ink, top_ink) in [
            ("underline", true, false, true, false),
            ("column", false, true, false, true),
            ("table", true, true, true, true),
            ("blank field", false, false, true, true),
            ("cell corner", false, false, false, false),
            ("inner frame", false, false, false, false),
        ] {
            for (paper, ink) in [
                ([255, 255, 255, 255], [25, 25, 25, 255]),
                ([45, 34, 23, 255], [240, 230, 220, 255]),
            ] {
                let mut template = Vec::new();
                let mut source = Vec::new();
                for y in 0..60 {
                    for x in 0..180 {
                        let label = (left_ink && x == 17 && y == 18)
                            || (left_ink && (15..17).contains(&x) && (17..25).contains(&y))
                            || (top_ink && (7..9).contains(&y) && (30..60).contains(&x));
                        let frame = match case {
                            "cell corner" => x == 158 || y == 46,
                            "inner frame" => matches!(x, 17 | 158) || matches!(y, 9 | 46),
                            _ => false,
                        };
                        let color = if frame || label || (columns && x == 100) {
                            ink
                        } else if rows && (39..41).contains(&y) {
                            [144, 132, 121, 255]
                        } else {
                            paper
                        };
                        template.extend(color);
                        source.extend(if (18..158).contains(&x) && (10..46).contains(&y) {
                            [50, 70, 230, 255]
                        } else {
                            color
                        });
                    }
                }
                let patch = inpaint_region(
                    &Pixels::from(source.clone()),
                    (180, 60),
                    &MaskShape::Rect(target),
                    InpaintEngine::Auto,
                    || false,
                )
                .unwrap();
                composite_patch(&mut source, 180, &patch);
                let wrong = source
                    .chunks_exact(4)
                    .zip(template.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(wrong, 0, "{case} on {paper:?}");
                assert!(!patch.used_fmm, "{case}");
            }
        }
    }

    #[test]
    fn form_shortcut_rejects_conflicts_and_keeps_the_legacy_fallback() {
        let target = PixelRect {
            x: 3,
            y: 3,
            width: 32,
            height: 26,
        };
        let rect = target.padded(3, (38, 32));
        for case in ["offset", "stub", "alpha edge", "alpha field", "manual"] {
            let mut src = vec![255; 38 * 32 * 4];
            let mut set = |x: usize, y: usize, p: Pixel| {
                let i = (y * 38 + x) * 4;
                src[i..i + 4].copy_from_slice(&p);
            };
            let ink = [50, 60, 80, 255];
            set(1, 10, ink);
            set(12, 1, ink);
            for x in 0..3 {
                set(x, 18, ink);
                if case != "stub" || x < 2 {
                    set(35 + x, if case == "offset" { 19 } else { 18 }, ink);
                }
            }
            if case == "alpha edge" {
                set(12, 0, [0; 4]);
            }
            if case == "alpha field" {
                set(12, 12, [0; 4]);
            }
            let engine = if case == "manual" {
                InpaintEngine::UiGradient
            } else {
                InpaintEngine::Auto
            };
            let plan = Plan::detect(&src, 38, rect, target, engine);
            if case == "alpha field" {
                let plan = plan.unwrap();
                assert!(plan.direct(&|| false).unwrap().is_none());
                let mut dst = vec![255; src.len()];
                plan.paint_opaque(&mut dst);
                assert!(dst.iter().all(|&v| v == 255));
            } else {
                assert!(plan.is_none(), "{case}");
            }
        }
    }
}
