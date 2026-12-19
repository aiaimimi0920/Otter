//! Bounded read-only mainline captureMeta contract; never infer missing fields, and original session JSON preserves unknown extensions.
use std::borrow::Cow;
#[path = "session_capture_long.rs"]
mod long;
pub use long::{Direction, Recording};
pub const MAX_BYTES: usize = 4096;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Region,
    Long,
}
otter_core::impl_json_enum! {
    for Kind {
        "region" => Region,
        "long" => Long,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Vertical,
    Horizontal,
}
otter_core::impl_json_enum! {
    for Axis {
        "vertical" => Vertical,
        "horizontal" => Horizontal,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Sdr,
    Hdr,
}
otter_core::impl_json_enum! {
    for Range {
        "sdr" => Sdr,
        "hdr" => Hdr,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Srgb,
    Bt2020Pq,
}
otter_core::impl_json_enum! {
    for Color {
        "srgb" => Srgb,
        "bt2020-pq" => Bt2020Pq,
    }
}
#[derive(Debug)]
pub struct Metadata<'a> {
    pub recording: Option<Recording>,
    pub kind: Option<Kind>,
    pub source_rect: Option<crate::session_window::Rect>,
    pub scroll_axis: Option<Axis>,
    pub dynamic_range: Option<Range>,
    pub bit_depth: Option<u8>,
    pub color_space: Option<Color>,
    pub capture_backend: Option<Cow<'a, str>>,
    pub downgraded_from_hdr: Option<bool>,
}
otter_core::impl_json_object! {
    for Metadata<'a> (allow_unknown) {
        def "otterNativeRecording" => recording: Option<Recording>,
        def "kind" => kind: Option<Kind>,
        def "sourceRect" => source_rect: Option<crate::session_window::Rect>,
        def "scrollAxis" => scroll_axis: Option<Axis>,
        def "dynamicRange" => dynamic_range: Option<Range>,
        def "bitDepth" => bit_depth: Option<u8>,
        def "colorSpace" => color_space: Option<Color>,
        def "captureBackend" => capture_backend: Option<Cow<'a, str>> [seed crate::session_window::OptionalTextSeed::new()],
        def "downgradedFromHdr" => downgraded_from_hdr: Option<bool>,
    }
}
#[derive(Debug)]
pub enum Error {
    Capacity,
    Json(serde_json::Error),
    Invalid,
}
pub fn decode(raw: &str) -> Result<Metadata<'_>, Error> {
    if raw.len() > MAX_BYTES {
        return Err(Error::Capacity);
    }
    let value: Metadata<'_> = serde_json::from_str(raw).map_err(Error::Json)?;
    if value.source_rect.is_some_and(|rect| !rect.valid())
        || value
            .recording
            .as_ref()
            .is_some_and(|recording| !recording.valid(value.kind, value.scroll_axis))
        || value
            .bit_depth
            .is_some_and(|depth| !matches!(depth, 8 | 16))
        || value
            .capture_backend
            .as_ref()
            .is_some_and(|backend| backend.len() > 256 || backend.chars().any(char::is_control))
        || matches!(
            (value.dynamic_range, value.bit_depth),
            (Some(Range::Hdr), Some(8)) | (Some(Range::Sdr), Some(16))
        )
        || matches!(
            (value.dynamic_range, value.color_space),
            (Some(Range::Hdr), Some(Color::Srgb)) | (Some(Range::Sdr), Some(Color::Bt2020Pq))
        )
        || (value.dynamic_range == Some(Range::Hdr) && value.downgraded_from_hdr == Some(true))
    {
        return Err(Error::Invalid);
    }
    Ok(value)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_capture_tests.rs"]
mod tests;
