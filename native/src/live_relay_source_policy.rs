//! Accept only Loom's actual Source video_policy; Viewer requests or rolled-back epochs do not confer control rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VideoPolicy {
    pub epoch: u64,
    pub h264_allowed: bool,
    pub keyframe_sequence: u64,
}
struct Wire<'a> {
    kind: std::borrow::Cow<'a, str>,
    epoch: u64,
    h264_allowed: bool,
    keyframe_sequence: u64,
}
otter_core::impl_json_object! {
    for Wire<'a> (deny_unknown) {
        req "type" => kind: std::borrow::Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "epoch" => epoch: u64,
        req "h264_allowed" => h264_allowed: bool,
        req "keyframe_sequence" => keyframe_sequence: u64,
    }
}
impl VideoPolicy {
    pub(super) fn parse(text: &str) -> Option<Self> {
        if text.len() > 256 {
            return None;
        }
        let wire: Wire<'_> = serde_json::from_str(text).ok()?;
        (wire.kind == "video_policy" && wire.epoch > 0).then_some(Self {
            epoch: wire.epoch,
            h264_allowed: wire.h264_allowed,
            keyframe_sequence: wire.keyframe_sequence,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_bounded_source_policy_is_accepted() {
        let text = r#"{"type":"video_policy","epoch":1,"h264_allowed":true,"keyframe_sequence":7}"#;
        assert_eq!(
            VideoPolicy::parse(text),
            Some(VideoPolicy {
                epoch: 1,
                h264_allowed: true,
                keyframe_sequence: 7
            })
        );
        for text in [
            text.replace("\"epoch\":1", "\"epoch\":0"),
            text.replace("true", "1"),
            text.replace("7}", "-1}"),
            text.replace("7}", "7,\"deviceId\":\"other\"}"),
            text.replace("7}", "7,\"keyframe_sequence\":8}"),
            format!("{text}{}", " ".repeat(256)),
            r#"{"type":"keyframe_request","epoch":1}"#.into(),
        ] {
            assert!(VideoPolicy::parse(&text).is_none(), "{text}");
        }
    }
}
