//! Chrome-baseline element ranges and three anchors; compare independently drawn results through real SVG children.
use super::*;
use std::collections::HashMap;

#[test]
fn text_length_anchors_spans_and_paths_match_chrome_baselines() {
    let mut baselines: HashMap<&str, Image> = HashMap::new();
    for (case, actual_body, expected_body) in [
        (
            "case_0_start_text",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' text-anchor='start' textLength='80' lengthAdjust='spacing'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='100' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_1_start_tspan",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' text-anchor='start' ><tspan textLength='80' lengthAdjust='spacing'>FH</tspan></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='100' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_2_start_textpath",
            r###"<defs><path id='p' d='M0 40H240'/></defs><text font-family='Consolas' font-size='20' fill='red' text-anchor='start'><textPath href='#p' startOffset='20' textLength='80' lengthAdjust='spacing'>FH</textPath></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='100' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_3_middle_text",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='120' y='40' text-anchor='middle' textLength='80' lengthAdjust='spacing'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='80' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='160' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_4_middle_tspan",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='120' y='40' text-anchor='middle' ><tspan textLength='80' lengthAdjust='spacing'>FH</tspan></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='80' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='160' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_5_middle_textpath",
            r###"<defs><path id='p' d='M0 40H240'/></defs><text font-family='Consolas' font-size='20' fill='red' text-anchor='middle'><textPath href='#p' startOffset='120' textLength='80' lengthAdjust='spacing'>FH</textPath></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='80' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='160' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_6_end_text",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='200' y='40' text-anchor='end' textLength='80' lengthAdjust='spacing'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='120' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='200' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_7_end_tspan",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='200' y='40' text-anchor='end' ><tspan textLength='80' lengthAdjust='spacing'>FH</tspan></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='120' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='200' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_8_end_textpath",
            r###"<defs><path id='p' d='M0 40H240'/></defs><text font-family='Consolas' font-size='20' fill='red' text-anchor='end'><textPath href='#p' startOffset='200' textLength='80' lengthAdjust='spacing'>FH</textPath></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='120' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='200' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_9_single_glyph",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='80'>H</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>H</text>"###,
        ),
        (
            "case_10_scale_glyphs",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='43.984375' lengthAdjust='spacingAndGlyphs'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' transform='translate(20 40) scale(2 1)'>FH</text>"###,
        ),
        (
            "case_11_zero_spacing",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='0'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>FH</text>"###,
        ),
        (
            "case_12_zero_scale_glyphs",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='0' lengthAdjust='spacingAndGlyphs'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>FH</text>"###,
        ),
        (
            "case_13_nested_tspan",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='80'>F<tspan>H</tspan></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='100' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_14_colored_tspan",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='80'>F<tspan fill='blue'>H</tspan></text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>F</text><text font-family='Consolas' font-size='20' fill='blue' x='100' y='40' text-anchor='end'>H</text>"###,
        ),
        (
            "case_15_middle_scale_glyphs",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='100' y='40' text-anchor='middle' textLength='43.984375' lengthAdjust='spacingAndGlyphs'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' transform='translate(100 40) scale(2 1)' text-anchor='middle'>FH</text>"###,
        ),
        (
            "case_16_compressed_spacing",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40' textLength='15'>FH</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20 24.00390625' y='40'>FH</text>"###,
        ),
        (
            "case_17_trailing_glyph_after_tspan",
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'><tspan textLength='80'>FH</tspan>F</text>"###,
            r###"<text font-family='Consolas' font-size='20' fill='red' x='20' y='40'>F</text><text font-family='Consolas' font-size='20' fill='red' x='100' y='40' text-anchor='end'>H</text><text font-family='Consolas' font-size='20' fill='red' x='158.0078125' y='40'>F</text>"###,
        ),
    ] {
        let actual = decode(&svg("width='240' height='80'", actual_body)).unwrap();
        let expected = baselines
            .entry(expected_body)
            .or_insert_with(|| decode(&svg("width='240' height='80'", expected_body)).unwrap());
        super::assert_same_pixels(&actual, expected, case);
    }
}
