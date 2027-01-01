//! Browser pixel baselines and real SVG worker regressions without bypassing production admission or font brokers.
use std::collections::HashMap;

#[test]
fn nested_and_sibling_textlength_scales_match_browser_baselines() {
    let mut baselines: HashMap<&str, super::Image> = HashMap::new();
    for (case, actual_svg, expected_svg) in [
        (
            "scale_child_two_leaves",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs'>H<tspan>I</tspan></tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(2.7780792073712255 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(44.43841552734375 40) scale(2.2735346358792183 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(100 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(155.56158447265625 40) scale(2.7780792073712255 1)'>F</text></svg>"###,
        ),
        (
            "scale_child_dx_zero",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs' dx='0 0'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(2.7780792073712255 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(44.43841552734375 40) scale(2.2735346358792183 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(100 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(155.56158447265625 40) scale(2.7780792073712255 1)'>F</text></svg>"###,
        ),
        (
            "scale_child_rotate_zero",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs' rotate='0 0'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(2.7780792073712255 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(44.43841552734375 40) scale(2.2735346358792183 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(100 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(155.56158447265625 40) scale(2.7780792073712255 1)'>F</text></svg>"###,
        ),
        (
            "scale_parent_spacing_child",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(2 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(37.59375 40) scale(1 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(100 40) scale(1 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(162.40625 40) scale(2 1)'>F</text></svg>"###,
        ),
        (
            "spacing_parent_scale_child",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(1 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(80 40) scale(2.2735337685945827 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(151.203125 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(171.203125 40) scale(1 1)'>F</text></svg>"###,
        ),
        (
            "scale_both",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(2.7780792073712255 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(44.43841552734375 40) scale(2.2735346358792183 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(64.43841552734375 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(155.56158447265625 40) scale(2.7780792073712255 1)'>F</text></svg>"###,
        ),
        (
            "scale_child_tail",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(1 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(28.796876907348633 40) scale(2.2735344190580595 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(48.796875 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(68.796875 40) scale(1 1)'>F</text></svg>"###,
        ),
        (
            "scale_both_middle",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='150' y='40' text-anchor='middle' textLength='160' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(70 40) scale(2.7780800746558616 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(94.43841552734375 40) scale(2.2735346358792183 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(114.43841552734375 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(205.56155395507812 40) scale(2.7780792073712255 1)'>F</text></svg>"###,
        ),
        (
            "scale_compress",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='20' lengthAdjust='spacingAndGlyphs'>F<tspan textLength='40' lengthAdjust='spacingAndGlyphs'>HI</tspan>F</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(0.3472599009214032 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(23.054800033569336 40) scale(2.2735344190580595 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(43.0547981262207 40) scale(2.2735346358792183 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(36.94519805908203 40) scale(0.3472599009214032 1)'>F</text></svg>"###,
        ),
        (
            "scale_siblings",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Consolas' font-size='16' fill='red'><text x='20' y='40' textLength='160'><tspan textLength='40' lengthAdjust='spacingAndGlyphs'>FH</tspan><tspan textLength='30' lengthAdjust='spacingAndGlyphs'>IF</tspan></text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Consolas' font-size='16' fill='red' transform='translate(20 40) scale(2.2735346358792183 1)'>F</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(130.00001525878906 40) scale(2.2735346358792183 1)'>H</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(150 40) scale(1.7051509769094138 1)'>I</text><text font-family='Consolas' font-size='16' fill='red' transform='translate(254.99998474121094 40) scale(1.7051527114786855 1)'>F</text></svg>"###,
        ),
    ] {
        let actual = super::decode(actual_svg).unwrap();
        let expected = baselines
            .entry(expected_svg)
            .or_insert_with(|| super::decode(expected_svg).unwrap());
        super::assert_same_pixels(&actual, expected, case);
    }
}
