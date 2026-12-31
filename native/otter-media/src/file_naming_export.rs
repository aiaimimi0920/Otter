//! Deterministic export names. The host supplies the clock, document and source metadata.
use windows::Win32::Foundation::SYSTEMTIME;

#[derive(Clone, Copy)]
pub enum Pattern {
    Save,
    Clipboard,
    Drag,
}
pub fn render_stem(
    time: SYSTEMTIME,
    settings: &crate::file_naming_settings::Settings,
    context: &crate::file_naming::Context<'_>,
    timestamp: &str,
    pattern: Pattern,
) -> Option<String> {
    let date = format!("{:04}{:02}{:02}", time.wYear, time.wMonth, time.wDay);
    let clock = format!(
        "{:02}{:02}{:02}{:02}",
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds / 10
    );
    let moment = crate::file_naming::Moment {
        date: &date,
        time: &clock,
        timestamp,
    };
    crate::file_naming::render(
        match pattern {
            Pattern::Clipboard => &settings.clipboard_file_pattern,
            Pattern::Save => &settings.sticker_save_pattern,
            Pattern::Drag => &settings.drag_export_pattern,
        },
        context,
        &moment,
        settings.title_max_length,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn format_name(time: SYSTEMTIME, (width, height): (u32, u32)) -> String {
        render_name(
            time,
            &Default::default(),
            &crate::file_naming::Context {
                width: Some(width),
                height: Some(height),
                ..Default::default()
            },
            "",
        )
        .unwrap()
    }
    fn render_name(
        time: SYSTEMTIME,
        settings: &crate::file_naming_settings::Settings,
        context: &crate::file_naming::Context<'_>,
        timestamp: &str,
    ) -> Option<String> {
        render_pattern(time, settings, context, timestamp, Pattern::Save)
    }
    fn render_pattern(
        time: SYSTEMTIME,
        settings: &crate::file_naming_settings::Settings,
        context: &crate::file_naming::Context<'_>,
        timestamp: &str,
        pattern: Pattern,
    ) -> Option<String> {
        render_stem(time, settings, context, timestamp, pattern).map(|s| format!("{s}.png"))
    }
    #[test]
    fn clipboard_pattern_is_independent_of_save_and_drag() {
        let settings = crate::file_naming_settings::Settings {
            clipboard_file_pattern: "copy_{timestamp}".into(),
            ..Default::default()
        };
        let stem = render_stem(
            SYSTEMTIME::default(),
            &settings,
            &Default::default(),
            "123",
            Pattern::Clipboard,
        );
        assert_eq!(stem.as_deref(), Some("copy_123"));
    }
    #[test]
    fn default_drag_name_matches_main_label_short_id_and_centiseconds() {
        let name = render_pattern(
            SYSTEMTIME {
                wYear: 2026,
                wMonth: 11,
                wDay: 10,
                wHour: 3,
                wMinute: 4,
                wSecond: 5,
                wMilliseconds: 987,
                ..Default::default()
            },
            &Default::default(),
            &crate::file_naming::Context {
                label: "image",
                unit_id: "unit-1234",
                ..Default::default()
            },
            "",
            Pattern::Drag,
        );
        assert_eq!(name.as_deref(), Some("image_1234_20261110_03040598.png"));
    }
    #[test]
    fn runtime_pattern_receives_identity_dimensions_and_timestamp() {
        let settings = crate::file_naming_settings::Settings {
            sticker_save_pattern: "{kind}_{shortId}_{width}x{height}_{timestamp}".into(),
            ..Default::default()
        };
        assert_eq!(
            render_name(
                SYSTEMTIME::default(),
                &settings,
                &crate::file_naming::Context {
                    unit_id: "unit-1234",
                    kind: "art",
                    width: Some(2),
                    height: Some(3),
                    ..Default::default()
                },
                "99"
            ),
            Some("art_1234_2x3_99.png".into())
        );
    }
    #[test]
    fn default_name_matches_main_pattern_and_centisecond_precision() {
        let time = SYSTEMTIME {
            wYear: 2026,
            wMonth: 10,
            wDay: 18,
            wHour: 3,
            wMinute: 4,
            wSecond: 5,
            wMilliseconds: 987,
            ..Default::default()
        };
        assert_eq!(
            format_name(time, (320, 240)),
            "Otter_20261018_03040598_320x240.png"
        );
        let time = SYSTEMTIME {
            wYear: 2026,
            wMonth: 1,
            wDay: 2,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 9,
            ..Default::default()
        };
        assert_eq!(
            format_name(time, (1, 8192)),
            "Otter_20260102_00000000_1x8192.png"
        );
    }
}
