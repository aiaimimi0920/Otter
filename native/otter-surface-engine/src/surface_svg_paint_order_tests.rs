//! Browser-verified explicit-layering equivalence through production admission and real Job children.
use std::collections::HashMap;

#[test]
fn paint_order_partial_tokens_and_normal_match_explicit_completion() {
    let mut baselines: HashMap<&str, super::Image> = HashMap::new();
    let wrap = |order: &str| {
        super::svg(
            "width='80' height='64'",
            &format!(
                "<defs><marker id='m' markerUnits='userSpaceOnUse' markerWidth='12' markerHeight='12' refX='6' refY='6'><rect width='12' height='12' fill='blue'/></marker></defs><path d='M12 12H48V40' stroke-width='8' fill='red' stroke='lime' marker-start='url(#m)' marker-mid='url(#m)' marker-end='url(#m)' paint-order='{order}'/>"
            ),
        )
    };
    for (short, full) in [
        ("normal", "fill stroke markers"),
        ("fill", "fill stroke markers"),
        ("stroke", "stroke fill markers"),
        ("markers", "markers fill stroke"),
        ("fill stroke", "fill stroke markers"),
        ("fill markers", "fill markers stroke"),
        ("stroke fill", "stroke fill markers"),
        ("stroke markers", "stroke markers fill"),
        ("markers fill", "markers fill stroke"),
        ("markers stroke", "markers stroke fill"),
        ("  stroke &#x9; markers &#xA; fill  ", "stroke markers fill"),
    ] {
        let actual = super::decode(&wrap(short)).unwrap();
        let expected = baselines
            .entry(full)
            .or_insert_with(|| super::decode(&wrap(full)).unwrap());
        assert_eq!(actual.pixels, expected.pixels, "{short}");
    }
}

#[test]
fn paint_order_invalid_tokens_fail_closed_and_worker_recovers() {
    for order in [
        "",
        " ",
        "none",
        "inherit",
        "Fill",
        "stroke,fill",
        "fill fill",
        "markers stroke markers",
        "normal fill",
        "fill normal",
        "normal normal",
        "fill stroke markers extra",
        "fillstroke",
        "fill&#xA0;stroke",
    ] {
        let source = super::svg(
            "width='80' height='64'",
            &format!("<path d='M12 12H48V40' paint-order='{order}'/>"),
        );
        assert!(super::decode(&source).is_err(), "accepted {order}");
    }
    assert!(super::decode(&super::svg(
        "width='2' height='2'",
        "<rect width='2' height='2' style='paint-order:stroke'/>"
    ))
    .is_err());
    let image = super::decode(&super::svg(
        "width='2' height='2'",
        "<rect width='2' height='2' fill='red' paint-order='normal'/>",
    ))
    .unwrap();
    assert_eq!(&*image.pixels, &[0, 0, 255, 255].repeat(4));
}

#[test]
fn paint_order_permutations_match_explicit_layer_decomposition() {
    let defs = "<defs><marker id='m' markerUnits='userSpaceOnUse' markerWidth='12' markerHeight='12' refX='6' refY='6'><rect width='12' height='12' fill='blue'/></marker></defs>";
    let fill_layer = "<path d='M12 12H48V40' stroke-width='8' fill='red' stroke='none'/>";
    let stroke_layer = "<path d='M12 12H48V40' stroke-width='8' fill='none' stroke='lime'/>";
    let marker_layer = "<rect x='6' y='6' width='12' height='12' fill='blue'/><rect x='42' y='6' width='12' height='12' fill='blue'/><rect x='42' y='34' width='12' height='12' fill='blue'/>";
    let text_fill = "<text x='20' y='48' font-family='Consolas' font-size='40' stroke-width='8' fill='red' stroke='none'>H</text>";
    let text_stroke = "<text x='20' y='48' font-family='Consolas' font-size='40' stroke-width='8' fill='none' stroke='lime'>H</text>";
    let text_fill_first = super::decode(&super::svg(
        "width='80' height='64'",
        &format!("{text_fill}{text_stroke}"),
    ))
    .unwrap();
    let text_stroke_first = super::decode(&super::svg(
        "width='80' height='64'",
        &format!("{text_stroke}{text_fill}"),
    ))
    .unwrap();

    for (order, layers, fill_before_stroke) in [
        (
            "fill stroke markers",
            [fill_layer, stroke_layer, marker_layer],
            true,
        ),
        (
            "fill markers stroke",
            [fill_layer, marker_layer, stroke_layer],
            true,
        ),
        (
            "stroke fill markers",
            [stroke_layer, fill_layer, marker_layer],
            false,
        ),
        (
            "stroke markers fill",
            [stroke_layer, marker_layer, fill_layer],
            false,
        ),
        (
            "markers fill stroke",
            [marker_layer, fill_layer, stroke_layer],
            true,
        ),
        (
            "markers stroke fill",
            [marker_layer, stroke_layer, fill_layer],
            false,
        ),
    ] {
        let joined = layers.concat();
        let expected_plain = super::decode(&super::svg(
            "width='80' height='64'",
            &format!("<g>{joined}</g>"),
        ))
        .unwrap();
        let expected_opacity = super::decode(&super::svg(
            "width='80' height='64'",
            &format!("<g opacity='0.5'>{joined}</g>"),
        ))
        .unwrap();

        for (label, body, expected) in [
            (
                "path",
                format!("{defs}<path d='M12 12H48V40' stroke-width='8' paint-order='{order}' fill='red' stroke='lime' marker-start='url(#m)' marker-mid='url(#m)' marker-end='url(#m)'/>"),
                &expected_plain,
            ),
            (
                "opacity",
                format!("{defs}<path d='M12 12H48V40' stroke-width='8' paint-order='{order}' opacity='0.5' fill='red' stroke='lime' marker-start='url(#m)' marker-mid='url(#m)' marker-end='url(#m)'/>"),
                &expected_opacity,
            ),
            (
                "inherited",
                format!("{defs}<g paint-order='{order}'><path d='M12 12H48V40' stroke-width='8' fill='red' stroke='lime' marker-start='url(#m)' marker-mid='url(#m)' marker-end='url(#m)'/></g>"),
                &expected_plain,
            ),
            (
                "text",
                format!("<text x='20' y='48' font-family='Consolas' font-size='40' stroke-width='8' paint-order='{order}' fill='red' stroke='lime'>H</text>"),
                if fill_before_stroke { &text_fill_first } else { &text_stroke_first },
            ),
        ] {
            let actual = super::decode(&super::svg("width='80' height='64'", &body)).unwrap();
            assert_eq!((actual.width, actual.height), (80, 64), "{label}:{order}");
            assert!(expected.pixels.chunks_exact(4).any(|pixel| pixel[3] != 0), "{label}:{order}");
            assert_eq!(actual.pixels, expected.pixels, "{label}:{order}");
        }
    }
}
