//! Unit tests for adaptive frosted Beautify backdrop extraction, guardrails, and dithering.
use super::*;

fn solid_bgra(width: u32, height: u32, bgra: [u8; 4]) -> Pixels {
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..width as usize * height as usize {
        bytes.extend_from_slice(&bgra);
    }
    bytes.into()
}

fn four_quadrant_bgra(width: u32, height: u32) -> Pixels {
    let mut bytes = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let bgra = match (x < width / 2, y < height / 2) {
                (true, true) => [20, 20, 235, 255],
                (false, true) => [30, 215, 30, 255],
                (true, false) => [235, 45, 25, 255],
                (false, false) => [20, 225, 235, 255],
            };
            let idx = (y as usize * width as usize + x as usize) * 4;
            bytes[idx..idx + 4].copy_from_slice(&bgra);
        }
    }
    bytes.into()
}

#[test]
fn quadrant_source_diffuses_matching_dominant_hues_into_corners() {
    let source = four_quadrant_bgra(200, 140);
    let out = (320, 240);
    let backdrop = Backdrop::prepare(&source, (200, 140), out, || false).unwrap();
    let tl = backdrop.sample_rgb(6, 6, out);
    let tr = backdrop.sample_rgb(out.0 - 7, 6, out);
    let bl = backdrop.sample_rgb(6, out.1 - 7, out);
    let br = backdrop.sample_rgb(out.0 - 7, out.1 - 7, out);
    assert!(
        tl[0] > tl[1].saturating_add(40) && tl[0] > tl[2].saturating_add(40),
        "tl={tl:?}"
    );
    assert!(
        tr[1] > tr[0].saturating_add(40) && tr[1] > tr[2].saturating_add(40),
        "tr={tr:?}"
    );
    assert!(
        bl[2] > bl[0].saturating_add(40) && bl[2] > bl[1].saturating_add(40),
        "bl={bl:?}"
    );
    assert!(
        br[0] > br[2].saturating_add(40) && br[1] > br[2].saturating_add(40),
        "br={br:?}"
    );
}

#[test]
fn pure_black_and_pure_white_sources_respect_luma_guardrails() {
    let out = (160, 120);
    let black =
        Backdrop::prepare(&solid_bgra(64, 64, [0, 0, 0, 255]), (64, 64), out, || false).unwrap();
    let white = Backdrop::prepare(
        &solid_bgra(64, 64, [255, 255, 255, 255]),
        (64, 64),
        out,
        || false,
    )
    .unwrap();
    for (x, y) in [(0, 0), (80, 60), (159, 119)] {
        let dark = black.sample_rgb(x, y, out);
        let light = white.sample_rgb(x, y, out);
        assert!(
            dark.iter().all(|&c| c == 28),
            "black guardrail failed at ({x},{y}): {dark:?}"
        );
        assert!(
            light.iter().all(|&c| c == 227),
            "white guardrail failed at ({x},{y}): {light:?}"
        );
    }
}

#[test]
fn semi_transparent_interior_unpremultiplies_over_edge_luma_without_black_bleed() {
    let mut bytes = vec![0u8; 64 * 64 * 4];
    for y in 0..64 {
        for x in 0..64 {
            let idx = (y * 64 + x) * 4;
            let border = x < 8 || x >= 56 || y < 8 || y >= 56;
            if border {
                bytes[idx..idx + 4].copy_from_slice(&[200, 190, 180, 255]);
            } else {
                bytes[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    let source: Pixels = bytes.into();
    let out = (128, 128);
    let backdrop = Backdrop::prepare(&source, (64, 64), out, || false).unwrap();
    let center = backdrop.sample_rgb(64, 64, out);
    assert!(
        center.iter().all(|&c| c >= 150),
        "transparent cutout bled dark: {center:?}"
    );
}

#[test]
fn extreme_aspect_ratios_and_cancellation_and_dithering_are_stable() {
    let tall = solid_bgra(1, 2000, [140, 110, 90, 255]);
    let tall_bd = Backdrop::prepare(&tall, (1, 2000), (64, 640), || false).unwrap();
    assert_eq!(tall_bd.grid_size(), (24, 128));
    let wide = solid_bgra(2000, 1, [90, 130, 160, 255]);
    let wide_bd = Backdrop::prepare(&wide, (2000, 1), (640, 64), || false).unwrap();
    assert_eq!(wide_bd.grid_size(), (128, 24));
    assert_eq!(
        Backdrop::prepare(&tall, (1, 2000), (64, 640), || true).unwrap_err(),
        BlurError::Cancelled
    );
    assert_eq!(
        Backdrop::prepare(&tall, (1, 2000), (0, 640), || false).unwrap_err(),
        BlurError::InvalidInput
    );
    let a = tall_bd.sample_rgb(13, 27, (64, 640));
    let b = tall_bd.sample_rgb(13, 27, (64, 640));
    assert_eq!(a, b);
    let tiny = solid_bgra(2, 2, [120, 80, 200, 255]);
    let tiny_bd = Backdrop::prepare(&tiny, (2, 2), (48, 48), || false).unwrap();
    let p = tiny_bd.sample_rgb(24, 24, (48, 48));
    assert!(p[0] > p[1]);
    let clear = solid_bgra(1, 2000, [0; 4]);
    let backdrop = Backdrop::prepare(&clear, (1, 2000), (64, 640), || false).unwrap();
    assert_eq!(backdrop.sample_rgb(32, 320, (64, 640)), [128; 3]);
}

#[test]
fn downsampling_splits_fractional_pixel_coverage_evenly() {
    let source: Pixels = vec![0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255].into();
    let (cells, _lease) = downsample_area(&source, (3, 1), (2, 1), 0.5, &|| false).unwrap();
    for cell in cells {
        assert!(cell.into_iter().all(|c| (c - 1. / 3.).abs() < 1e-6));
    }
}
