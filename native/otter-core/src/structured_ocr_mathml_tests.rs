use super::*;

fn formula(latex: &str, mathml: Option<&str>, display: bool) -> Segment {
    Segment::Formula {
        latex: latex.to_owned(),
        mathml: mathml.map(str::to_owned),
        display,
    }
}

/// Check the protocol from the consumer's perspective, not against a hardcoded header length.
fn fragment(html: &str) -> &str {
    let offset = |name: &str| {
        let field = html.lines().find_map(|s| s.strip_prefix(name)).unwrap();
        assert_eq!(field.len(), 10, "{name}");
        field.parse::<usize>().unwrap()
    };
    let start = offset("StartHTML:");
    let end = offset("EndHTML:");
    let first = offset("StartFragment:");
    let last = offset("EndFragment:");
    assert!(html[start..first].starts_with("<html>"));
    assert!(html[start..first].ends_with("<!--StartFragment-->"));
    assert!(html[last..end].starts_with("<!--EndFragment-->"));
    assert!(html[last..end].ends_with("</html>"));
    assert_eq!(end, html.len());
    &html[first..last]
}

#[test]
fn complex_mathml_layout_and_attributes_pass_through_byte_for_byte() {
    let math = r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">
  <mstyle mathvariant="bold"><munderover><mo stretchy="true">∑</mo>
    <mi>i</mi><mi>n</mi></munderover><mspace width="1em"/>
    <mpadded width="+2em"><mfenced><menclose notation="box">
      <mtable columnalign="center center"><mtr>
        <mtd><mi>α</mi></mtd><mtd><mi>β</mi></mtd>
      </mtr></mtable>
    </menclose></mfenced></mpadded></mstyle>
</math>"#;
    let html = word_html(&[formula("fallback", Some(math), true)]);
    assert_eq!(fragment(&html), math);
    assert_eq!(standalone_mathml(&html), Some(math));
}

#[test]
fn missing_malformed_or_non_math_document_uses_latex_instead_of_losing_formula() {
    let expected = latex_to_mathml(r"\frac{1}{2}", false);
    for input in [
        None,
        Some("<math><mi>wrong</math>"),
        Some("<math><mi>missing close tag</mi>"),
        Some("<math><mi>&undefined;</mi></math>"),
        Some("<math><mi>α</mi></math><math></math>"),
        Some("<math><script>no</script></math>"),
        Some("<math><mi ONLOAD='no'>x</mi></math>"),
        Some("<math><annotation-xml><img src='remote'/></annotation-xml></math>"),
    ] {
        let html = word_html(&[formula(r"\frac{1}{2}", input, false)]);
        assert_eq!(fragment(&html), expected, "{input:?}");
        assert_eq!(standalone_mathml(&html), Some(expected.as_str()));
    }
}

#[test]
fn latex_presentation_preserves_roots_limits_variants_and_matrix_geometry() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "quadratic",
            r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}",
            &["mfrac", "msqrt", "msup", "±"],
        ),
        (
            "integral",
            r"\int_0^\infty e^{-x}\,\mathrm{d}x",
            &["msubsup", "∫", "∞", "msup", "normal"],
        ),
        (
            "greek",
            r"\alpha^{2}_{i} + \beta \geq \Delta",
            &["α", "β", "Δ", "≥", "msubsup"],
        ),
        (
            "sum",
            r"\sum_{k=1}^{n}\prod_{i=0}^k a_i",
            &["∑", "∏", "munderover", "msub"],
        ),
        (
            "limit",
            r"\lim_{x\to0}\frac{\sin x}{x}",
            &["munder", "→", "mfrac", "sin"],
        ),
        (
            "index",
            r"\sqrt[3]{\frac12}",
            &["mroot", "<mfrac><mn>1</mn><mn>2</mn></mfrac>"],
        ),
        (
            "style",
            r"\mathbf{x}\in\mathbb{R}\quad\mathcal{L}\text{a < b \& c}",
            &["bold", "double-struck", "script", "∈", "a &lt; b &amp; c"],
        ),
        ("fence", r"\left(\frac{1}{2}\right)", &["stretchy", "mfrac"]),
    ];
    for &(case, source, tokens) in cases {
        let xml = latex_to_mathml(source, true);
        assert!(math_fragment(&xml), "{case}: {xml}");
        assert!(xml.contains("display=\"block\""), "{case}: {xml}");
        for token in tokens {
            assert!(xml.contains(token), "{case} missing {token}: {xml}");
        }
    }
    for env in ["bmatrix", "pmatrix", "vmatrix", "matrix"] {
        let tex = format!(r"\begin{{{env}}}1&2\\3&\sqrt{{4}}\end{{{env}}}");
        let xml = latex_to_mathml(&tex, false);
        assert!(math_fragment(&xml), "{env}: {xml}");
        assert_eq!(xml.matches("<mtr>").count(), 2, "{env}: {xml}");
        assert_eq!(xml.matches("<mtd>").count(), 4, "{env}: {xml}");
        assert_eq!(xml.matches("<msqrt>").count(), 1, "{env}: {xml}");
    }
}

#[test]
fn cf_html_uses_byte_offsets_and_never_substitutes_one_formula_for_mixed_text() {
    let plain = " =中文😀 <>& \"' ";
    let text = Segment::Text(plain.into());
    let inline = formula("x^2", Some("<math><mi>x</mi></math>"), false);
    let block = formula(r"\sqrt{2}", None, true);
    let html = word_html(std::slice::from_ref(&text));
    assert_eq!(fragment(&html), " =中文😀 &lt;&gt;&amp; \"' ");
    assert_eq!(latex_text(std::slice::from_ref(&text)), plain);
    let only = word_html(std::slice::from_ref(&block));
    assert_eq!(standalone_mathml(&only), Some(fragment(&only)));
    assert!(fragment(&only).contains("<msqrt>"));
    let mixed = [
        text,
        inline.clone(),
        Segment::Text("和".into()),
        inline.clone(),
        Segment::Text("\n".into()),
        block,
    ];
    let output = word_html(&mixed);
    assert_eq!(
        fragment(&output),
        format!(
            "{}<math><mi>x</mi></math>和<math><mi>x</mi></math>\n{}",
            fragment(&html),
            fragment(&only)
        )
    );
    assert_eq!(
        latex_text(&mixed),
        format!("{plain}$x^2$和$x^2$\n$$\\sqrt{{2}}$$")
    );
    assert_eq!(standalone_mathml(&output), None);
    assert_eq!(
        standalone_mathml(&word_html(&[inline.clone(), inline])),
        None
    );
}

#[test]
fn unbalanced_or_excessively_nested_tex_stays_legible_and_bounded() {
    for bad in [
        r"\frac{<incomplete&}".into(),
        "{".repeat(10_000),
        r"\sqrt".repeat(10_000),
    ] {
        let xml = latex_to_mathml(&bad, false);
        let doc = Document::parse(&xml).unwrap();
        let text = doc.root_element().first_element_child().unwrap();
        assert_eq!(text.tag_name().name(), "mtext");
        assert_eq!(text.text(), Some(bad.as_str()));
    }
}
