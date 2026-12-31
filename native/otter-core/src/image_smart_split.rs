//! Find contiguous page ranges on the long axis of a flattened PBGRA image.
//! Only candidate scanlines are examined; the planner never clones the image.
use std::ops::Range;
#[path = "image_split_page.rs"]
pub mod page;

pub const THRESHOLD: u32 = 2400;
const MAX_PARTS: usize = 512;
#[derive(Clone, Copy, Debug)]
pub enum Page {
    Wide,
    A4,
    Pixels(u32),
}
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Dimensions,
    TooManyParts,
    Cancelled,
}
pub struct Plan {
    pub horizontal: bool,
    pub parts: Vec<Range<u32>>,
}
impl Page {
    pub fn plan(self, w: u32, h: u32, pixels: &[u8]) -> Result<Plan, Failure> {
        self.plan_cancellable(
            w,
            h,
            pixels,
            crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
        )
    }
    pub fn plan_cancellable(
        self,
        w: u32,
        h: u32,
        pixels: &[u8],
        stopped: impl Fn() -> bool,
    ) -> Result<Plan, Failure> {
        cancelled(&stopped)?;
        let horizontal = w > h;
        let (long, cross) = (w.max(h), w.min(h));
        if long <= THRESHOLD || crate::viewport::checked_image_bytes(w, h) != Some(pixels.len()) {
            return Err(Failure::Dimensions);
        }
        // 16:9 is a landscape page; A4 is portrait, regardless of scroll axis.
        let ratio =
            |x: u32, y: u32| ((cross as u64 * x as u64 + y as u64 / 2) / y as u64).max(1) as u32;
        let ideal = match (self, horizontal) {
            (Self::Pixels(0), _) => return Err(Failure::Dimensions),
            (Self::Pixels(n), _) => n,
            (Self::Wide, true) => ratio(16, 9),
            (Self::Wide, false) => ratio(9, 16),
            (Self::A4, true) => ratio(210, 297),
            (Self::A4, false) => ratio(297, 210),
        };
        scan(w, h, horizontal, ideal, [64, 64], pixels, false, stopped)
    }
}

/// Plan vertical print pages even below the image export length threshold.
pub fn plan_for_ideal_span_cancellable(
    w: u32,
    h: u32,
    ideal: u32,
    pixels: &[u8],
    stopped: impl Fn() -> bool,
) -> Result<Plan, Failure> {
    cancelled(&stopped)?;
    if ideal == 0 || crate::viewport::checked_image_bytes(w, h) != Some(pixels.len()) {
        return Err(Failure::Dimensions);
    }
    scan(
        w,
        h,
        false,
        ideal,
        [ideal / 6, ideal / 12],
        pixels,
        true,
        stopped,
    )
}

fn cancelled(stopped: &impl Fn() -> bool) -> Result<(), Failure> {
    if stopped() {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn scan(
    w: u32,
    h: u32,
    horizontal: bool,
    ideal: u32,
    [before, after]: [u32; 2],
    pixels: &[u8],
    white_paper: bool,
    stopped: impl Fn() -> bool,
) -> Result<Plan, Failure> {
    let (long, cross) = if horizontal { (w, h) } else { (h, w) };
    if long.div_ceil(ideal) > MAX_PARTS as u32 {
        return Err(Failure::TooManyParts);
    }
    let index = |line: u32, i: u32| {
        if horizontal {
            (i * w + line) as usize * 4
        } else {
            (line * w + i) as usize * 4
        }
    };
    let score = |line: u32| -> Result<_, Failure> {
        // Bound cancellation latency by one admitted scanline, not a whole page search.
        cancelled(&stopped)?;
        let mut sums = [0u64; 4];
        let mut squares = 0u64;
        for i in 0..cross {
            let j = index(line, i);
            let px = <[u8; 4]>::try_from(&pixels[j..j + 4]).unwrap();
            let channels = if white_paper {
                let [r, g, b] = crate::print_ink_saver::paper_rgb(px);
                [b, g, r, 255]
            } else {
                px
            };
            for (acc, v) in sums.iter_mut().zip(channels) {
                *acc += u64::from(v);
                squares += u64::from(v) * u64::from(v);
            }
        }
        // Variance numerator, summed over channels; prefer a lighter band on ties.
        let variance = u128::from(cross) * u128::from(squares)
            - sums
                .iter()
                .map(|&s| u128::from(s) * u128::from(s))
                .sum::<u128>();
        Ok((
            variance,
            u64::from(cross) * 765 - sums[..3].iter().sum::<u64>(),
        ))
    };
    let mut parts = Vec::new();
    let mut start = 0;
    while long - start > ideal {
        if parts.len() + 1 >= MAX_PARTS {
            return Err(Failure::TooManyParts);
        }
        let target = start + ideal;
        let low = target.saturating_sub(before).max(start + ideal.div_ceil(2));
        let high = target.saturating_add(after).min(long - 1);
        let mut prev = score(low - 1)?;
        let mut best = (u128::MAX, u64::MAX, u32::MAX, u32::MAX);
        for line in low..=high {
            let next = score(line)?;
            best = best.min((
                prev.0 + next.0,
                prev.1 + next.1,
                line.abs_diff(target),
                line,
            ));
            prev = next;
        }
        parts.push(start..best.3);
        start = best.3;
    }
    cancelled(&stopped)?;
    parts.push(start..long);
    Ok(Plan { horizontal, parts })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_during_candidate_scan_discards_the_plan_on_both_axes() {
        let data = vec![255; 2501 * 8 * 4];
        for (w, h) in [(2501, 8), (8, 2501)] {
            let calls = std::cell::Cell::new(0);
            // There is only one cut: the request changes while scoring its band.
            let result = Page::Pixels(2500).plan_cancellable(w, h, &data, || {
                calls.set(calls.get() + 1);
                calls.get() >= 5
            });
            assert_eq!(result.err(), Some(Failure::Cancelled));
            assert_eq!(calls.get(), 5);
        }
    }
    #[test]
    fn text_band_both_axes_preserves_contiguous_coverage() {
        for horizontal in [false, true] {
            let (w, h) = if horizontal { (2501, 8) } else { (8, 2501) };
            let mut data = vec![255; (w * h * 4) as usize];
            for line in 997..=1003 {
                let i = if horizontal {
                    3 * w + line
                } else {
                    line * w + 3
                };
                data[(i * 4) as usize..(i * 4 + 3) as usize].fill(0);
            }
            let p = Page::Pixels(1000).plan(w, h, &data).unwrap();
            assert_eq!(p.horizontal, horizontal);
            assert_eq!(p.parts, [0..996, 996..1996, 1996..2501]);
        }
    }
    #[test]
    fn ratios_threshold_part_limit_and_incomplete_buffer() {
        let data = vec![255; 300 * 2500 * 4];
        for (mode, w, h, first) in [
            (Page::Wide, 300, 2500, 169),
            (Page::Wide, 2500, 300, 533),
            (Page::A4, 300, 2500, 424),
            (Page::A4, 2500, 300, 212),
        ] {
            assert_eq!(mode.plan(w, h, &data).unwrap().parts[0], 0..first);
        }
        assert!(matches!(
            Page::Pixels(1).plan(300, 2500, &data),
            Err(Failure::TooManyParts)
        ));
        for (name, mode, w, h, pixels) in [
            ("zero page length", Page::Pixels(0), 300, 2500, &data[..]),
            ("short buffer", Page::Wide, 300, 2500, &data[..4]),
            (
                "at minimum axis length",
                Page::Wide,
                1,
                2400,
                &[0; 9600][..],
            ),
        ] {
            assert_eq!(
                mode.plan(w, h, pixels).err(),
                Some(Failure::Dimensions),
                "{name}"
            );
        }
    }
}
