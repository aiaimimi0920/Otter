//! Inspect the production premultiplied source, not a desktop screenshot.
use super::*;
use neuro_mini_ui::theme::Preference;

#[test]
fn orb_star_and_hover_are_themed_inside_transparent_corners() {
    for mode in [Preference::Light, Preference::Dark] {
        skin::test_mode(mode);
        for dpi in [96, 144] {
            let side = dip_px(ORB_DIP, dpi);
            let center = side / 2;
            let mut buf = vec![255; (side * side * 4) as usize];
            for hover in [false, true] {
                let case = format!("{mode:?} @ {dpi} hover={hover}");
                rasterize_orb_argb(&mut buf, side, hover);
                let sample = |x, y| {
                    let i = ((y * side + x) * 4) as usize;
                    u32::from_le_bytes(buf[i..i + 4].try_into().unwrap())
                };
                assert_eq!(sample(0, 0), 0, "{case}");
                assert_eq!(
                    sample(center, center),
                    0xff000000 | skin::accent(),
                    "{case}"
                );
                let bg = if hover { skin::hot() } else { skin::panel() };
                assert_eq!(sample(center / 2, center / 2), 0xff000000 | bg, "{case}");
                assert!(
                    buf.chunks_exact(4)
                        .all(|p| p[..3].iter().all(|&c| c <= p[3])),
                    "{case}"
                );
            }
        }
    }
}
