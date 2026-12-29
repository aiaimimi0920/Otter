//! Original list contracts/compatible JSON/bounded images/data-preserving transactions; use an exclusive temporary directory.
use super::*;
struct Com;
impl Com {
    fn new() -> Self {
        unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
            .ok()
            .unwrap();
        }
        Self
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::System::Com::CoUninitialize();
        }
    }
}
fn image(width: u32, height: u32) -> crate::image_decode::Image {
    crate::image_decode::Image {
        width,
        height,
        pixels: [10, 20, 30, 128].repeat((width * height) as usize).into(),
    }
}
#[test]
fn colors_deduplicate_refresh_and_cap_independently_of_screenshots() {
    let mut data = Data::default();
    for index in 0..30 {
        data.color(Color(index, 10, 20), u64::from(index));
    }
    assert_eq!(data.colors.len(), 24);
    data.color(Color(10, 10, 20), 99);
    assert_eq!(data.colors[0].hex, "#0a0a14");
    assert_eq!(data.colors[0].at, 99);
    assert_eq!(data.colors.len(), 24);
    assert!(data.screenshots.is_empty());
}
#[test]
fn same_screenshot_id_replaces_distinct_ids_coexist_and_remove_only_touches_history() {
    let mut data = Data::default();
    let total = (LIMIT + 6) as u64;
    for index in 0..total {
        data.screenshot(image::capture(index.to_string(), &image(1, 1), index).unwrap());
    }
    assert_eq!(data.screenshots.len(), LIMIT);
    data.screenshot(image::capture("10".into(), &image(1, 1), 999).unwrap());
    assert_eq!(data.screenshots[0].id, "10");
    assert_eq!(data.screenshots[0].at, 999);
    assert!(data.remove("10"));
    assert!(!data.remove("10"));
    assert_eq!(data.screenshots.len(), LIMIT - 1);
}
#[test]
fn thumbnail_is_240_rounding_aspect_preserving_never_upscales_and_keeps_original_dimensions() {
    assert_eq!(image::size(1, 1), Some((1, 1)));
    assert_eq!(image::size(1920, 1080), Some((240, 135)));
    assert_eq!(image::size(1080, 1920), Some((135, 240)));
    assert_eq!(image::size(480, 241), Some((240, 121)));
    assert_eq!(image::size(0, 1), None);
    let entry = image::capture("capture".into(), &image(480, 240), 1).unwrap();
    let preview = entry.preview.as_ref().unwrap();
    assert_eq!((entry.width, entry.height), (480, 240));
    assert_eq!((preview.image.width, preview.image.height), (240, 120));
    assert_eq!(&preview.image.pixels[..4], &[10, 20, 30, 128]);
    assert_eq!(preview.small.width(), 64);
    assert!(entry.thumbnail.starts_with("data:image/png;base64,"));
}
#[test]
fn small_history_capture_reuses_source_storage_and_keeps_original_pixels() {
    for (width, height) in [(64, 31), (240, 240)] {
        let source = image(width, height);
        let entry = image::capture("compact".into(), &source, 1).unwrap();
        let preview = entry.preview.unwrap();
        assert!(preview.image.pixels.same_storage(&source.pixels));
        assert_eq!((entry.width, entry.height), (width, height));
        assert_eq!(&preview.small.pixels()[..4], &[10, 20, 30, 128]);
        if width == 64 {
            assert_eq!(preview.small.pixels().as_ptr(), source.pixels.as_ptr());
        }
    }
    let mut padded = Vec::with_capacity(4096);
    padded.extend_from_slice(&[10, 20, 30, 128]);
    let source = crate::image_decode::Image {
        width: 1,
        height: 1,
        pixels: padded.into(),
    };
    let preview = image::prepare(&source).unwrap();
    assert!(!preview.image.pixels.same_storage(&source.pixels));
    assert_eq!(preview.image.pixels.as_ref(), source.pixels.as_ref());
}
#[test]
fn legacy_json_restores_both_lists_sanitizes_bad_entries_and_preserves_extensions() {
    let _com = Com::new();
    let entry = image::capture("legacy".into(), &image(2, 1), 5).unwrap();
    let bytes = serde_json::to_vec(&serde_json::json!({"colors": [
        {"hex":" ABCDEF ","rgb":{"r":0,"g":1,"b":2},"at":1},
        {"hex":"invalid","rgb":{"r":1,"g":2,"b":3},"at":2}],
        "screenshots":[entry, {"id":"remote","thumbnail":"https://example/image","width":1,"height":1,"at":0}],
        "future":{"keep":true}})).unwrap();
    let data = Data::decode(&bytes).unwrap();
    assert_eq!(data.colors.len(), 1);
    assert_eq!(data.colors[0].hex, "#abcdef");
    let rgb = &data.colors[0].rgb;
    assert_eq!((rgb.r, rgb.g, rgb.b), (171, 205, 239));
    assert_eq!(data.screenshots.len(), 1);
    assert_eq!(
        image::decode_preview(&data.screenshots[0].thumbnail)
            .unwrap()
            .image
            .pixels
            .as_ref(),
        &[10, 20, 30, 128, 10, 20, 30, 128]
    );
    assert_eq!(data.extra["future"]["keep"], true);
    assert!(Data::decode(b"not json").is_err());
    assert!(Data::decode(b"[]").is_err());
    assert!(Data::decode(&vec![b' '; MAX_BYTES + 1]).is_err());
}
#[test]
fn history_preserves_verified_small_png_and_normalizes_legacy_images() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let _com = Com::new();
    let png_url = |width, mime| {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[30, 20, 10].repeat(width as usize))
                .unwrap();
        }
        format!("data:image/{mime};base64,{}", STANDARD.encode(bytes))
    };
    let mut bmp = [0; 58]; // 1x1 opaque 24-bit BMP (including row padding).
    bmp[..2].copy_from_slice(b"BM");
    for (offset, value) in [(2, 58u32), (10, 54), (14, 40), (18, 1), (22, 1)] {
        bmp[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bmp[26] = 1;
    bmp[28] = 24;
    bmp[54..57].copy_from_slice(&[10, 20, 30]);
    let entries = [
        (png_url(2, "png"), 2, 2, true),
        (png_url(480, "png"), 480, 240, false),
        (png_url(2, "jpeg"), 2, 2, false),
        (
            format!("data:image/png;base64,{}", STANDARD.encode(bmp)),
            1,
            1,
            false,
        ),
    ];
    for (thumbnail, input_width, output_width, preserve) in entries {
        let json = serde_json::json!({"screenshots": [{"id":"one", "thumbnail": thumbnail,
            "width": input_width, "height": 1, "at": 1}]});
        let data = Data::decode(&serde_json::to_vec(&json).unwrap()).unwrap();
        let entry = &data.screenshots[0];
        assert_eq!(entry.width, input_width);
        assert!(
            entry.preview.is_none(),
            "disk snapshots keep no decoded pixels"
        );
        let preview = image::decode_preview(&entry.thumbnail).unwrap();
        let decoded = &preview.image;
        assert_eq!((decoded.width, decoded.height), (output_width, 1));
        assert!(entry.thumbnail.starts_with("data:image/png;base64,"));
        assert_eq!(entry.thumbnail == thumbnail, preserve);
        if preserve {
            assert_ne!(image::encode(decoded).unwrap(), thumbnail);
        } else {
            assert_eq!(image::encode(decoded).unwrap(), entry.thumbnail);
        }
    }
}
#[test]
fn late_startup_load_merges_new_commits_without_reversing_recency() {
    let mut disk = Data::default();
    disk.color(Color(1, 2, 3), 1);
    let mut recent = Data::default();
    recent.color(Color(4, 5, 6), 2);
    recent.color(Color(1, 2, 3), 3);
    let shot = |id: &str, at| image::capture(id.into(), &image(1, 1), at).unwrap();
    disk.screenshot(shot("disk-only", 1));
    disk.screenshot(shot("updated", 2));
    recent.screenshot(shot("updated", 3));
    recent.screenshot(shot("new", 4));
    disk.merge_recent(recent);
    assert_eq!(
        disk.colors.iter().map(|e| e.at).collect::<Vec<_>>(),
        vec![3, 2]
    );
    assert_eq!(
        disk.screenshots
            .iter()
            .map(|e| (e.id.as_str(), e.at))
            .collect::<Vec<_>>(),
        [("new", 4), ("updated", 3), ("disk-only", 1)]
    );
}
#[test]
fn retained_recovery_does_not_disable_later_history_saves() {
    let fixture = store::fixture::Root::new();
    let root = fixture.path();
    let (mut store, mut data) = store::Store::open(root).unwrap();
    data.color(Color(1, 2, 3), 1);
    store.save(&data).unwrap();
    // Renaming a read-only baseline is allowed, retiring it is not.
    let file = root.join("history.json");
    let initial = std::fs::read(&file).unwrap();
    let permissions = file.metadata().unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&file, readonly).unwrap();
    data.color(Color(4, 5, 6), 2);
    store.save(&data).unwrap();
    let recovery = root
        .read_dir()
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("history.json.otter-recovery-")
        })
        .unwrap()
        .path();
    assert_eq!(std::fs::read(&recovery).unwrap(), initial);
    data.color(Color(7, 8, 9), 3);
    store.save(&data).unwrap();
    drop(store);
    let (_, restored) = store::Store::open(root).unwrap();
    assert_eq!(restored.colors.len(), 3);
    assert_eq!(restored.colors[0].hex, "#070809");
    std::fs::set_permissions(&recovery, permissions).unwrap();
    std::fs::remove_file(recovery).unwrap();
}

#[test]
fn persistent_cache_reopens_excludes_second_writer_and_preserves_conflicting_or_bad_files() {
    let _com = Com::new();
    let fixture = store::fixture::Root::new();
    let root = fixture.path();
    let (mut store, mut data) = store::Store::open(root).unwrap();
    assert!(store::Store::open(root).is_err());
    data.color(Color(1, 2, 3), 1);
    store.save(&data).unwrap();
    data.screenshot(image::capture("id".into(), &image(1, 1), 2).unwrap());
    store.save(&data).unwrap();
    let retained = std::fs::read(root.join("history.json")).unwrap();
    std::fs::write(
        root.join("history.json"),
        b"{\"colors\":[],\"screenshots\":[],\"other\":1}",
    )
    .unwrap();
    let conflict = std::fs::read(root.join("history.json")).unwrap();
    assert!(store.save(&data).is_err());
    assert_eq!(std::fs::read(root.join("history.json")).unwrap(), conflict);
    drop(store);
    std::fs::write(root.join("history.json"), &retained).unwrap();
    let (store, restored) = store::Store::open(root).unwrap();
    assert_eq!(restored.colors[0].hex, "#010203");
    assert_eq!(restored.screenshots[0].id, "id");
    drop(store);
    std::fs::write(root.join("history.json"), b"malformed").unwrap();
    assert!(store::Store::open(root).is_err());
    assert_eq!(
        std::fs::read(root.join("history.json")).unwrap(),
        b"malformed"
    );
}
#[test]
fn embedded_only_image_policy_rejects_remote_traversal_and_invalid_payloads() {
    for url in [
        "https://example/image.png",
        "file:///C:/private.png",
        "data:image/svg+xml;base64,PHN2Zz4=",
        "data:image/png;base64,invalid!",
        "data:text/html;base64,AA==",
    ] {
        assert!(image::decode_preview(url).is_err());
    }
}
#[test]
fn temporary_preview_failure_followed_by_new_color_save_preserves_existing_screenshot() {
    let _com = Com::new();
    let fixture = store::fixture::Root::new();
    let root = fixture.path();
    let mut original = Data::default();
    original.screenshot(image::capture("keep".into(), &image(2, 1), 1).unwrap());
    let bytes = serde_json::to_vec(&original).unwrap();
    std::fs::write(root.join("history.json"), &bytes).unwrap();
    let (mut store, _) = store::Store::open(root).unwrap();
    let mut unavailable =
        Data::decode_with(&bytes, |_| Err("injected pixel budget exhaustion".into())).unwrap();
    assert_eq!(unavailable.screenshots.len(), 1);
    assert!(unavailable.screenshots[0].preview.is_none());
    assert_eq!(
        unavailable.screenshots[0].thumbnail,
        original.screenshots[0].thumbnail
    );
    unavailable.color(Color(7, 8, 9), 2);
    store.save(&unavailable).unwrap();
    drop(store);
    let (_, restored) = store::Store::open(root).unwrap();
    assert_eq!(restored.colors.len(), 1);
    assert_eq!(
        (restored.colors[0].hex.as_str(), restored.colors[0].at),
        ("#070809", 2)
    );
    assert_eq!(restored.screenshots.len(), 1);
    assert_eq!(restored.screenshots[0].id, "keep");
    assert_eq!(
        restored.screenshots[0].thumbnail,
        original.screenshots[0].thumbnail
    );
    assert!(image::decode_preview(&restored.screenshots[0].thumbnail).is_ok());
}
#[test]
fn ocr_and_source_app_metadata_round_trips_sanitizes_and_matches_search_filter() {
    use otter_core::library_search_filter::Query;
    let _com = Com::new();
    assert_eq!(
        normalize_ocr_snippet("  Error\t404\r\nNot\x07Found  "),
        Some("Error 404 NotFound".into())
    );
    assert_eq!(normalize_ocr_snippet(" \t\r\n "), None);
    let long = "a".repeat(MAX_OCR_TEXT_CHARS + 50);
    assert_eq!(
        normalize_ocr_snippet(&long).unwrap().chars().count(),
        MAX_OCR_TEXT_CHARS
    );

    let fixture = store::fixture::Root::new();
    let root = fixture.path();
    let (mut store, mut data) = store::Store::open(root).unwrap();
    let mut first = image::capture_entry(
        "shot-a".into(),
        &image(2, 1),
        10,
        None,
        None,
        Vec::new(),
        Some("Code.exe".into()),
    )
    .unwrap();
    first.ocr_text = normalize_ocr_snippet("Invoice #2026-09 Total 980");
    let second = image::capture("shot-b".into(), &image(4, 2), 20).unwrap();
    data.screenshot(first);
    data.screenshot(second);
    let flushed = store.save(&data).unwrap();
    assert_eq!(flushed.originals.len(), 2);
    drop(store);

    let (_, restored) = store::Store::open(root).unwrap();
    assert_eq!(restored.screenshots.len(), 2);
    let (mut colors, mut shots) = (Vec::new(), Vec::new());
    restored.filter(
        &Query::new("code.exe invoice 2026"),
        &mut colors,
        &mut shots,
    );
    assert_eq!(shots, vec![1]);
    restored.filter(&Query::new("4x2"), &mut colors, &mut shots);
    assert_eq!(shots, vec![0]);

    let bad_vec = serde_json::json!({
        "screenshots": [{
            "id": "bad-vec",
            "thumbnail": restored.screenshots[0].thumbnail,
            "width": 2,
            "height": 1,
            "at": 1,
            "vector_digest": "../escape",
            "ocr_text": "hello\nworld",
            "source_app": "bad\x07app"
        }]
    });
    let decoded = Data::decode(&serde_json::to_vec(&bad_vec).unwrap()).unwrap();
    assert_eq!(decoded.screenshots[0].vector_digest, None);
    assert_eq!(decoded.screenshots[0].source_app, None);
    assert_eq!(
        decoded.screenshots[0].ocr_text.as_deref(),
        Some("hello world")
    );
}

#[test]
fn two_hundred_noisy_previews_fit_the_history_budget() {
    let _com = Com::new();
    let mut seed = 123456u32;
    let pixels: Vec<u8> = (0..240 * 240 * 4)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if i % 4 == 3 {
                255
            } else {
                (seed >> 24) as u8
            }
        })
        .collect();
    let photo = crate::image_decode::Image {
        width: 240,
        height: 240,
        pixels: pixels.into(),
    };
    let mut shot = image::capture("test".into(), &photo, 42).unwrap();
    shot.pending_original = None;
    let mut data = Data::default();
    for i in 0..200 {
        shot.id = format!("photo-{i}");
        data.screenshot(shot.clone());
    }
    let bytes = crate::json_utf8::to_vec(&data).unwrap();
    assert!(bytes.len() <= MAX_BYTES);
    assert_eq!(Data::decode(&bytes).unwrap().screenshots.len(), 200);
}

#[test]
fn long_profile_publishes_and_reopens_both_history_sidecars() {
    let _com = Com::new();
    let fixture = store::fixture::Root::new();
    let profile = fixture.path().join("长".repeat(120));
    let shot = image::capture("long".into(), &image(4, 4), 10).unwrap();
    let png = shot.pending_original.unwrap();
    let key = shot.original_digest.unwrap();
    let vector = b"{}";
    let id = originals::digest(vector);
    originals::write(&profile, &key, &png).unwrap();
    vectors::write(&profile, &id, vector).unwrap();
    assert_eq!(
        &*originals::raw_png(Some(&profile), Some(&key), None).unwrap(),
        &*png
    );
    assert_eq!(
        &*vectors::read(Some(&profile), Some(&id), None).unwrap(),
        vector
    );
    originals::prune(&profile, &[]);
    vectors::prune(&profile, &[]);
    std::fs::remove_dir(originals::dir(&profile)).unwrap();
    std::fs::remove_dir(profile).unwrap();
}

#[test]
fn pending_sidecars_verify_digest_and_size_and_prune_only_owned_temps() {
    let _com = Com::new();
    let fixture = store::fixture::Root::new();
    let root = fixture.path();
    let folder = originals::dir(root);
    std::fs::create_dir_all(&folder).unwrap();
    let shot = image::capture("sample".into(), &image(4, 4), 10).unwrap();
    let key = shot.original_digest.unwrap();
    let wrong = originals::digest(b"other");
    assert!(originals::raw_png(None, Some(&wrong), shot.pending_original.as_ref()).is_none());
    assert!(vectors::read(None, Some(&wrong), shot.pending_original.as_ref()).is_none());
    let oversized: crate::pixels::Pixels = vec![0; vectors::MAX_VECTOR_BYTES + 1].into();
    assert!(vectors::read(None, Some(&originals::digest(&oversized)), Some(&oversized)).is_none());
    let guid = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
    for ext in ["png", "vec.json"] {
        let temp = folder.join(format!("{key}.{ext}.{guid:?}.tmp"));
        let other = folder.join(format!("{key}.{ext}.user.tmp"));
        std::fs::write(&temp, b"temporary").unwrap();
        std::fs::write(&other, b"user").unwrap();
        originals::prune(root, &[]);
        vectors::prune(root, &[]);
        assert!(!temp.exists(), "{temp:?}");
        assert!(other.exists());
    }
}
