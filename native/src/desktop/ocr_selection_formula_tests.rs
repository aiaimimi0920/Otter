//! Real hidden pin and TLS peer, but a per-thread capture instead of the user clipboard.
use super::*;
use crate::{
    desktop::{clipboard, silent_capture_toast as toast, workspace_window_fixture},
    extension_visual::structured::STRUCTURED_FORMULA,
    surface_clip::Rect,
    viewport::{Point, Viewport},
};
use extension_command_route::{FORMULA_SCAN, FORMULA_SELECTION};
use formula::CopyTarget;
fn data() -> Value {
    let (mut data, _) = crate::extension_visual::tests::formula_fixture(STRUCTURED_FORMULA);
    let mut scan = data["contributions"]["commands"][0].clone();
    scan["commandId"] = FORMULA_SCAN.into();
    scan["id"] = FORMULA_SCAN.into();
    data["contributions"]["commands"]
        .as_array_mut()
        .unwrap()
        .push(scan);
    data
}
unsafe fn fixture(data: &Value) -> Fixture {
    let f = Fixture::new(data);
    assert!(!formula::available(f.state()));
    f.state().authorization.borrow_mut().connected = true;
    assert!(formula::available(f.state()));
    f.state().canvas.borrow_mut().viewport = Viewport {
        origin: Point::default(),
        scale: 1.,
    };
    f
}
unsafe fn copy(f: &Fixture, target: CopyTarget) {
    let parts = ["原&", "x", "=", "?", "。"]
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            (
                t.to_owned(),
                Rect::from_box([10. + i as f32 * 6., 8.], [6., 10.]),
                false,
            )
        })
        .collect();
    formula::begin_copy(
        f.documents[0].window.0,
        f.state(),
        target,
        "原&x=?。".to_owned(),
        vec![Rect::from_box([10., 8.], [30., 10.])],
        parts,
        clipboard::formula_sequence(),
    )
    .unwrap();
    assert!(busy(f.state()) && f.state().canvas.borrow().formula_pending);
}
#[test]
fn ocr_selection_formula_plain_text_is_immediate_and_reserves_no_command() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let f = fixture(&data());
        for (target, t) in [
            (CopyTarget::Word, "正文 & 中文 <原样>。"),
            (CopyTarget::Latex, "https://example.com/?a=1&b=2"),
            (CopyTarget::Latex, "2026-12-30 价格 $100"),
        ] {
            let writes = clipboard::capture_formula_copy(37, || {
                formula::request(
                    f.documents[0].window.0,
                    f.state(),
                    target,
                    t.to_owned(),
                    vec![],
                )
                .unwrap()
            });
            assert_eq!(writes, [(t.to_string(), None)]);
            assert!(!busy(f.state()) && !f.state().canvas.borrow().formula_pending);
            assert_eq!(
                toast::test_title(),
                crate::ui_text::format1("toast-ocr-copied", "count", t.chars().count() as u32)
            );
        }
        toast::shutdown();
    });
}
#[test]
fn ocr_selection_formula_offline_uses_selected_text_and_never_requests_image_access() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let f = Fixture::new(&data());
        f.state().extensions.borrow_mut().snapshot = None;
        let source = "对于一般一元二次方程 ax² + bx + c = 0，判别式 Δ = b² − 4ac ≥ 0。";
        let expected =
            r"对于一般一元二次方程 $ax^{2} + bx + c = 0$，判别式 $\Delta = b^{2} - 4ac \geq 0$。";
        for (target, key) in [
            (CopyTarget::Word, "toast-formula-local-word"),
            (CopyTarget::Latex, "toast-formula-local-latex"),
        ] {
            let writes = clipboard::capture_formula_copy(37, || {
                formula::request(
                    f.documents[0].window.0,
                    f.state(),
                    target,
                    source.into(),
                    vec![],
                )
                .unwrap();
            });
            assert_eq!(writes.len(), 1);
            assert_eq!(writes[0].0, expected);
            if target == CopyTarget::Word {
                let html = writes[0].1.as_deref().unwrap();
                assert!(html.contains("对于一般一元二次方程 <math"));
                assert!(html.contains("<msup>"));
                assert_eq!(html.matches("<math ").count(), 2);
            } else {
                assert!(writes[0].1.is_none());
            }
            assert_eq!(toast::test_title(), crate::ui_text::text(key));
            assert!(!busy(f.state()) && !f.state().canvas.borrow().formula_pending);
        }
        toast::shutdown();
    });
}

#[test]
fn ocr_selection_formula_reuses_explicit_latex_even_with_an_authorized_model() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let f = fixture(&data());
        let area = Rect::from_box([10., 8.], [32., 18.]);
        for (text, body, display) in [
            (r"$$\frac{1}{x^2}$$", r"\frac{1}{x^2}", "block"),
            (
                r"$\frac{x_1}{\sqrt{y^2}}$",
                r"\frac{x_1}{\sqrt{y^2}}",
                "inline",
            ),
        ] {
            for target in [CopyTarget::Word, CopyTarget::Latex] {
                let writes = clipboard::capture_formula_copy(37, || {
                    formula::begin_copy(
                        f.documents[0].window.0,
                        f.state(),
                        target,
                        text.into(),
                        vec![area],
                        vec![(text.into(), area, true)],
                        37,
                    )
                    .unwrap();
                });
                assert!(!busy(f.state()) && !f.state().canvas.borrow().formula_pending);
                assert_eq!(writes.len(), 1);
                if target == CopyTarget::Latex {
                    assert_eq!(writes[0], (text.to_string(), None));
                    continue;
                }
                assert_eq!(writes[0].0, body);
                let html = writes[0].1.as_deref().unwrap();
                assert!(html.contains(&format!(r#"display="{display}""#)));
                assert!(html.contains("<mfrac>") && html.contains("<msup>"));
                if display == "inline" {
                    assert!(html.contains("<msub>") && html.contains("<msqrt>"));
                }
            }
        }
        toast::shutdown();
    });
}

#[test]
fn ocr_selection_formula_drops_late_results_after_edit_or_new_clipboard() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        for edited in [true, false] {
            let mut f = fixture(&data());
            let writes = clipboard::capture_formula_copy(37, || copy(&f, CopyTarget::Word));
            assert!(writes.is_empty());
            if edited {
                f.crop_source()
            }
            let writes = clipboard::capture_formula_copy(if edited { 37 } else { 38 }, || f.tick());
            assert!(writes.is_empty());
            assert_eq!(
                toast::test_title(),
                crate::ui_text::text("toast-formula-changed")
            );
            assert!(!busy(f.state()) && !f.state().canvas.borrow().formula_pending);
            toast::shutdown();
        }
    });
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Word,
    Latex,
    Scan,
    Timeout,
    WrongDimensions,
    NoMatch,
}
fn respond(p: &mut peer::Peer, case: Case) {
    use base64::Engine;
    let scan = case == Case::Scan;
    let cmd = if scan {
        FORMULA_SCAN
    } else {
        FORMULA_SELECTION
    };
    authorize(p, cmd, false);
    let r = peer::read(p);
    let call = &r["params"]["invocation"];
    assert_eq!(call["commandId"], cmd);
    let input = &call["input"];
    assert_eq!(input["sourceRevision"], 0);
    assert!(input.get("selectedText").is_none() && call.get("unitAttachments").is_none());
    let png = base64::engine::general_purpose::STANDARD
        .decode(
            r["params"]["resourceUploads"][0]["dataBase64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    let (w, h) = if scan { (64u32, 32u32) } else { (42, 22) };
    assert_eq!(&png[16..20], &w.to_be_bytes());
    assert_eq!(&png[20..24], &h.to_be_bytes());
    if scan {
        assert_eq!(input["priorRevision"], 0)
    } else {
        assert_eq!(
            input["boxes"],
            json!([{"left":6,"top":6,"width":30,"height":10}])
        )
    }
    let id = &call["requestId"];
    let mut reply = json!({"protocol":"loom.extension.v1","apiVersion":"1.0","requestId":id,"status":"succeeded"});
    if case == Case::Timeout {
        reply["status"] = "failed".into();
        reply["error"] = json!({"code":"timeout","message":"test timeout"});
    } else {
        let formulas = if case == Case::NoMatch {
            json!([])
        } else {
            json!([{"bounds":{"left":12,"top":6,"width":18,"height":10},"latex":"x=3","mathml":"<math><mi>x</mi><mo>=</mo><mn>3</mn></math>","display":false}])
        };
        let width = if case == Case::WrongDimensions {
            w + 1
        } else {
            w
        };
        reply["effects"] = json!([{"type":"attachment.upsert","payload":{
            "attachmentId":"neuro.official/ocr-structured.result","typeId":STRUCTURED_FORMULA,
            "schemaVersion":"1","revision":1,"priorRevision":0,"resourceRefs":[],
            "payload":{"sourceRevision":0,"sourceWidth":width,"sourceHeight":h,"formulas":formulas}}}]);
    }
    peer::send(p, peer::response(id, reply));
}
#[test]
fn ocr_selection_formula_scopes_png_rebuilds_mixed_text_and_falls_back_on_failure() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        for case in [
            Case::Word,
            Case::Latex,
            Case::Scan,
            Case::Timeout,
            Case::WrongDimensions,
            Case::NoMatch,
        ] {
            let data = data();
            let mut f = fixture(&data);
            let (identity, server) = peer::peer(move |p| {
                handshake(p, data);
                respond(p, case)
            });
            let writes = clipboard::capture_formula_copy(37, || {
                if case == Case::Scan {
                    formula::scan(f.documents[0].window.0, f.state()).unwrap()
                } else {
                    copy(
                        &f,
                        if case == Case::Latex {
                            CopyTarget::Latex
                        } else {
                            CopyTarget::Word
                        },
                    )
                }
                f.owner.process_with(&f.documents, &Default::default(), || {
                    Source::Fixed(identity)
                });
                f.finish();
            });
            server.join().unwrap();
            assert!(!f.state().canvas.borrow().formula_pending);
            assert_eq!(
                f.state().extension_document.borrow().store.items().len(),
                usize::from(case == Case::Scan),
                "{case:?}"
            );
            match case {
                Case::Word => {
                    assert_eq!(writes.len(), 1);
                    assert_eq!(writes[0].0, "原&$x=3$。");
                    assert!(writes[0]
                        .1
                        .as_deref()
                        .unwrap()
                        .contains("原&amp;<math><mi>x</mi><mo>=</mo><mn>3</mn></math>。"));
                }
                Case::Latex => assert_eq!(writes, [("原&$x=3$。".into(), None)]),
                Case::Scan => {
                    assert!(writes.is_empty());
                    let overlap = Rect::from_box([13., 7.], [4., 5.]);
                    let prose = Rect::from_box([38., 7.], [5., 5.]);
                    assert!(formula::scanned_formula(f.state(), &[overlap]));
                    assert!(!formula::scanned_formula(f.state(), &[prose]));
                    assert_eq!(
                        toast::test_title(),
                        crate::ui_text::format1("toast-formula-scan", "count", 1u32)
                    );
                    // A valid local scan beats garbled glyphs even after disconnect.
                    f.state().authorization.borrow_mut().connected = false;
                    f.state().extensions.borrow_mut().snapshot = None;
                    let parts = [("原&", 6., 6.), ("?", 12., 18.), ("。", 30., 6.)]
                        .map(|(s, x, w)| (s.to_owned(), Rect::from_box([x, 6.], [w, 10.]), false));
                    let writes = clipboard::capture_formula_copy(37, || {
                        formula::begin_copy(
                            f.documents[0].window.0,
                            f.state(),
                            CopyTarget::Word,
                            "原&?。".into(),
                            vec![Rect::from_box([6., 6.], [30., 10.])],
                            parts.into(),
                            37,
                        )
                        .unwrap();
                    });
                    assert!(!busy(f.state()));
                    assert_eq!(writes.len(), 1);
                    assert_eq!(writes[0].0, "原&$x=3$。");
                    assert!(writes[0]
                        .1
                        .as_deref()
                        .unwrap()
                        .contains("原&amp;<math><mi>x</mi><mo>=</mo><mn>3</mn></math>。"));
                    let writes = clipboard::capture_formula_copy(38, || {
                        formula::begin_copy(
                            f.documents[0].window.0,
                            f.state(),
                            CopyTarget::Latex,
                            "?".into(),
                            vec![overlap],
                            vec![("?".into(), overlap, false)],
                            38,
                        )
                        .unwrap();
                    });
                    assert_eq!(writes, [("?".to_owned(), None)]);
                }
                _ => {
                    assert_eq!(writes, [("原&x=?。".into(), None)], "{case:?}");
                    assert_eq!(
                        toast::test_title(),
                        crate::ui_text::text("toast-formula-fallback")
                    );
                }
            }
            toast::shutdown();
        }
    });
}
