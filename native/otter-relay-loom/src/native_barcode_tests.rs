//! Unit tests for offline `rxing` QR & 1D barcode decoding with synthetic generated images.
#![cfg_attr(not(test), allow(unused_imports, dead_code))]
use super::*;

pub fn render_qr_pbgra(text: &str, module_px: u32, quiet_px: u32) -> (u32, u32, Vec<u8>) {
    let code = qrcode::QrCode::new(text.as_bytes()).expect("encode qr");
    let modules = code.width() as u32;
    let size = modules * module_px + quiet_px * 2;
    let mut pixels = vec![255u8; (size * size * 4) as usize];
    for my in 0..modules {
        for mx in 0..modules {
            if code[(mx as usize, my as usize)] == qrcode::Color::Dark {
                for dy in 0..module_px {
                    for dx in 0..module_px {
                        let x = quiet_px + mx * module_px + dx;
                        let y = quiet_px + my * module_px + dy;
                        let i = ((y * size + x) * 4) as usize;
                        pixels[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
                    }
                }
            }
        }
    }
    (size, size, pixels)
}

/// Pure-Rust ISO/IEC 15417 Code 128C barcode encoding `"123456"` with mod-103 checksum and quiet zones.
fn render_code128_123456(bar_w: u32, height: u32) -> (u32, u32, Vec<u8>) {
    // Checksum: (105 + 1*12 + 2*34 + 3*56) % 103 = 353 % 103 = 44.
    let seq: &[&[u8]] = &[
        &[2, 1, 1, 2, 3, 2],    // Start C (105)
        &[1, 1, 2, 2, 3, 2],    // 12
        &[1, 3, 1, 1, 2, 3],    // 34
        &[3, 3, 1, 1, 2, 1],    // 56
        &[1, 3, 2, 1, 3, 1],    // check 44
        &[2, 3, 3, 1, 1, 1, 2], // Stop (106)
    ];
    let quiet = 16usize;
    let total_modules: usize = quiet * 2
        + seq
            .iter()
            .flat_map(|s| s.iter())
            .map(|&v| v as usize)
            .sum::<usize>();
    let w = (total_modules as u32) * bar_w;
    let mut pixels = vec![255u8; (w * height * 4) as usize];
    let mut mx = quiet;
    for sym in seq {
        let mut black = true;
        for &mw in *sym {
            if black {
                for dy in 16..height.saturating_sub(16) {
                    for x in mx..(mx + mw as usize) {
                        for dx in 0..bar_w as usize {
                            let px = x * bar_w as usize + dx;
                            let i = (dy as usize * w as usize + px) * 4;
                            pixels[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
                        }
                    }
                }
            }
            mx += mw as usize;
            black = !black;
        }
    }
    (w, height, pixels)
}

#[cfg(test)]
#[test]
fn decodes_synthetic_qr_and_marks_uri_inert() {
    let payload = "https://example.invalid/otter?w3=6";
    let (w, h, pixels) = render_qr_pbgra(payload, 6, 24);
    let cancel = AtomicBool::new(false);
    let codes = decode_codes(w, h, &pixels, &cancel);
    assert_eq!(codes.len(), 1, "codes={codes:?}");
    assert_eq!(codes[0].format, "QR_CODE");
    assert_eq!(codes[0].text, payload);
    assert!(codes[0].bounds.is_some());
    assert!(otter_core::native_ocr_codes::is_inert_uri(&codes[0].text));
    assert_eq!(
        decode_primary_qr(w, h, &pixels, &cancel).as_deref(),
        Some(payload)
    );
}

#[cfg(test)]
#[test]
fn quick_access_qr_offers_copyable_text_without_changing_raw_data() {
    let text = " x\0y\x1b[31m ";
    let (w, h, pixels) = render_qr_pbgra(text, 6, 24);
    let cancel = AtomicBool::new(false);
    assert_eq!(decode_codes(w, h, &pixels, &cancel)[0].text, text);
    assert_eq!(
        decode_primary_qr(w, h, &pixels, &cancel).as_deref(),
        Some(r" x\u0000y\u001b[31m ")
    );
}

#[cfg(test)]
#[test]
fn same_value_in_two_symbologies_keeps_qr_and_one_copy_line() {
    let (w, h, mut pixels) = render_code128_123456(3, 120);
    let (qw, qh, qr) = render_qr_pbgra("123456", 6, 24);
    pixels.resize((w * (h + qh) * 4) as usize, 255);
    for y in 0..qh {
        let dst = (((h + y) * w + (w - qw) / 2) * 4) as usize;
        pixels[dst..dst + (qw * 4) as usize]
            .copy_from_slice(&qr[(y * qw * 4) as usize..((y + 1) * qw * 4) as usize]);
    }
    let cancel = AtomicBool::new(false);
    let codes = decode_codes(w, h + qh, &pixels, &cancel);
    for format in ["QR_CODE", "CODE_128"] {
        assert!(
            codes
                .iter()
                .any(|c| c.format == format && c.text == "123456"),
            "{codes:?}"
        );
    }
    assert_eq!(
        decode_primary_qr(w, h + qh, &pixels, &cancel).as_deref(),
        Some("123456")
    );
    assert_eq!(
        otter_core::native_ocr_codes::merge_ocr_and_codes_text("", &codes),
        "123456"
    );
}

#[cfg(test)]
#[test]
#[cfg(feature = "barcode-multiple")]
fn qr_preview_and_duplicate_thumbnail_are_separate_targets_but_one_copy_line() {
    const SHARED: &str = "https://example.invalid/code/alpha";
    const OTHER: &str = "https://example.invalid/code/omega";
    // A browser-sized page with fractional module pitches before and after the 1600px scan.
    let (width, height) = (1817usize, 991usize);
    let mut pixels = vec![255u8; width * height * 4];
    let targets = [
        (1395, 119, 315, SHARED),
        (82, 685, 74, SHARED),
        (82, 818, 74, OTHER),
    ];
    for (left, top, edge, value) in targets {
        let code = qrcode::QrCode::new(value.as_bytes()).unwrap();
        let module = |v: usize| (2 * v + 1) * code.width() / (2 * edge);
        for y in 0..edge {
            for x in 0..edge {
                if code[(module(x), module(y))] == qrcode::Color::Dark {
                    let offset = ((top + y) * width + left + x) * 4;
                    pixels[offset..offset + 3].fill(0);
                }
            }
        }
    }
    let codes = decode_codes(
        width as u32,
        height as u32,
        &pixels,
        &AtomicBool::new(false),
    );
    assert_eq!(codes.len(), targets.len(), "{codes:?}");
    for (left, top, edge, value) in targets {
        let x = (left + edge / 2) as f32;
        let y = (top + edge / 2) as f32;
        let matching: Vec<_> = codes
            .iter()
            .filter(|c| {
                c.bounds
                    .is_some_and(|[l, t, w, h]| (l..l + w).contains(&x) && (t..t + h).contains(&y))
            })
            .collect();
        assert_eq!(matching.len(), 1, "({x}, {y}): {codes:?}");
        assert_eq!(matching[0].format, "QR_CODE");
        assert_eq!(matching[0].text, value);
    }
    let text = otter_core::native_ocr_codes::merge_ocr_and_codes_text("", &codes);
    assert_eq!(text.lines().count(), 2);
    for value in [SHARED, OTHER] {
        assert_eq!(text.lines().filter(|line| *line == value).count(), 1);
    }
}

#[cfg(test)]
#[test]
fn repeated_crops_match_but_padding_between_adjacent_codes_does_not() {
    let original = Some([80., 100., 86., 86.]);
    assert!(same_location(original, Some([82., 102., 82., 82.])));
    assert!(!same_location(original, Some([158., 100., 86., 86.])));
    assert!(!same_location(original, Some([80., 178., 86., 86.])));
    assert!(same_location(original, None));
}

#[cfg(test)]
#[test]
fn decodes_synthetic_code128_barcode() {
    let (w, h, pixels) = render_code128_123456(3, 120);
    let cancel = AtomicBool::new(false);
    let codes = decode_codes(w, h, &pixels, &cancel);
    assert!(
        codes
            .iter()
            .any(|c| c.format == "CODE_128" && c.text == "123456"),
        "expected CODE_128 123456, got {codes:?}"
    );
}

#[cfg(test)]
#[test]
fn handles_blank_invalid_cancelled_and_huge_4k_images_cleanly() {
    let active = AtomicBool::new(false);
    assert!(decode_codes(0, 0, &[], &active).is_empty());
    assert!(decode_codes(100, 100, &[255; 16], &active).is_empty());
    assert!(decode_codes(200, 200, &vec![255; 200 * 200 * 4], &active).is_empty());

    let cancelled = AtomicBool::new(true);
    let (w, h, qr) = render_qr_pbgra("cancel-test", 4, 16);
    assert!(decode_codes(w, h, &qr, &cancelled).is_empty());

    let (bw, bh) = (4096u32, 2160u32);
    let mut big = vec![255u8; (bw * bh * 4) as usize];
    let (qw, qh, qr_big) = render_qr_pbgra("OTTER-4K-QR", 12, 36);
    for y in 0..qh {
        let src = (y * qw * 4) as usize;
        let dst = (((y + 400) * bw + 600) * 4) as usize;
        big[dst..dst + (qw * 4) as usize].copy_from_slice(&qr_big[src..src + (qw * 4) as usize]);
    }
    let found = decode_codes(bw, bh, &big, &active);
    assert!(
        found.iter().any(|c| c.text == "OTTER-4K-QR"),
        "4K downscale decode missed QR: {found:?}"
    );
}
