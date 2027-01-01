//! Browser pixel baselines and real SVG worker regressions without bypassing production admission or font brokers.
#[test]
fn mixed_bidi_textlength_matches_browser_baselines() {
    for (case, actual_svg, expected_svg) in [
        (
            "mixed_ltr_natural",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Arial' font-size='32' fill='red'><text x='150' y='50' direction='ltr' >FאבH</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Arial' font-size='32' fill='red' transform='translate(150 50) scale(1 1)'>F</text><text font-family='Arial' font-size='32' fill='red' transform='translate(186.890625 50) scale(1 1)'>א</text><text font-family='Arial' font-size='32' fill='red' transform='translate(169.546875 50) scale(1 1)'>ב</text><text font-family='Arial' font-size='32' fill='red' transform='translate(204.90625 50) scale(1 1)'>H</text></svg>"###,
        ),
        (
            "mixed_ltr_spacing",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Arial' font-size='32' fill='red'><text x='150' y='50' direction='ltr' textLength='120' lengthAdjust='spacing'>FאבH</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Arial' font-size='32' fill='red' transform='translate(150 50) scale(1 1)'>F</text><text font-family='Arial' font-size='32' fill='red' transform='translate(214.88021850585938 50) scale(1 1)'>א</text><text font-family='Arial' font-size='32' fill='red' transform='translate(183.5416717529297 50) scale(1 1)'>ב</text><text font-family='Arial' font-size='32' fill='red' transform='translate(246.890625 50) scale(1 1)'>H</text></svg>"###,
        ),
        (
            "mixed_ltr_spacingandglyphs",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Arial' font-size='32' fill='red'><text x='150' y='50' direction='ltr' textLength='120' lengthAdjust='spacingAndGlyphs'>FאבH</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Arial' font-size='32' fill='red' transform='translate(150 50) scale(1.5381538519184652 1)'>F</text><text font-family='Arial' font-size='32' fill='red' transform='translate(206.74342346191406 50) scale(1.5381536955225499 1)'>א</text><text font-family='Arial' font-size='32' fill='red' transform='translate(180.0660858154297 50) scale(1.5381528012387387 1)'>ב</text><text font-family='Arial' font-size='32' fill='red' transform='translate(234.45423889160156 50) scale(1.538151966066599 1)'>H</text></svg>"###,
        ),
        (
            "mixed_rtl_natural",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Arial' font-size='32' fill='red'><text x='150' y='50' direction='rtl' >FאבH</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Arial' font-size='32' fill='red' transform='translate(130.453125 50) scale(1 1)'>F</text><text font-family='Arial' font-size='32' fill='red' transform='translate(112.4375 50) scale(1 1)'>א</text><text font-family='Arial' font-size='32' fill='red' transform='translate(95.09375 50) scale(1 1)'>ב</text><text font-family='Arial' font-size='32' fill='red' transform='translate(71.984375 50) scale(1 1)'>H</text></svg>"###,
        ),
        (
            "mixed_rtl_spacing",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Arial' font-size='32' fill='red'><text x='150' y='50' direction='rtl' textLength='120' lengthAdjust='spacing'>FאבH</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Arial' font-size='32' fill='red' transform='translate(130.453125 50) scale(1 1)'>F</text><text font-family='Arial' font-size='32' fill='red' transform='translate(98.44271087646484 50) scale(1 1)'>א</text><text font-family='Arial' font-size='32' fill='red' transform='translate(67.10417175292969 50) scale(1 1)'>ב</text><text font-family='Arial' font-size='32' fill='red' transform='translate(30 50) scale(1 1)'>H</text></svg>"###,
        ),
        (
            "mixed_rtl_spacingandglyphs",
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><g font-family='Arial' font-size='32' fill='red'><text x='150' y='50' direction='rtl' textLength='120' lengthAdjust='spacingAndGlyphs'>FאבH</text></g></svg>"###,
            r###"<svg xmlns='http://www.w3.org/2000/svg' width='300' height='80'><text font-family='Arial' font-size='32' fill='red' transform='translate(119.93391418457031 50) scale(1.5381530712929656 1)'>F</text><text font-family='Arial' font-size='32' fill='red' transform='translate(92.22312927246094 50) scale(1.538153272034909 1)'>א</text><text font-family='Arial' font-size='32' fill='red' transform='translate(65.5457763671875 50) scale(1.5381536810247747 1)'>ב</text><text font-family='Arial' font-size='32' fill='red' transform='translate(30.0000057220459 50) scale(1.5381533691736393 1)'>H</text></svg>"###,
        ),
    ] {
        let actual = super::decode(actual_svg).unwrap();
        let expected = super::decode(expected_svg).unwrap();
        super::assert_same_pixels(&actual, &expected, case);
    }
}
