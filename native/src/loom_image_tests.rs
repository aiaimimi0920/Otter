//! Synthetic wire tests, not evidence that a Gateway or model supports the tools.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub(super) fn caps() -> Capabilities {
    serde_json::from_value(json!({
        "version":1,"configId":"a".repeat(64),"channel":"gateway1",
        "baseUrl":"http://127.0.0.1:4200","model":"test-image","authorized":true,
        "configured":true,"polishModel":"",
        "timeoutSeconds":120,"verification":"unverified","limits":{
            "maxReferences":4,"maxSide":4096,"maxImageBytes":12582912,
            "maxInputBytes":25165824,"maxOutputBytes":33554432,"formats":["png"],
            "maxLayers":6,"maxPromptBytes":4096,"maxDecodedBytes":268435456
        }
    }))
    .unwrap()
}
fn image(pixels: [u8; 8]) -> Image {
    Image {
        width: 2,
        height: 1,
        pixels: Pixels::from(pixels.to_vec()),
    }
}
fn input(kind: Kind) -> Input {
    Input {
        image: image([7, 11, 12, 255, 17, 18, 19, 255]),
        references: Vec::new(),
        kind,
        prompt: Zeroizing::new("Change the cup".to_string()),
        mask: (kind == Kind::Mask).then(|| Pixels::from(vec![0, 0, 0, 0, 0, 0, 0, 255])),
        reviewed: false,
    }
}
fn asset(_role: &str, order: usize, color: [u8; 8]) -> Value {
    let mut bytes = Vec::new();
    encode::png(&image(color), &mut bytes, false, &Cancel::new()).unwrap();
    json!({"width":2,"height":1,"hasAlpha":color[3]==0 || color[7]==0,
        "opaque":color[3]==255 && color[7]==255,"order":order,
        "sha256":format!("{:x}",Sha256::digest(&bytes)),"png":STANDARD.encode(&bytes)})
}
fn reply(images: &[Value]) -> Value {
    json!({"version":1,"requestId":"test","state":"succeeded","result":{
        "model":"test-image","images":images}})
}
fn render(request: &Input, status: &Value) -> Result<Candidate> {
    let bytes = serde_json::to_vec(status).unwrap();
    let output = result::parse(&bytes, "test")?.unwrap();
    let cancel = Cancel::new();
    crate::ai_flow_verify::legacy(request.clone(), &cancel, |raw| {
        result::decode(&raw, &caps(), output, &cancel)
    })
}

#[test]
fn identity_permission_and_image_limits_fail_closed_before_encoding() {
    let mut caps = caps();
    assert_eq!(caps.validate(), Ok(()));
    caps.authorized = false;
    assert_eq!(caps.validate(), Err(Fault::Denied));
    caps.authorized = true;
    caps.base_url = Some("https://user:pass@example.com".into());
    assert_eq!(caps.validate(), Err(Fault::Invalid));
    caps.base_url = Some("https://example.com".into());
    let mut request = input(Kind::Mask);
    request.references.push(request.image.clone());
    caps.operations.retain(|op| *op != Kind::Reference);
    assert!(matches!(
        request.encode(&caps, "id", &Cancel::new()),
        Err(Fault::Invalid)
    ));
    request.references.clear();
    caps.limits.max_decoded_bytes = 15;
    assert!(matches!(
        request.encode(&caps, "id", &Cancel::new()),
        Err(Fault::Limit)
    ));
    caps.limits.max_decoded_bytes = 100;
    request.mask = Some(Pixels::from(vec![128; 8]));
    assert!(matches!(
        request.encode(&caps, "id", &Cancel::new()),
        Err(Fault::Invalid)
    ));
}

#[test]
#[ignore = "Local PNG and request preparation only; never contacts Loom"]
fn measure_image_upload_preparation() {
    let caps = caps();
    for (name, width, height, kind) in [
        ("small", 320, 180, Kind::Edit),
        ("4k", 3840, 2160, Kind::Edit),
        ("mask_refs", 1920, 1080, Kind::Mask),
    ] {
        let mut request = input(kind);
        let row: Vec<_> = (0..width)
            .flat_map(|x| {
                let a = if kind == Kind::Mask { x as u8 } else { 255 };
                [a.min(50), a.min((x % 197) as u8), a.min(82), a]
            })
            .collect();
        request.image = Image {
            width,
            height,
            pixels: row.repeat(height as usize).into(),
        };
        if kind == Kind::Mask {
            request.references = vec![request.image.clone(); 2];
            request.mask = Some(
                [0, 0, 0, 0, 1, 2, 3, 255]
                    .repeat((width * height / 2) as usize)
                    .into(),
            );
        }
        let mut times = [0; 5];
        let mut hash = None;
        for elapsed in &mut times {
            let start = Instant::now();
            let wire = request.encode(&caps, "fixture", &Cancel::new()).unwrap();
            *elapsed = start.elapsed().as_micros();
            let sha = Sha256::digest(&wire.bytes);
            assert_eq!(*hash.get_or_insert(sha), sha);
        }
        times.sort_unstable();
        println!(
            "upload name={name} median_us={} sha={:x}",
            times[2],
            hash.unwrap()
        );
    }
}

#[test]
fn submit_preserves_reference_order_and_discards_hidden_rgb_and_mask_color() {
    let mut request = input(Kind::Mask);
    request.image = image([99, 22, 111, 0, 50, 40, 30, 255]);
    request.references = vec![image([1; 8]), image([1, 0, 2, 2, 33, 99, 110, 128])];
    request.mask = Some(Pixels::from(vec![33, 44, 99, 0, 101, 100, 55, 255]));
    request.reviewed = true;
    let id = encode::request_id().unwrap();
    let wire = request.encode(&caps(), &id, &Cancel::new()).unwrap();
    let body: Value = serde_json::from_slice(&wire.bytes).unwrap();
    assert_eq!(body["requestId"], id);
    for key in ["operation", "imageSize", "aspectRatio", "background"] {
        assert!(body.get(key).is_none());
    }
    assert_eq!(body["redactionReviewed"], true);
    assert_eq!(body["references"].as_array().unwrap().len(), 2);
    let rgba = |v: &Value| {
        let png = STANDARD.decode(v.as_str().unwrap()).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut bytes = [0; 8];
        reader.next_frame(&mut bytes).unwrap();
        bytes
    };
    assert_eq!(rgba(&body["image"]), [0, 0, 0, 0, 30, 40, 50, 255]);
    assert_eq!(rgba(&body["mask"]), [0, 0, 0, 0, 0, 0, 0, 255]);
    assert_eq!(rgba(&body["references"][0])[3], 1);
    assert_eq!(
        rgba(&body["references"][1]),
        [255, 0, 128, 2, 219, 197, 66, 128]
    );
}

#[test]
fn streamed_png_enforces_compressed_limits_before_base64_and_never_returns_partial_wire() {
    let mut request = input(Kind::Reference);
    let mut seed = 7u32;
    let mut caps = caps();
    let mut tails = [false; 3];
    for width in 128..160 {
        let pixels: Vec<_> = (0..width * 64)
            .flat_map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let [r, g, b, _] = seed.to_le_bytes();
                [b, g, r, 255]
            })
            .collect();
        request.image = Image {
            width,
            height: 64,
            pixels: pixels.into(),
        };
        request.references = vec![request.image.clone()];
        let mut raw = Vec::new();
        encode::png(&request.image, &mut raw, false, &Cancel::new()).unwrap();
        let n = raw.len();
        assert!(n > 4096);
        tails[n % 3] = true;
        caps.limits.max_image_bytes = n;
        caps.limits.max_input_bytes = 2 * n;
        let wire = request.encode(&caps, "fixture", &Cancel::new()).unwrap();
        let body: Value = serde_json::from_slice(&wire.bytes).unwrap();
        assert_eq!(body["image"], STANDARD.encode(&raw));
        assert_eq!(body["references"][0], body["image"]);
        if tails == [true; 3] {
            break;
        }
    }
    assert_eq!(tails, [true; 3]);
    caps.limits.max_input_bytes -= 1;
    assert!(matches!(
        request.encode(&caps, "fixture", &Cancel::new()),
        Err(Fault::Limit)
    ));
    caps.limits.max_input_bytes += 1;
    let size = caps.limits.max_image_bytes;
    for limit in [0, size / 2, size - 16, size - 1] {
        caps.limits.max_image_bytes = limit;
        assert!(
            matches!(
                request.encode(&caps, "fixture", &Cancel::new()),
                Err(Fault::Limit)
            ),
            "accepted a truncated PNG with limit {limit}"
        );
    }
    caps.limits.max_image_bytes = size;
    let stopped = Cancel::new();
    stopped.cancel();
    assert!(matches!(
        request.encode(&caps, "fixture", &stopped),
        Err(Fault::Stopped)
    ));
}

#[test]
fn hard_mask_replaces_only_the_transparent_region_even_if_gateway_ignores_it() {
    let source = input(Kind::Mask);
    let raw = [30, 40, 50, 255, 70, 80, 90, 255];
    let result = render(&source, &reply(&[asset("edited", 0, raw)])).unwrap();
    assert_eq!(&result.images[0][..], &[30, 40, 50, 255, 17, 18, 19, 255]);
    assert_eq!(&source.image.pixels[..], &[7, 11, 12, 255, 17, 18, 19, 255]);
    let unchanged = [7, 11, 12, 255, 70, 80, 90, 255];
    assert!(render(&source, &reply(&[asset("edited", 0, unchanged)])).is_err());
}

#[test]
fn free_composition_can_change_grid_but_registered_edits_cannot() {
    let result = reply(&[asset("edited", 0, [255; 8])]);
    for kind in [Kind::Edit, Kind::Reference, Kind::Mask] {
        let mut source = input(kind);
        source.image.width = 1;
        source.image.height = 2;
        let decoded = render(&source, &result);
        if kind == Kind::Mask {
            assert!(matches!(decoded, Err(Fault::Invalid)));
        } else {
            assert_eq!(decoded.unwrap().size, (2, 1));
        }
    }
}

#[test]
fn reject_fake_layers_bad_geometry_substituted_model_and_tampered_bytes_as_a_group() {
    let source = input(Kind::Layers);
    let bg = asset("background", 0, [255; 8]);
    let front = asset("foreground", 1, [4, 5, 6, 255, 0, 0, 0, 0]);
    let top = asset("foreground", 2, [0, 0, 0, 0, 90, 50, 20, 128]);
    let group = reply(&[bg.clone(), front.clone(), top.clone()]);
    let accepted = render(&source, &group).unwrap();
    assert_eq!(accepted.images.len(), 3);
    assert_eq!(&accepted.images[2][4..], &[90, 50, 20, 128]);
    assert!(render(&source, &reply(&[bg.clone(), front.clone()])).is_err());
    let opaque = asset("foreground", 2, [0, 0, 0, 255, 0, 0, 0, 255]);
    assert!(render(&source, &reply(&[bg, front, opaque])).is_err());
    for (path, replacement) in [
        ("/requestId", json!("other")),
        ("/result/model", json!("other")),
        ("/result/images/2/hasAlpha", json!(false)),
        ("/result/images/2/order", json!(1)),
        ("/result/images/2/opaque", json!(true)),
        ("/result/images/2/height", json!(2)),
        ("/result/images/2/width", json!(0)),
        ("/result/images/2/png", json!("AQ==")),
        ("/result/images/2/sha256", json!("f".repeat(64))),
    ] {
        let mut bad = group.clone();
        *bad.pointer_mut(path).unwrap() = replacement;
        assert!(render(&source, &bad).is_err(), "{path}");
    }
}

#[test]
fn raw_controls_caps_and_polish_envelopes_are_version_bound() {
    let mut caps = caps();
    assert_eq!(caps.operations, default_all_kinds());
    caps.operations.clear();
    caps.validate().unwrap();
    let src = input(Kind::Edit);
    let mut raw = RawInput {
        image: src.image,
        mask: None,
        prompt: src.prompt,
        references: vec![],
        reviewed: false,
        background: Some("transparent".into()),
        image_size: Some("1K".into()),
        aspect_ratio: Some("16:9".into()),
    };
    let cancel = Cancel::new();
    let bytes = raw.encode(&caps, "id", &cancel).unwrap();
    let value: Value = serde_json::from_slice(&bytes.bytes).unwrap();
    assert_eq!(value["background"], "transparent");
    assert_eq!(value["imageSize"], "1K");
    assert_eq!(value["aspectRatio"], "16:9");
    assert!(value.get("operation").is_none() && value.get("mask").is_none());
    raw.aspect_ratio = Some("13:7".into());
    assert!(matches!(
        raw.encode(&caps, "id", &cancel),
        Err(Fault::Invalid)
    ));
    let request = PolishRequest {
        images: vec![Image {
            width: 1024,
            height: 32,
            pixels: vec![255; 1024 * 32 * 4].into(),
        }],
        system_prompt: "plan".into(),
        user_prompt: "edit".into(),
        reviewed: true,
    };
    let wire = request.encode(&caps, "id", &cancel).unwrap();
    let body: Value = serde_json::from_slice(&wire.bytes).unwrap();
    assert_eq!(body["redactionReviewed"], true);
    assert_eq!(body["configId"], caps.config_id);
    assert_eq!(body["systemPrompt"], "plan");
    assert_eq!(body["userPrompt"], "edit");
    let png = STANDARD
        .decode(body["images"][0].as_str().unwrap())
        .unwrap();
    let reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    assert_eq!((reader.info().width, reader.info().height), (512, 16));
    let reply = br#"{"version":1,"requestId":"id","model":"vision","content":"ok"}"#;
    assert_eq!(
        PolishReply::parse(reply, "id", &caps).unwrap().content,
        "ok"
    );
    assert!(PolishReply::parse(reply, "other", &caps).is_err());
    caps.polish_model = "pinned".into();
    assert!(PolishReply::parse(reply, "id", &caps).is_err());
    assert_eq!(
        Route::Polish.limits(),
        ("/v1/ai/images/polish", 16 * MIB / 3 * 4 + 65536, 262144)
    );
}

#[test]
fn raw_limits_are_cumulative_and_metadata_must_match_png() {
    let group = reply(&[asset("a", 0, [255; 8]), asset("b", 1, [128; 8])]);
    let bytes = serde_json::to_vec(&group).unwrap();
    let decode = |caps: &Capabilities| {
        let cancel = Cancel::new();
        crate::ai_flow_verify::legacy(input(Kind::Edit), &cancel, |raw| {
            let out = result::decode(&raw, caps, result::parse(&bytes, "test")?.unwrap(), &cancel)?;
            assert_eq!(out.images.len(), 2);
            assert!(!out.images[1].opaque && !out.images[1].has_alpha);
            Err(Fault::Unknown)
        })
        .err()
    };
    let mut caps = caps();
    assert_eq!(decode(&caps), Some(Fault::Unknown));
    caps.limits.max_decoded_bytes = 15;
    assert_eq!(decode(&caps), Some(Fault::Limit));
    caps.limits.max_decoded_bytes = 16;
    caps.limits.max_output_bytes = STANDARD
        .decode(group["result"]["images"][0]["png"].as_str().unwrap())
        .unwrap()
        .len();
    assert_eq!(decode(&caps), Some(Fault::Limit));
    for n in [0, 7] {
        let body = reply(&vec![asset("item", 0, [255; 8]); n]);
        assert!(render(&input(Kind::Edit), &body).is_err());
    }
}

#[test]
fn unknown_submit_only_polls_and_cancelled_jobs_never_decode() {
    let cancel = Cancel::new();
    let mut calls = 0;
    let outcome = poll(
        Err(Fault::Offline),
        "test",
        Instant::now() + Duration::from_secs(5),
        &cancel,
        |route, _| {
            assert!(matches!(route, Route::Poll));
            calls += 1;
            Ok(Zeroizing::new(serde_json::to_vec(&json!({
                "version":1,"requestId":"test","state":"cancelled","upstreamCancellation":"notConfirmed"
            })).unwrap()))
        },
        |_| -> Result<()> { panic!("cancelled job was decoded") },
    );
    assert_eq!(calls, 1);
    assert_eq!(outcome, Err(Fault::Stopped));
    cancel.cancel();
    assert_eq!(
        poll(
            Ok(Zeroizing::new(Vec::new())),
            "test",
            Instant::now(),
            &cancel,
            |_, _| panic!("cancelled job was queried"),
            |_| Ok(())
        ),
        Err(Fault::Stopped)
    );
}

#[test]
fn local_image_route_pins_bearer_and_does_not_follow_redirects_or_expand_poll_body() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let local = Local::new(crate::loom_media_target::Target::new(
        origin.clone(),
        Some("image-test-only".into()),
    ))
    .unwrap();
    let cancel = Cancel::new();
    assert!(matches!(
        local.image_task(Route::Poll, &[1; 257], &cancel),
        Err(Fault::Limit)
    ));
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut head).unwrap(), 0);
            assert!(head.len() < 16384);
        }
        let head = head.to_ascii_lowercase();
        assert!(head.starts_with("post /v1/ai/images/cancel http/1.1\r\n"));
        assert!(head.contains("authorization: bearer image-test-only\r\n"));
        let mut sent = [0; 2];
        reader.read_exact(&mut sent).unwrap();
        assert_eq!(&sent, b"{}");
        write!(stream, "HTTP/1.1 307 Temporary Redirect\r\nLocation: {origin}/forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let outcome = local.image_task(Route::Cancel, b"{}", &cancel);
    server.join().unwrap();
    assert!(matches!(outcome, Err(Fault::Invalid)));
}
