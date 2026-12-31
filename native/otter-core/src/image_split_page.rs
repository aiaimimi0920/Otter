//! Page extraction accepts a flattened image only. Keep the pixel lease alive
//! through encoding; cancellation never exposes a partially copied page.
use super::Page;
use crate::{byte_budget::Lease, pixels::Pixels, viewport::checked_image_bytes};
use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    PngRequired,
    InvalidSpan,
}

/// The caller supplies the localized single-page label from the combo box.
pub fn selection(input: &str, single: &str, png: bool) -> Result<Option<Page>, InputError> {
    let value = input.trim();
    if value == single {
        return Ok(None);
    }
    if !png {
        return Err(InputError::PngRequired);
    }
    Ok(Some(match value {
        "16:9" => Page::Wide,
        "A4" => Page::A4,
        _ => Page::Pixels(
            value
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=16384).contains(n))
                .ok_or(InputError::InvalidSpan)?,
        ),
    }))
}

#[derive(Debug, PartialEq, Eq)]
pub enum CopyError {
    Dimensions,
    Budget,
    Cancelled,
}

pub fn extract(
    [width, height]: [u32; 2],
    pixels: &[u8],
    horizontal: bool,
    range: Range<u32>,
    stopped: impl Fn() -> bool,
    reserve: impl FnOnce(usize) -> Option<Lease>,
) -> Result<(u32, u32, Pixels), CopyError> {
    let check = || {
        if stopped() {
            Err(CopyError::Cancelled)
        } else {
            Ok(())
        }
    };
    check()?;
    let limit = if horizontal { width } else { height };
    if range.is_empty()
        || range.end > limit
        || checked_image_bytes(width, height) != Some(pixels.len())
    {
        return Err(CopyError::Dimensions);
    }
    let span = range.end - range.start;
    let (x, y, w, h) = if horizontal {
        (range.start, 0, span, height)
    } else {
        (0, range.start, width, span)
    };
    let count = checked_image_bytes(w, h).ok_or(CopyError::Dimensions)?;
    let mut lease = reserve(count).ok_or(CopyError::Budget)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count)
        .map_err(|_| CopyError::Budget)?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(CopyError::Budget);
    }
    for row in y..y + h {
        check()?;
        let i = ((row * width + x) * 4) as usize;
        bytes.extend_from_slice(&pixels[i..i + w as usize * 4]);
    }
    check()?;
    Ok((w, h, Pixels::from_reserved(bytes, lease)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::byte_budget::Budget;

    #[test]
    fn page_control_preserves_single_format_priority_and_pixel_limits() {
        let parse = |text: &str, png| selection(text, "单页", png);
        assert!(matches!(parse(" 单页 ", false), Ok(None)));
        assert!(matches!(parse("bad", false), Err(InputError::PngRequired)));
        assert!(matches!(parse(" A4 ", true), Ok(Some(Page::A4))));
        assert!(matches!(parse("16:9", true), Ok(Some(Page::Wide))));
        for span in [1, 16384] {
            assert!(
                matches!(parse(&span.to_string(), true), Ok(Some(Page::Pixels(n))) if n == span)
            );
        }
        for value in ["0", "16385", "-1", "", "1.0", "A5"] {
            assert!(
                matches!(parse(value, true), Err(InputError::InvalidSpan)),
                "{value}"
            );
        }
    }

    #[test]
    fn split_copy_respects_axis_stride_ranges_and_lease_lifetime() {
        let src: Vec<u8> = (0..24).collect();
        let pool = Budget::new(24);
        for (horizontal, end, size, expected) in [
            (true, 3, (2, 2), [&src[4..12], &src[16..24]].concat()),
            (false, 2, (3, 1), src[12..].to_vec()),
        ] {
            let (w, h, tile) = extract(
                [3, 2],
                &src,
                horizontal,
                1..end,
                || false,
                |n| pool.reserve(n),
            )
            .unwrap();
            assert_eq!((w, h), size);
            assert_eq!(&*tile, expected);
            assert!(pool.used() >= expected.len());
            drop(tile);
            assert_eq!(pool.used(), 0);
        }
        for (horizontal, range, len) in [
            (true, 0..4, 24),
            (false, 1..3, 24),
            (false, 1..1, 24),
            (true, 0..1, 23),
        ] {
            let result = extract(
                [3, 2],
                &src[..len],
                horizontal,
                range,
                || false,
                |_| panic!("invalid input reserved pixels"),
            );
            assert_eq!(result.unwrap_err(), CopyError::Dimensions);
        }
        assert_eq!(
            extract([3, 2], &src, true, 0..1, || false, |_| None).unwrap_err(),
            CopyError::Budget
        );
    }
}
