//! Manual joint probes. Inventory never posts; an independent, single-use test
//! invocation can submit one synthetic scene only. No path, URL or secret inputs.
use super::*;
use serde_json::{json, Value};

const MODEL: &str = "gemini-nano-banana-3";
const OPT_IN: &str = "OTTER_LOOM_IMAGE_PROBE";
type Probe<T> = std::result::Result<T, &'static str>;

fn local_gateway(url: &str) -> bool {
    matches!(url, "http://127.0.0.1:4200" | "http://127.0.0.1:4200/")
}

fn configured(status: &Value) -> Probe<()> {
    if status["configured"] != true || status["mode"] != "gateway" {
        return Err("blocked: gateway1 not configured");
    }
    if !status["base_url"].as_str().is_some_and(local_gateway) {
        return Err("blocked: gateway1 is not the expected local gateway");
    }
    if status["has_token"] != true {
        return Err("blocked: gateway1 authentication is not configured");
    }
    Ok(())
}

fn listed(payload: &Value) -> Probe<bool> {
    let rows = payload["data"]
        .as_array()
        .or_else(|| payload["models"].as_array())
        .or_else(|| payload.as_array())
        .ok_or("blocked: malformed model list")?;
    let mut found = false;
    for row in rows {
        let id = row
            .as_str()
            .or_else(|| row["id"].as_str())
            .or_else(|| row["name"].as_str())
            .or_else(|| row["model"].as_str())
            .filter(|s| !s.is_empty())
            .ok_or("blocked: malformed model identifier")?;
        found |= id == MODEL;
    }
    Ok(found)
}

fn image_gate(caps: &Capabilities) -> Probe<()> {
    if !caps.authorized {
        return Err("blocked: local image permission not granted");
    }
    if !caps.configured || caps.channel != "gateway1" || !local_gateway(caps.gateway()) {
        return Err("blocked: image route does not match local gateway1");
    }
    if caps.model != MODEL {
        return Err("blocked: image model does not match target");
    }
    caps.validate()
        .map_err(|_| "blocked: invalid or unavailable image capabilities")
}

fn inventory(cancel: &Cancel) -> Probe<Target> {
    let (local, loom_id) =
        Target::local(cancel).map_err(|_| "blocked: local Loom identity unavailable")?;
    // Identity is public. Only a successful admin-only GET proves management
    // access, and only the stored primary endpoint is eligible to list models.
    let primary = || {
        let status = local
            .request("/v1/ai/config", None, cancel)
            .map_err(|_| "blocked: authenticated Loom gateway status unavailable")?;
        configured(&status)
    };
    primary()?;
    let model_list = local
        .request("/v1/ai/gateway-models", None, cancel)
        .map_err(|_| "blocked: authenticated model list unavailable")
        .and_then(|v| listed(&v));
    primary()?;
    let caps = if cancel.is_stopped() {
        Err("blocked: image capabilities unavailable")
    } else {
        local
            .request_bytes("/v1/ai/images/capabilities", None)
            .and_then(|b| {
                if cancel.is_stopped() {
                    Err(crate::loom_local_connection::Error::Stopped)
                } else {
                    Ok(b)
                }
            })
            .map_err(|_| "blocked: image capabilities unavailable")
            .and_then(|b| {
                crate::json_utf8::from_slice::<Capabilities>(&b)
                    .map_err(|_| "blocked: malformed image capabilities")
            })
    };
    let valid = caps.as_ref().map_err(|e| *e).and_then(image_gate);
    let known = caps.as_ref().ok();
    let granted = known.filter(|_| valid.is_ok()).map(|caps| &caps.operations);
    println!(
        "{}",
        json!({
            "stage":"M0","gateway1Local":true,"adminStatusRead":true,"target":MODEL,
            "targetListed":model_list.ok(),"modelIssue":model_list.err(),
            "imageAuthorized":known.map(|c| c.authorized),
            "imageTargetMatches":known.map(|c| c.channel=="gateway1" && local_gateway(c.gateway()) && c.model==MODEL),
            "allowedOperations":granted,"imageIssue":valid.err(),"modelSupport":"unverified",
            "imageSubmitted":false
        })
    );
    if !model_list? {
        return Err("blocked: target not listed");
    }
    valid?;
    Ok(Target {
        local,
        loom_id,
        caps: caps?,
    })
}

#[test]
#[ignore = "manual read-only Loom inventory; requires OTTER_LOOM_IMAGE_PROBE=read-only"]
fn m0_inventory() -> Probe<()> {
    if std::env::var(OPT_IN).as_deref() != Ok("read-only") {
        return Err("blocked: read-only opt-in missing");
    }
    inventory(&Cancel::new()).map(drop)
}

fn operation(value: &str) -> Probe<Kind> {
    match value {
        "send-one-edit" => Ok(Kind::Edit),
        "send-one-mask" => Ok(Kind::Mask),
        "send-one-reference" => Ok(Kind::Reference),
        "send-one-extract" => Ok(Kind::Extract),
        "send-one-layers" => Ok(Kind::Layers),
        "send-one-extract-and-fill" => Ok(Kind::ExtractAndFill),
        _ => Err("blocked: explicit single-operation opt-in missing"),
    }
}

// The only real-task fixture is source-defined; no clipboard, pin, disk, OCR,
// prompt override or captured content can be consulted by these constructors.
fn scene(mut pixel: impl FnMut(i32, i32) -> [u8; 4]) -> Image {
    let mut bytes = Vec::with_capacity(1024 * 1024 * 4);
    for y in 0..1024 {
        for x in 0..1024 {
            bytes.extend_from_slice(&pixel(x, y));
        }
    }
    Image {
        width: 1024,
        height: 1024,
        pixels: bytes.into(),
    }
}

fn synthetic(kind: Kind) -> Input {
    let image = scene(|x, y| {
        if (120..450).contains(&x) && (260..590).contains(&y) {
            [0, 0, 255, 255]
        } else if (x - 735).pow(2) + (y - 600).pow(2) < 150 * 150 {
            [255, 0, 0, 255]
        } else {
            [255; 4]
        }
    });
    let mask = (kind == Kind::Mask).then(|| {
        scene(|x, y| {
            if (100..470).contains(&x) && (240..610).contains(&y) {
                [0; 4]
            } else {
                [0, 0, 0, 255]
            }
        })
        .pixels
    });
    let references = if kind == Kind::Reference {
        vec![
            scene(|_, _| [0, 255, 0, 255]),
            scene(|_, _| [0, 255, 255, 255]),
        ]
    } else {
        vec![]
    };
    let prompt = match kind {
        Kind::Edit | Kind::Mask => "Change the red square to green. Preserve its size, the white background and the blue circle.",
        Kind::Reference => "Recolor the square using reference 1 and the circle using reference 2. Keep the white background.",
        Kind::Extract => "Extract only the square with transparent surroundings at the same position.",
        Kind::Layers => "Separate into an opaque white background, a transparent layer for the square, and a transparent layer for the circle.",
        Kind::ExtractAndFill => "Extract the square, filling its old position with the white background. Keep the circle in the background.",
    };
    Input {
        image,
        mask,
        references,
        prompt: Zeroizing::new(prompt.to_owned()),
        kind,
        reviewed: true,
    }
}

#[test]
#[ignore = "billable: manual one-shot synthetic image via authorized Loom only"]
fn m3_one_task() -> Probe<()> {
    let opt_in =
        std::env::var(OPT_IN).map_err(|_| "blocked: explicit single-operation opt-in missing")?;
    let kind = operation(&opt_in)?;
    let cancel = Cancel::new();
    let target = inventory(&cancel)?;
    if !target.caps.operations.contains(&kind) {
        return Err("blocked: operation not granted");
    }
    let input = synthetic(kind);
    let main = input.image.clone();
    let mask = input.mask.clone();
    let started = Instant::now();
    // execute re-discovers the same authority, Loom ID, grant and model after encoding.
    let result = target
        .execute(input, &cancel, || {
            std::env::var(OPT_IN).as_deref() == Ok(opt_in.as_str())
        })
        .map_err(|fault| {
            println!("M3 operation={kind:?} fault={fault:?}");
            "blocked: image task did not return a valid result"
        })?;
    let outside = mask.map(|mask| {
        mask.chunks_exact(4)
            .zip(main.pixels.chunks_exact(4))
            .zip(result.images[0].chunks_exact(4))
            .filter(|((m, a), b)| m[3] != 0 && a != b)
            .count()
    });
    println!(
        "{}",
        json!({
            "stage":"M3","scene":"square-circle-v1","target":MODEL,"operation":kind,
            "durationMs":started.elapsed().as_millis(),"size":result.size,"imageCount":result.images.len(),
            "localOutsideMaskChanged":outside,"validatedWire":true,"visualQuality":"unverified"
        })
    );
    if outside.is_some_and(|count| count != 0) {
        return Err("failed: pixels changed outside selection");
    }
    Ok(())
}

#[test]
#[ignore = "local synthetic contract only; requires the isolated Loom joint harness"]
fn isolated_daemon() -> Probe<()> {
    if std::env::var(OPT_IN).as_deref() != Ok("isolated-fixture")
        || !std::env::var_os("LOOM_MANIFEST_PATH")
            .is_some_and(|v| std::path::Path::new(&v).is_absolute())
    {
        return Err("blocked: isolated manifest and explicit opt-in required");
    }
    let endpoint = |key| -> Probe<String> {
        let value = std::env::var(key).map_err(|_| "missing fixture endpoint")?;
        let port = value
            .strip_prefix("http://127.0.0.1:")
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|v| *v >= 1024 && !matches!(*v, 4200 | 8765))
            .ok_or("not an isolated loopback endpoint")?;
        Ok(format!("http://127.0.0.1:{port}"))
    };
    let loom = endpoint("OTTER_FIXTURE_LOOM")?;
    let gateway = endpoint("OTTER_FIXTURE_GATEWAY")?;
    let cancel = Cancel::new();
    let target = Target::discover(&cancel).map_err(|_| "fixture discovery failed")?;
    if target.local.origin() != loom
        || target.caps.gateway().trim_end_matches('/') != gateway
        || target.caps.model != "otter-local-image-fixture-v1"
        || target.caps.channel != "gateway1"
    {
        return Err("unexpected fixture binding");
    }
    let tile = |color: [u8; 4]| Image {
        width: 16,
        height: 16,
        pixels: color.repeat(256).into(),
    };
    let mut image = tile([255, 0, 0, 255]);
    let mut mask = tile([0, 0, 0, 255]);
    for y in 2..8 {
        for x in 3..7 {
            let i = (y * 16 + x) * 4;
            image.pixels.as_mut_unique().unwrap()[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
            mask.pixels.as_mut_unique().unwrap()[i + 3] = 0;
        }
    }
    for kind in [
        Kind::Edit,
        Kind::Mask,
        Kind::Reference,
        Kind::Extract,
        Kind::Layers,
        Kind::ExtractAndFill,
    ] {
        let references = if kind == Kind::Reference {
            vec![tile([0, 255, 0, 255]), tile([0, 255, 255, 255])]
        } else {
            Vec::new()
        };
        let input = Input {
            image: image.clone(),
            references,
            mask: (kind == Kind::Mask).then(|| mask.pixels.clone()),
            prompt: Zeroizing::new("Synthetic local contract".to_owned()),
            kind,
            reviewed: true,
        };
        let result = target.execute(input, &cancel, || true).map_err(|error| {
            println!("isolated operation={kind:?} fault={error:?}");
            "isolated image job failed"
        })?;
        assert_eq!(result.kind, kind);
        assert_eq!(result.size, (16, 16));
        if kind == Kind::Mask {
            for ((before, after), mark) in image
                .pixels
                .chunks_exact(4)
                .zip(result.images[0].chunks_exact(4))
                .zip(mask.pixels.chunks_exact(4))
            {
                if mark[3] != 0 {
                    assert_eq!(before, after);
                }
            }
        }
        println!(
            "isolated operation={kind:?} validated=true count={}",
            result.images.len()
        );
    }
    Ok(())
}

#[test]
fn inventory_fails_closed_for_origin_overrides_malformed_catalogs_and_missing_grants() {
    let mut status = json!({"configured":true,"mode":"gateway","has_token":true,"base_url":"http://127.0.0.1:4200"});
    assert!(configured(&status).is_ok());
    for url in [
        "http://localhost:4200",
        "http://127.0.0.1:4200/?a",
        "https://127.0.0.1:4200",
        "http://127.0.0.1:4200@evil.invalid",
    ] {
        status["base_url"] = json!(url);
        assert!(configured(&status).is_err());
    }
    assert_eq!(listed(&json!({"data":[{"id":MODEL}]})), Ok(true));
    assert_eq!(listed(&json!({"data":["nano-banana-pro"]})), Ok(false));
    assert!(listed(&json!({"data":[{"model":null}]})).is_err());
    assert!(operation("read-only").is_err());
    let mut caps = super::tests::caps();
    caps.model = MODEL.to_owned();
    assert!(image_gate(&caps).is_ok());
    caps.channel = "gateway2".to_owned();
    assert!(image_gate(&caps).is_err());
    caps.channel = "gateway1".to_owned();
    caps.authorized = false;
    assert!(image_gate(&caps).is_err());
}
