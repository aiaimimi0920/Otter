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
