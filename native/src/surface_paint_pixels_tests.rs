//! Real WIC/Direct2D pixels verify colors, alpha, inheritance, clipping, and parent/child/sibling paint order.
use super::*;
#[path = "surface_button_visual_tests.rs"]
mod button_visual;
#[path = "surface_pixels_fixture.rs"]
mod fixture;
#[path = "surface_scroll_pixels_tests.rs"]
mod scroll_pixels;
pub(super) use fixture::render as render_switches;
pub(super) const WIDTH: usize = 64;

#[test]
fn surface_controls_button_progress_divider_and_spacer_paint_expected_pixels() {
    let occluded = render_focus(br#"{"id":"root","type":"stack","children":[{"id":"button","type":"button","layout":{"width":64,"height":64}},{"id":"cover","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue"}}]}"#, true, Some("button"));
    assert!(occluded.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));
    let faded = render_focus(br#"{"id":"root","type":"view","style":{"opacity":0.5},"children":[{"id":"button","type":"button","layout":{"width":64,"height":64}}]}"#, true, Some("button"));
    assert!((127..=128).contains(&faded[32 * 4 + 3]));

    for disabled in [false, true] {
        let json = format!(
            r#"{{"id":"button","type":"button","props":{{"disabled":{disabled}}},"layout":{{"width":64,"height":64}}}}"#
        );
        let pixels = render_focus(json.as_bytes(), true, Some("button"));
        let pixel = &pixels[32 * 4..33 * 4];
        if disabled {
            assert_ne!(pixel, [56, 255, 217, 255]);
        } else {
            assert_eq!(pixel, [56, 255, 217, 255]);
        }
    }

    let empty = render(br#"{"id":"button","type":"button","layout":{"width":64,"height":64}}"#);
    let labeled = render(br#"{"id":"button","type":"button","props":{"label":"X"},"layout":{"width":64,"height":64}}"#);
    let pixel = |pixels: &[u8], x: usize, y: usize| {
        pixels[(y * WIDTH + x) * 4..(y * WIDTH + x + 1) * 4].to_vec()
    };
    assert_eq!(pixel(&empty, 32, 32), [32, 23, 17, 255]);
    assert_eq!(pixel(&empty, 0, 0), [0, 0, 0, 0]);
    assert_ne!(pixel(&empty, 32, 0), pixel(&empty, 32, 32));
    assert!(labeled
        .chunks_exact(4)
        .zip(empty.chunks_exact(4))
        .any(|(a, b)| a[0] > b[0] + 20 && a[1] > b[1] + 20));

    let hidden = render(
        br#"{"id":"root","type":"view","props":{"visible":false},"style":{"background":"red"}}"#,
    );
    assert!(hidden.iter().all(|value| *value == 0));
    let visible = render(br#"{"id":"root","type":"stack","style":{"background":"blue"},"children":[{"id":"hidden","type":"view","props":{"visible":false},"style":{"background":"red"}}]}"#);
    assert!(visible.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));

    for (value, left, right) in [(0., false, false), (0.5, true, false), (2., true, true)] {
        let json =
            format!(r#"{{"id":"root","type":"progress","props":{{"value":{value},"max":1}}}}"#);
        let pixels = render(json.as_bytes());
        for (x, active) in [(16, left), (48, right)] {
            assert_eq!(
                &pixels[(8 * WIDTH + x) * 4..(8 * WIDTH + x + 1) * 4],
                if active {
                    &[56, 255, 217, 255]
                } else {
                    &[32, 23, 17, 255]
                }
            );
        }
        assert_eq!(
            &pixels[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
            &[0, 0, 0, 0]
        );
    }

    let divider =
        render(br#"{"id":"root","type":"divider","style":{"opacity":0,"background":"red"}}"#);
    assert!(divider[..WIDTH * 4]
        .chunks_exact(4)
        .all(|p| p == [51, 43, 36, 255]));
    assert!(divider[WIDTH * 4..]
        .chunks_exact(4)
        .all(|p| p == [0, 0, 0, 0]));

    let spacer = render(br#"{"id":"root","type":"row","children":[{"id":"space","type":"spacer","style":{"background":"blue"}}]}"#);
    assert!(spacer.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));
}

#[test]
fn root_positioning_sizing_and_host_clip_paint_expected_pixels() {
    let anchored = render_scene(br#"{"id":"root","type":"view","layout":{"position":"absolute","left":8,"width":16,"top":8,"bottom":8,"height":"auto"},"style":{"background":"blue"}}"#, false);
    assert_eq!(
        &anchored[(4 * WIDTH + 16) * 4..(4 * WIDTH + 17) * 4],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        &anchored[(32 * WIDTH + 16) * 4..(32 * WIDTH + 17) * 4],
        &[255, 0, 0, 255]
    );
    assert_eq!(
        &anchored[(60 * WIDTH + 16) * 4..(60 * WIDTH + 17) * 4],
        &[0, 0, 0, 0]
    );

    let natural = render_scene(br#"{"id":"root","type":"view","style":{"background":"blue"},"children":[{"id":"child","type":"view","layout":{"width":8,"height":16}}]}"#, false);
    assert_eq!(
        &natural[(8 * WIDTH + 32) * 4..(8 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );
    assert_eq!(
        &natural[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[0, 0, 0, 0]
    );

    let positioned = render(br#"{"id":"root","type":"view","layout":{"position":"absolute","right":0,"bottom":0,"width":16,"height":16},"style":{"background":"blue"}}"#);
    assert_eq!(
        &positioned[(8 * WIDTH + 8) * 4..(8 * WIDTH + 9) * 4],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        &positioned[(56 * WIDTH + 56) * 4..(56 * WIDTH + 57) * 4],
        &[255, 0, 0, 255]
    );

    let explicit = render(br#"{"id":"root","type":"view","layout":{"width":32,"height":16},"style":{"background":"blue"}}"#);
    assert_eq!(
        &explicit[(8 * WIDTH + 8) * 4..(8 * WIDTH + 9) * 4],
        &[255, 0, 0, 255]
    );
    assert_eq!(
        &explicit[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[0, 0, 0, 0]
    );
}

#[test]
fn border_and_overflow_clipping_preserve_inner_radius_and_alpha() {
    for key in ["overflowX", "overflowY"] {
        let json = format!(
            r#"{{"id":"root","type":"view","children":[{{"id":"clip","type":"view","layout":{{"width":32,"height":32,"{key}":"hidden"}},"style":{{"borderRadius":16}},"children":[{{"id":"fill","type":"view","layout":{{"width":64,"height":64}},"style":{{"background":"blue"}}}}]}}]}}"#
        );
        let pixels = render(json.as_bytes());
        for (x, y) in [(1, 1), (40, 16), (16, 40)] {
            assert_eq!(
                &pixels[(y * WIDTH + x) * 4..(y * WIDTH + x + 1) * 4],
                &[0, 0, 0, 0]
            );
        }
        assert_eq!(
            &pixels[(16 * WIDTH + 16) * 4..(16 * WIDTH + 17) * 4],
            &[255, 0, 0, 255]
        );
    }

    let rect_clip = render(br#"{"id":"root","type":"view","layout":{"position":"relative","overflowX":"hidden","overflowY":"hidden"},"style":{"borderWidth":8,"borderColor":"red"},"children":[{"id":"fill","type":"view","layout":{"position":"absolute","left":0,"top":0,"width":64,"height":64},"style":{"background":"blue"}}]}"#);
    assert_eq!(
        &rect_clip[(32 * WIDTH + 60) * 4..(32 * WIDTH + 61) * 4],
        &[0, 0, 255, 255]
    );
    assert_eq!(
        &rect_clip[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );

    let rounded_clip = render(br#"{"id":"root","type":"view","layout":{"position":"relative","overflowX":"hidden","overflowY":"hidden"},"style":{"borderWidth":8,"borderRadius":24,"borderColor":"red"},"children":[{"id":"fill","type":"view","layout":{"position":"absolute","left":0,"top":0,"width":64,"height":64},"style":{"background":"blue"}}]}"#);
    assert_eq!(
        &rounded_clip[(10 * WIDTH + 10) * 4..(10 * WIDTH + 11) * 4],
        &[0, 0, 255, 255]
    );
    assert_eq!(
        &rounded_clip[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );

    let ring = render(br#"{"id":"root","type":"view","style":{"borderWidth":8,"color":"red"}}"#);
    assert_eq!(
        &ring[(32 * WIDTH + 2) * 4..(32 * WIDTH + 3) * 4],
        &[0, 0, 255, 255]
    );
    assert_eq!(
        &ring[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[0, 0, 0, 0]
    );

    let rounded_border = render(br#"{"id":"root","type":"view","style":{"borderWidth":8,"borderRadius":24,"borderColor":"red","background":"blue"}}"#);
    assert_eq!(
        &rounded_border[(WIDTH + 1) * 4..(WIDTH + 2) * 4],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        &rounded_border[(32 * WIDTH + 2) * 4..(32 * WIDTH + 3) * 4],
        &[0, 0, 255, 255]
    );
    assert_eq!(
        &rounded_border[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );

    let thick = render(br#"{"id":"root","type":"view","style":{"borderWidth":40,"borderColor":"rgba(255,0,0,0.5)"}}"#);
    for (x, y) in [(2, 2), (32, 32), (61, 61)] {
        let pixel = &thick[(y * WIDTH + x) * 4..(y * WIDTH + x + 1) * 4];
        assert_eq!(&pixel[..2], &[0, 0]);
        assert!((127..=128).contains(&pixel[2]));
        assert!((127..=128).contains(&pixel[3]));
    }

    let double_axis = render(br#"{"id":"root","type":"view","layout":{"overflowX":"hidden","overflowY":"hidden"},"style":{"borderRadius":"50%"},"children":[{"id":"fill","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue"}}]}"#);
    assert_eq!(
        &double_axis[(WIDTH + 1) * 4..(WIDTH + 2) * 4],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        &double_axis[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );

    let group_sibling = render(br#"{"id":"root","type":"stack","children":[{"id":"round","type":"view","layout":{"width":64,"height":64,"overflowX":"hidden","overflowY":"hidden"},"style":{"opacity":0.5,"borderRadius":32},"children":[{"id":"fill","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue"}}]},{"id":"sibling","type":"view","layout":{"width":16,"height":16},"style":{"background":"red"}}]}"#);
    assert_eq!(
        &group_sibling[(WIDTH + 1) * 4..(WIDTH + 2) * 4],
        &[0, 0, 255, 255]
    );
    let middle = &group_sibling[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4];
    assert!((127..=128).contains(&middle[0]));
    assert!((127..=128).contains(&middle[3]));
    assert_eq!(
        &group_sibling[(62 * WIDTH + 62) * 4..(62 * WIDTH + 63) * 4],
        &[0, 0, 0, 0]
    );
}

#[test]
fn rounded_background_units_and_inheritance_paint_expected_pixels() {
    let cqw = render(br#"{"id":"root","type":"column","children":[{"id":"parent","type":"column","layout":{"width":32,"height":64},"children":[{"id":"rounded","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue","borderRadius":"4cqw"}}]}]}"#);
    assert_eq!(
        &cqw[(2 * WIDTH + 2) * 4..(2 * WIDTH + 3) * 4],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        &cqw[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );

    let circle = render(
        br#"{"id":"root","type":"view","style":{"background":"blue","borderRadius":"50%"}}"#,
    );
    assert_eq!(&circle[(WIDTH + 1) * 4..(WIDTH + 2) * 4], &[0, 0, 0, 0]);
    assert_eq!(
        &circle[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );

    let ancestor_clip = render(br#"{"id":"root","type":"column","children":[{"id":"clip","type":"column","layout":{"width":32,"height":64,"overflowX":"hidden"},"children":[{"id":"circle","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue","borderRadius":"50%"}}]}]}"#);
    assert_eq!(
        &ancestor_clip[(4 * WIDTH + 30) * 4..(4 * WIDTH + 31) * 4],
        &[255, 0, 0, 255]
    );
    assert_eq!(
        &ancestor_clip[(32 * WIDTH + 40) * 4..(32 * WIDTH + 41) * 4],
        &[0, 0, 0, 0]
    );

    let unclipped_child = render(br#"{"id":"root","type":"stack","style":{"background":"blue","borderRadius":32},"children":[{"id":"cover","type":"view","layout":{"width":64,"height":64},"style":{"background":"red"}}]}"#);
    assert_eq!(
        &unclipped_child[(WIDTH + 1) * 4..(WIDTH + 2) * 4],
        &[0, 0, 255, 255]
    );

    let em_radius = render(br#"{"id":"root","type":"column","style":{"fontSize":32},"children":[{"id":"circle","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue","borderRadius":"1em"}}]}"#);
    assert_eq!(
        &em_radius[(8 * WIDTH + 8) * 4..(8 * WIDTH + 9) * 4],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        &em_radius[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4],
        &[255, 0, 0, 255]
    );
}

#[test]
fn opacity_color_inheritance_and_stacking_order_paint_expected_pixels() {
    for (value, visible) in [("2", true), ("-1", false), ("\"0\"", true)] {
        let scene = format!(
            r#"{{"id":"root","type":"view","style":{{"background":"blue","opacity":{value}}}}}"#
        );
        let pixels = render(scene.as_bytes());
        assert!(pixels.chunks_exact(4).all(|pixel| pixel
            == if visible {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 0, 0]
            }));
    }

    let group = render(br#"{"id":"root","type":"stack","style":{"opacity":0.5,"background":"red"},"children":[{"id":"cover","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue"}}]}"#);
    let pixel = &group[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4];
    assert!((127..=128).contains(&pixel[0]));
    assert_eq!(&pixel[1..3], &[0, 0]);
    assert!((127..=128).contains(&pixel[3]));

    let nested = render(br#"{"id":"root","type":"stack","style":{"opacity":0.5},"children":[{"id":"visible","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue","opacity":0.5}},{"id":"hidden","type":"view","style":{"opacity":0,"background":"red"},"children":[{"id":"opaque-child","type":"view","layout":{"width":64,"height":64},"style":{"background":"red","opacity":1}}]}]}"#);
    let nested_px = &nested[(32 * WIDTH + 32) * 4..(32 * WIDTH + 33) * 4];
    assert!((63..=65).contains(&nested_px[0]));
    assert_eq!(&nested_px[1..3], &[0, 0]);
    assert!((63..=65).contains(&nested_px[3]));

    let overflow = render(br#"{"id":"root","type":"column","children":[{"id":"group","type":"column","layout":{"width":16,"height":32},"style":{"opacity":0.5},"children":[{"id":"wide","type":"view","layout":{"width":64,"height":32},"style":{"background":"blue"}}]}]}"#);
    let over_px = &overflow[(8 * WIDTH + 32) * 4..(8 * WIDTH + 33) * 4];
    assert!((127..=128).contains(&over_px[0]));
    assert!((127..=128).contains(&over_px[3]));

    let current_color = render(br#"{"id":"root","type":"column","style":{"color":"red"},"children":[{"id":"a","type":"text","layout":{"width":64,"height":32},"props":{"text":"MMMM"},"style":{"color":"currentColor"}},{"id":"b","type":"text","layout":{"width":64,"height":32},"props":{"text":"MMMM"},"style":{"color":"blue"}}]}"#);
    assert!(current_color
        .chunks_exact(4)
        .take(WIDTH * 32)
        .any(|p| p[2] > 0 && p[1] == 0 && p[0] == 0));
    assert!(current_color
        .chunks_exact(4)
        .skip(WIDTH * 32)
        .any(|p| p[0] > 0 && p[1] == 0 && p[2] == 0));

    let covered = render(br#"{"id":"root","type":"stack","style":{"background":"red"},"children":[{"id":"text","type":"text","props":{"text":"MMMM"},"style":{"fontSize":40,"color":"green"}},{"id":"cover","type":"view","layout":{"width":64,"height":64},"style":{"background":"blue"}}]}"#);
    assert!(covered.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));

    let alpha_clip = render(br#"{"id":"root","type":"column","style":{"background":"blue"},"children":[{"id":"clip","type":"column","layout":{"width":16,"height":32,"overflowX":"hidden"},"children":[{"id":"fill","type":"view","layout":{"width":64,"height":32},"style":{"background":"rgba(255,0,0,0.5)"}}]}]}"#);
    let inside = &alpha_clip[(8 * WIDTH + 8) * 4..(8 * WIDTH + 9) * 4];
    assert!((127..=128).contains(&inside[0]));
    assert_eq!(inside[1], 0);
    assert!((127..=128).contains(&inside[2]));
    assert_eq!(inside[3], 255);
    assert_eq!(
        &alpha_clip[(8 * WIDTH + 24) * 4..(8 * WIDTH + 25) * 4],
        &[255, 0, 0, 255]
    );
}

pub(super) fn render(json: &[u8]) -> Vec<u8> {
    render_scene(json, true)
}
fn render_scene(json: &[u8], fixed_height: bool) -> Vec<u8> {
    render_focus(json, fixed_height, None)
}
fn render_focus(json: &[u8], fixed_height: bool, focus: Option<&str>) -> Vec<u8> {
    render_visual(
        json,
        fixed_height,
        crate::surface_button_visual::State {
            focus,
            ..Default::default()
        },
    )
}
fn render_visual(
    json: &[u8],
    fixed_height: bool,
    visual: crate::surface_button_visual::State<'_>,
) -> Vec<u8> {
    render_prepared(json, fixed_height, visual, |_| {})
}
fn render_prepared(
    json: &[u8],
    fixed_height: bool,
    visual: crate::surface_button_visual::State<'_>,
    prepare: impl FnOnce(&mut crate::surface_presentation::Presentation),
) -> Vec<u8> {
    fixture::render(json, fixed_height, visual, prepare, |_| None)
}
