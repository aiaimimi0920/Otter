//! Pixel-thumb travel to integral scroll offsets for the native desktop panels.
pub(super) fn offset(
    start_y: i32,
    start_scroll: i32,
    y: i32,
    max: i32,
    travel: i32,
) -> Option<i32> {
    if travel <= 0 || max < 0 {
        return None;
    }
    // Capture can move far beyond a one-pixel track. Clamp before narrowing;
    // every possible difference of i32 coordinates times a nonnegative i32 fits i64.
    let delta = (i64::from(y) - i64::from(start_y)) * i64::from(max) / i64::from(travel);
    Some((i64::from(start_scroll) + delta).clamp(0, i64::from(max)) as i32)
}

#[cfg(test)]
mod tests {
    use super::offset;

    #[test]
    fn thumb_motion_handles_both_ends_rounding_and_zero_travel() {
        assert_eq!(offset(4, 10, 5, 100, 3), Some(43));
        assert_eq!(offset(4, 60, 3, 100, 3), Some(27));
        assert_eq!(
            offset(i32::MIN, i32::MAX, i32::MAX, i32::MAX, 1),
            Some(i32::MAX)
        );
        assert_eq!(offset(i32::MAX, 4, i32::MIN, i32::MAX, 1), Some(0));
        assert_eq!(offset(4, 12, 9, 100, 0), None);
    }
}
