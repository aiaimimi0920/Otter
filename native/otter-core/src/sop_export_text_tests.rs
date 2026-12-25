use super::*;
use crate::wave3_prefs::StepCropMode;

#[test]
fn sop_export_markdown_escapes_control_characters() {
    let mut doc = SopDocument::new("Deploy *v1* #prod");
    doc.push(
        "Click [Save](http://evil) <script>",
        "Note with `code` & |pipe|",
        "step-01.png",
        (640, 480),
        (10, 10),
        None,
        StepCropMode::Focus,
    );
    let md = export_markdown(&doc);
    assert!(md.starts_with("# Deploy \\*v1\\* \\#prod\n\n"));
    assert!(md.contains("## 1. Click \\[Save\\]\\(http://evil\\) \\<script\\>"));
    assert!(md.contains("Note with \\`code\\` & \\|pipe\\|"));
    assert!(md.contains("![Step 1](./assets/step-01.png)"));
}

#[test]
fn sop_export_html_escapes_xss_embeds_base64_and_has_zero_scripts_or_external_urls() {
    let mut doc = SopDocument::new("Guide <script>alert(1)</script> & \"quotes\"");
    doc.push(
        "Click 'Confirm' <img src=x onerror=alert(2)>",
        "Line & <tag>",
        "step-01.png",
        (640, 480),
        (10, 10),
        None,
        StepCropMode::Focus,
    );
    let fake_png = b"\x89PNG\r\n\x1a\nTEST";
    let html = export_single_html(&doc, &[fake_png]);
    assert!(!html.contains("<script"));
    assert!(!html.contains("http://"));
    assert!(!html.contains("https://"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(html.contains("&quot;quotes&quot;"));
    assert!(html.contains("&#39;Confirm&#39;"));
    assert!(html.contains("&lt;img src=x onerror=alert(2)&gt;"));
    assert!(html.contains(&format!(
        "data:image/png;base64,{}",
        base64_encode(fake_png)
    )));
    assert_eq!(base64_encode(b"Man"), "TWFu");
    assert_eq!(base64_encode(b"Ma"), "TWE=");
    assert_eq!(base64_encode(b"M"), "TQ==");
}

#[test]
fn sop_export_preserves_manual_line_breaks_and_disarms_input_in_headings_and_notes() {
    let mut doc = SopDocument::new("Guide\r\n# heading");
    doc.push(
        "Click\n---\n<img>",
        "1. Keep\r\n\r\n~~~\n+ next\n&amp;",
        "frame.png",
        (1, 1),
        (0, 0),
        None,
        StepCropMode::Full,
    )
    .unwrap();
    let md = export_markdown(&doc);
    assert!(md.starts_with("# Guide<br>\\# heading\n\n## 1. Click<br>\\-\\-\\-<br>\\<img\\>"));
    assert!(md.contains("1\\. Keep<br><br>\\~\\~\\~<br>\\+ next<br>\\&amp;"));
    assert_eq!(md.lines().filter(|s| s.starts_with("![")).count(), 1);
    let html = export_single_html(&doc, &[&[7]]);
    assert!(html.contains("<h2>Click\n---\n&lt;img&gt;</h2>"));
    assert!(html.contains("1. Keep\r\n\r\n~~~\n+ next\n&amp;amp;"));
    for css in [
        "overflow-wrap:anywhere",
        "white-space:pre-wrap",
        "min-width:0",
        "break-inside:avoid",
    ] {
        assert!(html.contains(css), "missing {css}");
    }
}

#[test]
fn sop_export_streams_large_assets_without_mid_uri_padding_or_partial_success() {
    let mut doc = SopDocument::new("Online? No.");
    for n in 1..=2 {
        doc.push(
            n.to_string(),
            "",
            "a.png",
            (1, 1),
            (0, 0),
            None,
            StepCropMode::Full,
        )
        .unwrap();
    }
    let png = vec![17; 24 * 1024 + 1];
    let mut output = Vec::new();
    write_single_html(&mut output, &doc, DisplayLanguage::English, |_| {
        Ok(png.as_slice())
    })
    .unwrap();
    let html = String::from_utf8(output).unwrap();
    assert!(html.contains("<html lang=\"en\">"));
    assert_eq!(
        html.matches(&format!("data:image/png;base64,{}\"", base64_encode(&png)))
            .count(),
        2
    );
    let mut partial = Vec::new();
    let err = write_single_html(&mut partial, &doc, DisplayLanguage::English, |idx| {
        if idx == 0 {
            Ok(png.as_slice())
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    })
    .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert!(!partial.ends_with(b"</html>\n"));
}
