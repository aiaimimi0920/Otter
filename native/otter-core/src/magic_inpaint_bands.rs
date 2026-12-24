//! Exact rectangular repairs from opposing, opaque border samples. The erased
//! area supplies alpha only; no interior ink participates in colour selection.
use super::{pixels, InpaintEngine, InpaintError, InpaintPatch, PixelRect, Pixels};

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
}

enum Pattern {
    Rows,
    Columns,
    Grid(Pixel),
}

pub(super) struct Plan<'a> {
    rows: Border<'a>,
    columns: Border<'a>,
    rect: PixelRect,
    target: PixelRect,
    pattern: Pattern,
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
        let pattern = if dx >= 2 && rows.agrees() {
            // Preserve row priority for ambiguous fills and explicit engines.
            let grid = || {
                if engine != InpaintEngine::Auto || dy < 3 || !columns.agrees() {
                    return None;
                }
                let paper = rows.at(origin - pitch - 4);
                if paper[3] != 255 || columns.sparse(paper)? == 0 || !columns.supported(paper) {
                    return None;
                }
                rows.sparse(paper)?;
                Some(Pattern::Grid(paper))
            };
            grid().unwrap_or(Pattern::Rows)
        } else if dy >= 2 && columns.agrees() {
            Pattern::Columns
        } else {
            return None;
        };
        Some(Self {
            rows,
            columns,
            rect,
            target,
            pattern,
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
            if self.rows.src[i..i + self.target.width * 4]
                .chunks_exact(4)
                .any(|p| p[3] != 255)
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
                Pattern::Rows => row.as_chunks_mut::<4>().0.fill(self.rows.sample(y)),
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
        Ok(Some(InpaintPatch {
            rect: self.rect,
            pixels: Pixels::from_reserved(out, lease),
            used_fmm: false,
        }))
    }

    pub(super) fn paint_opaque(&self, out: &mut [u8]) {
        // Explicit engines and translucent selections keep legacy axis priority.
        for y in 0..self.target.height {
            for (x, p) in self.row(out, y).chunks_exact_mut(4).enumerate() {
                if p[3] == 255 {
                    let sample = match self.pattern {
                        Pattern::Columns => self.columns.sample(x),
                        _ => self.rows.sample(y),
                    };
                    p.copy_from_slice(&sample);
                }
            }
        }
    }
}
