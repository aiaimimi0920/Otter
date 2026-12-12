use super::*;
use crate::{
    desktop::{pin_print_raster, State},
    editor::Tool,
    stroke_style::Color,
    viewport::Point,
};
use std::io::Cursor;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

#[test]
fn loom_mcp_verified_handle_uses_checked_utf16_clipboard_sink() {
    use super::super::{clipboard, loom_mcp_push_dialog::copy_handle};
    use windows::Win32::Foundation::HWND;

    let handle = "@otter:ctx_9c4e71a8f012";
    let capture = |original, now, eligible| {
        clipboard::capture_extension_copy(|| unsafe {
            assert_eq!(
                copy_handle(HWND::default(), handle, original, || now, || eligible).is_ok(),
                original != 0 && original == now && eligible
            );
        })
    };
    assert_eq!(
        capture(5, 5, true),
        vec![handle.encode_utf16().chain([0]).collect::<Vec<_>>()]
    );
    assert!(capture(5, 6, true).is_empty());
    assert!(capture(5, 5, false).is_empty());
    assert!(capture(0, 0, true).is_empty());
}

fn redacted_sticker() -> State {
    let mut pixels = [226, 234, 241, 255].repeat(64 * 64);
    for y in 18..46 {
        for x in 18..46 {
            let at = 4 * (y * 64 + x);
            pixels[at..at + 4].copy_from_slice(&[17, 255, 0, 255]); // #00FF11
        }
    }
    let state = State::new(
        Some(Image {
            width: 64,
            height: 64,
            pixels: pixels.into(),
        }),
        true,
    )
    .unwrap();
    {
        let mut canvas = state.canvas.borrow_mut();
        assert!(canvas.select_solid_redact());
        let style = canvas
            .editor
            .style()
            .with_solid_mask(Some(Color(0, 0, 0)))
            .with_width(36.)
            .unwrap();
        canvas.editor.set_style(style);
        canvas
            .editor
            .begin(Tool::Mosaic, Point { x: 17., y: 32. })
            .unwrap();
        canvas.editor.extend(Point { x: 47., y: 32. }).unwrap();
    }
    assert!(
        Source::capture_display(&state).is_none(),
        "redaction draft must fail closed"
    );
    assert!(!super::super::pin_egress_shortcuts::eligible(&state));
    assert!(state.canvas.borrow_mut().editor.commit());
    assert!(super::super::pin_egress_shortcuts::eligible(&state));
    state
}

#[test]
fn loom_mcp_context_and_pin_print_never_emit_pixels_under_solid_redaction() {
    let state = redacted_sticker();
    let stop = AtomicBool::new(false);
    let (source, evidence) = Source::capture_display(&state).unwrap();
    let frozen = Frozen::capture(source, &stop).unwrap();
    let wire = protocol::Push {
        digest: frozen.digest,
        png: frozen.png,
        dimensions: frozen.dimensions,
        lease: otter_core::mcp_context_policy::ContextLeaseTtl::BurnOnRead,
        note: zeroize::Zeroizing::new(String::new()),
        ocr: None,
    }
    .encode("550e8400-e29b-41d4-a716-446655440000")
    .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&wire.body).unwrap();
    let encoded = body["pngBase64"].as_str().unwrap();
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut decoded).unwrap();
    assert!(!decoded.chunks_exact(4).any(|px| px == [0, 255, 17, 255]));
    assert_eq!(&decoded[(32 * 64 + 32) * 4..][..4], &[0, 0, 0, 255]);

    let flattened = Source::capture_display(&state)
        .unwrap()
        .0
        .compose(&stop)
        .unwrap();
    let rect = Rect {
        x: 0,
        y: 0,
        w: 64,
        h: 64,
    };
    let ink = pin_print_raster::paper_slice(&flattened, rect, false, &stop).unwrap();
    let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: 128,
        height: 128,
    })
    .unwrap();
    let target = Rect {
        w: 128,
        h: 128,
        ..rect
    };
    pin_print_raster::render_page_to_dc(dib.dc(), &ink, target, None, [0; 2], 300).unwrap();
    let mut printed = vec![0; 128 * 128 * 4];
    dib.copy_into(&mut printed).unwrap();
    assert!(!printed.chunks_exact(4).any(|p| p[..3] == [17, 255, 0]));
    assert_eq!(&printed[(64 * 128 + 64) * 4..][..3], &[0, 0, 0]);
    assert!(evidence.current(&state));
    assert!(state.canvas.borrow_mut().editor.undo());
    assert!(
        !evidence.current(&state),
        "new authorization required after edits"
    );
}

// Only the independent Loom test owns the disposable profile, ports and keys.
// No desktop discovery, real clipboard, or fallback to another service.
#[test]
#[ignore = "child of Loom otter_visual_native_joint_loopback"]
fn loom_visual_sender_joint() {
    use crate::{
        device_identity::Identity, device_request_cancel::Cancel,
        loom_local_connection::http::Local, loom_mcp_context_client::Target, loom_media_target,
        loom_remote_connection::Document,
    };
    use std::io::Read;
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Input {
        local_port: Option<u16>,
        remote_port: u16,
        loom_id: String,
        certificate: String,
        token: Option<String>,
        identity: serde_json::Value,
    }
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    std::io::stdin().take(16385).read_to_end(&mut raw).unwrap();
    assert!(raw.len() <= 16384);
    let input: Input = serde_json::from_slice(&raw).expect("joint fixture input");
    let profile = std::env::current_dir().unwrap().join("otter-mcp-joint");
    // Never reuse a profile even if the test was started in the wrong working directory.
    assert!(profile.canonicalize().is_err());
    std::fs::create_dir(&profile).unwrap();
    let identity = Identity::parse(&serde_json::to_vec(&input.identity).unwrap()).unwrap();
    std::fs::write(
        profile.join("device-identity.json"),
        identity.protected_document().unwrap(),
    )
    .unwrap();
    let document = Document {
        schema_version: 1,
        origin: format!("https://127.0.0.1:{}", input.remote_port),
        loom_id: input.loom_id.clone(),
        certificate_pem: format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            input.certificate
        ),
        device_id: Some(identity.device_id().unwrap().into()),
    };
    std::fs::write(
        profile.join("loom-remote.json"),
        serde_json::to_vec(&document).unwrap(),
    )
    .unwrap();
    let state = redacted_sticker();
    let (source, _) = Source::capture_display(&state).unwrap();
    let frame = Frozen::capture(source, &AtomicBool::new(false)).unwrap();
    let push = |note: &str| protocol::Push {
        digest: frame.digest.clone(),
        png: frame.png.clone(),
        dimensions: frame.dimensions,
        lease: otter_core::mcp_context_policy::ContextLeaseTtl::BurnOnRead,
        note: zeroize::Zeroizing::new(note.to_owned()),
        ocr: None,
    };
    let cancel = Cancel::new();
    let approved = push("local fixture");
    let handle = match (input.local_port, input.token) {
        (Some(port), Some(token)) => {
            let local = Local::new(loom_media_target::Target::new(
                format!("http://127.0.0.1:{port}"),
                Some(token),
            ))
            .unwrap();
            let wire = approved.encode(&protocol::request_id().unwrap()).unwrap();
            let response = local.visual_context(&wire.body, &cancel).unwrap();
            Some(
                protocol::receipt(
                    &response,
                    &input.loom_id,
                    &approved.digest,
                    approved.lease,
                    protocol::now().unwrap(),
                )
                .expect("valid local receipt"),
            )
        }
        (None, None) => None,
        _ => panic!("incomplete local fixture"),
    };
    let remote = Target::Remote(document)
        .send(&profile, push("remote fixture"), &cancel)
        .expect("pinned remote receipt");
    assert_ne!(handle.as_ref(), Some(&remote));
    println!(
        "OTTER_MCP_JOINT={}",
        serde_json::json!({
            "local": handle, "remote": remote, "digest": approved.digest
        })
    );
}

#[test]
fn loom_mcp_ocr_provenance_fails_closed_after_crop_mirror_or_base_swap() {
    use super::super::{extension_document, pin_egress_ocr};
    let image = || Image {
        width: 64,
        height: 64,
        pixels: [220, 230, 240, 255].repeat(64 * 64).into(),
    };
    let state = State::new(Some(image()), true).unwrap();
    let mut ocr = crate::unit_attachment_store::tests::attachment();
    ocr["payload"] = serde_json::json!({
        "fullText": "Worker pool",
        "sourceWidth": 64,
        "sourceHeight": 64,
    });
    let digest = crate::unit_attachment_json::digest(&ocr["payload"]);
    ocr["payloadDigest"] = serde_json::json!(digest);
    {
        let mut doc = state.extension_document.borrow_mut();
        doc.store = crate::unit_attachment_store::tests::store(vec![ocr]);
    }
    extension_document::observe(&state);
    {
        let mut doc = state.extension_document.borrow_mut();
        let revision = doc.revision().unwrap();
        doc.egress_ocr = pin_egress_ocr::Proof::capture(&state, &doc, revision);
        assert!(doc.egress_ocr.is_some());
    }
    assert_eq!(
        pin_egress_ocr::Proof::text(&state)
            .as_deref()
            .map(String::as_str),
        Some("Worker pool")
    );
    let shared = || super::super::pin_egress_shortcuts::shareable_ocr(&state);
    let policy = state.pin_interaction.get();
    assert_eq!(shared().as_deref().map(String::as_str), Some("Worker pool"));
    state
        .pin_interaction
        .set(otter_core::pin_interaction_policy::PinInteractionPolicy {
            force_redaction: true,
            ..policy
        });
    assert!(shared().is_none());
    assert!(
        pin_egress_ocr::Proof::text(&state).is_some(),
        "local review still needs OCR"
    );
    state.pin_interaction.set(policy);
    assert!(pin_egress_ocr::valid_ocr_text("clean\ntext\t1"));
    assert!(!pin_egress_ocr::valid_ocr_text("   \r\n\t "));
    assert!(!pin_egress_ocr::valid_ocr_text("bad\u{202e}bidi"));

    // Replacing base pixels with identical dimensions invalidates base identity immediately.
    state.canvas.borrow_mut().image = Some(image());
    assert!(pin_egress_ocr::Proof::text(&state).is_none());

    // Mirror/spotlight/crop states must also forbid OCR capture & export.
    let restored = crate::editor::Editor::default()
        .with_restored_mirror(crate::editor::MirrorState { x: true, y: false })
        .unwrap();
    state.canvas.borrow_mut().editor = restored;
    let doc = state.extension_document.borrow();
    let revision = doc.revision().unwrap();
    assert!(pin_egress_ocr::Proof::capture(&state, &doc, revision).is_none());
}
