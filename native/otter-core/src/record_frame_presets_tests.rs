use super::*;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Bounds {
    Bounds {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn four_edge_pan_clamps_within_negative_and_positive_monitors() {
    let neg = rect(-1920, -1080, 0, 0);
    let start = rect(-1400, -700, -800, -300);
    assert_eq!(
        apply_pan(start, neg, 150, -100),
        rect(-1250, -800, -650, -400)
    );
    assert_eq!(
        apply_pan(start, neg, -1000, -1000),
        rect(-1920, -1080, -1320, -680)
    );
    assert_eq!(apply_pan(start, neg, 2000, 2000), rect(-600, -400, 0, 0));

    let pos = rect(0, 0, 1920, 1080);
    let box_a = rect(100, 100, 500, 400);
    assert_eq!(apply_pan(box_a, pos, -200, -200), rect(0, 0, 400, 300));
    assert_eq!(
        apply_pan(box_a, pos, 3000, 3000),
        rect(1520, 780, 1920, 1080)
    );
}

#[test]
fn presets_and_hit_testing_preserve_even_aspect_and_monitor_bounds() {
    let small_mon = rect(0, 0, 1366, 768);
    let cur = rect(200, 150, 600, 450);

    let fhd = apply_preset(cur, small_mon, FramePreset::FullHd1080);
    assert!(fhd.left >= small_mon.left && fhd.right <= small_mon.right);
    assert!(fhd.top >= small_mon.top && fhd.bottom <= small_mon.bottom);
    assert_eq!(fhd.width() % 2, 0);
    assert_eq!(fhd.height() % 2, 0);
    assert!((fhd.width() * 9 - fhd.height() * 16).abs() <= 16);

    let hd = apply_preset(cur, rect(0, 0, 1920, 1080), FramePreset::Hd720);
    assert_eq!((hd.width(), hd.height()), (1280, 720));

    let sq = apply_preset(cur, small_mon, FramePreset::Ratio1x1);
    assert_eq!(sq.width(), sq.height());

    let r16_9 = apply_preset(cur, small_mon, FramePreset::Ratio16x9);
    assert!((r16_9.width() * 9 - r16_9.height() * 16).abs() <= 16);

    assert_eq!(apply_preset(cur, small_mon, FramePreset::Free), cur);

    // Hit test prioritizes handles over border pan and excludes interior.
    let (w, h, pad, hs, hot) = (424, 324, 12, 8, 10);
    assert_eq!(hit_test(w, h, pad, hs, hot, 8, 8), Some(HitZone::Handle(0)));
    assert_eq!(hit_test(w, h, pad, hs, hot, 100, 10), Some(HitZone::Move));
    assert_eq!(hit_test(w, h, pad, hs, hot, 200, 160), None);
}

#[test]
fn outer_bounds_and_resize_preserve_minimum_side_without_inversion() {
    let ob = outer_bounds(rect(100, 200, 500, 600), 12);
    assert_eq!(ob, rect(88, 188, 512, 612));
    let mon = rect(-800, -600, 0, 0);
    let sel = rect(-800, -600, -780, -580);
    assert_eq!(apply_resize(sel, mon, 0, -20, -20), sel);
    assert_eq!(
        apply_resize(sel, mon, 4, 40, 35),
        rect(-800, -600, -740, -545)
    );

    let big_mon = rect(0, 0, 1920, 1080);
    let locked_16_9 = apply_resize_with_preset(
        rect(100, 100, 420, 280),
        big_mon,
        4,
        160,
        20,
        FramePreset::Ratio16x9,
    );
    assert_eq!(locked_16_9.width() * 9, locked_16_9.height() * 16);
    assert_eq!((locked_16_9.left, locked_16_9.top), (100, 100));

    let locked_1_1 = apply_resize_with_preset(
        rect(200, 200, 400, 400),
        big_mon,
        1,
        0,
        -80,
        FramePreset::Ratio1x1,
    );
    assert_eq!(locked_1_1.width(), locked_1_1.height());
    assert_eq!(locked_1_1.bottom, 400);
}

use crate::record_timecode::*;

#[test]
fn timecode_parses_both_formatted_and_pure_ms_and_rejects_invalid() {
    assert_eq!(format_timecode(0), "00:00.0");
    assert_eq!(format_timecode(1_500), "00:01.5");
    assert_eq!(format_timecode(125_300), "02:05.3");

    assert_eq!(parse_timecode_or_ms("00:01.5"), Some(1_500));
    assert_eq!(parse_timecode_or_ms("02:05.3"), Some(125_300));
    assert_eq!(parse_timecode_or_ms("01:00"), Some(60_000));
    assert_eq!(parse_timecode_or_ms("0"), Some(0));
    assert_eq!(parse_timecode_or_ms("250"), Some(250));
    assert_eq!(parse_timecode_or_ms("125000"), Some(125_000));

    for bad in ["", "x", "1000000", "00:60.0", "00:12.34", "00:ab", "-5"] {
        assert_eq!(parse_timecode_or_ms(bad), None, "{bad:?}");
    }
}

#[test]
fn scale_preset_and_human_sizes_align_evenly() {
    assert_eq!(
        ScalePreset::Original.target_size([1920, 1080]),
        [1920, 1080]
    );
    assert_eq!(ScalePreset::Original.target_size([63, 61]), [63, 61]);
    assert_eq!(ScalePreset::Scale75.target_size([1920, 1080]), [1440, 810]);
    assert_eq!(ScalePreset::Scale50.target_size([1920, 1080]), [960, 540]);
    assert_eq!(ScalePreset::Scale75.target_size([101, 101]), [74, 74]);
    assert_eq!(ScalePreset::Scale50.target_size([3, 3]), [2, 2]);

    assert_eq!(format_bytes_human(512), "512 B");
    assert_eq!(format_bytes_human(2048), "2 KB");
    assert_eq!(format_bytes_human(3 * 1024 * 1024 + 512 * 1024), "3.5 MB");
    assert_eq!(format_bytes_human(2 * 1024 * 1024 * 1024), "2.00 GB");
}

#[test]
fn recording_stem_validator_rejects_traversal_drive_and_reserved_names() {
    assert_eq!(
        sanitize_recording_stem("Recording_20260401_120000").as_deref(),
        Some("Recording_20260401_120000")
    );
    for (input, expected) in [
        ("demo.png", "demo"),
        ("demo.APNG", "demo"),
        ("clip.webp", "clip"),
        ("clip.Gif", "clip"),
        ("clip.mp4", "clip"),
        ("demo.apng.png", "demo.apng"),
        ("屏幕录制.APNG", "屏幕录制"),
        ("屏幕录制", "屏幕录制"),
    ] {
        assert_eq!(
            sanitize_recording_stem(input).as_deref(),
            Some(expected),
            "{input:?}"
        );
    }
    for bad in [
        "",
        "   ",
        ".",
        "..",
        "foo/../bar",
        "sub/name",
        "sub\\name",
        "C:name",
        "name.",
        "name ",
        "COM¹.txt",
        "LPT9 .txt",
        "name\n",
        ".hidden",
        ".png",
        ".apng",
        "CON",
        "CON.png",
        "name .png",
        "name..png",
        "nul",
        "com1",
        "LPT9.txt",
        "bad*name",
        "bad?name",
    ] {
        assert!(sanitize_recording_stem(bad).is_none(), "{bad:?}");
    }
}
