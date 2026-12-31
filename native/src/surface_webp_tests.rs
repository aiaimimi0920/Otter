//! Real short-lived children and premultiplied pixels; small in-memory fixtures without user-image reads.
use super::*;
#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
#[path = "surface_webp_browser_tests.rs"]
mod browser;
#[path = "surface_webp_color_tests.rs"]
mod color;
#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
#[path = "surface_webp_exif_tests.rs"]
mod exif;
impl Image {
    pub(crate) fn webp_for_test() -> Vec<u8> {
        let mut bytes = Vec::new();
        image_webp::WebPEncoder::new(&mut bytes)
            .encode(
                &[255, 0, 0, 255, 0, 255, 0, 128],
                2,
                1,
                image_webp::ColorType::Rgba8,
            )
            .unwrap();
        bytes
    }
}
#[test]
fn surface_webp_child_lossless_alpha_and_wrong_mime() {
    let bytes = Image::webp_for_test();
    for mime in ["image/webp", "image/png"] {
        let image = Image::from_surface(&bytes, mime, None, || false).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(&*image.pixels, &[0, 0, 255, 255, 0, 128, 0, 128]);
    }
    // Cover every channel/alpha pair through the real worker, including opaque
    // and transparent fast paths. Transparent RGB is not preserved by WebP.
    let mut rgba = Vec::new();
    let mut expected = Vec::new();
    for a in 0..=255u8 {
        for r in 0..=255u8 {
            let (g, b) = (r.rotate_left(3), 255 - r);
            rgba.extend_from_slice(&[r, g, b, a]);
            let scale = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            expected.extend_from_slice(&[scale(b), scale(g), scale(r), a]);
        }
    }
    let mut encoded = Vec::new();
    image_webp::WebPEncoder::new(&mut encoded)
        .encode(&rgba, 256, 256, image_webp::ColorType::Rgba8)
        .unwrap();
    let image = Image::from_surface(&encoded, "image/webp", None, || false).unwrap();
    assert_eq!((image.width, image.height), (256, 256));
    for (i, (actual, expected)) in image.pixels.iter().zip(&expected).enumerate() {
        assert_eq!(actual, expected, "byte {i}");
    }
    assert_eq!(image.pixels.len(), expected.len());
}
#[test]
fn surface_webp_child_rgb_expands_in_place() {
    let mut bytes = Vec::new();
    image_webp::WebPEncoder::new(&mut bytes)
        .encode(&[255, 0, 0, 0, 255, 0], 2, 1, image_webp::ColorType::Rgb8)
        .unwrap();
    let image = Image::from_surface(&bytes, "image/webp", None, || false).unwrap();
    assert_eq!(&*image.pixels, &[0, 0, 255, 255, 0, 255, 0, 255]);
}
#[test]
fn surface_webp_preflight_rejects_truncated_size_duplicate_and_animation() {
    use crate::surface_webp_header::inspect;
    let bytes = Image::webp_for_test();
    assert_eq!(inspect(&bytes).unwrap(), (2, 1));
    for size in 0..bytes.len() {
        assert!(inspect(&bytes[..size]).is_err());
    }
    let mut duplicate = bytes.clone();
    duplicate.extend_from_slice(&bytes[12..]);
    let size = (duplicate.len() - 8) as u32;
    duplicate[4..8].copy_from_slice(&size.to_le_bytes());
    assert!(inspect(&duplicate).is_err());
    let mut animated = bytes.clone();
    animated.extend_from_slice(b"ANIM\x06\0\0\0\0\0\0\0\0\0");
    let size = (animated.len() - 8) as u32;
    animated[4..8].copy_from_slice(&size.to_le_bytes());
    assert!(inspect(&animated).is_err());
    let mut mismatch = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0".to_vec();
    mismatch.extend_from_slice(&[0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let chunk = bytes.windows(4).position(|v| v == b"VP8L").unwrap();
    mismatch.extend_from_slice(&bytes[chunk..]);
    let size = (mismatch.len() - 8) as u32;
    mismatch[4..8].copy_from_slice(&size.to_le_bytes());
    assert!(inspect(&mismatch).is_err());
}
#[test]
fn surface_webp_cancelled_before_or_during_pipe_never_returns_pixels() {
    let bytes = Image::webp_for_test();
    for stop in [1, 2, 3, 4] {
        let calls = std::cell::Cell::new(0);
        assert!(Image::from_surface(&bytes, "image/webp", None, || {
            calls.set(calls.get() + 1);
            calls.get() >= stop
        })
        .is_err());
    }
}
