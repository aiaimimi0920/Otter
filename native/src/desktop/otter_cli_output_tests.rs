//! Tests use synthetic input; never capture the real desktop or replace its clipboard.
use super::*;
use otter_core::{cli_protocol::E_PRIVACY_POLICY_BLOCKED, native_ocr_text::LineBox};

#[test]
fn redact_masks_only_verified_geometry_and_rejects_partial_scans() {
    let image = || Image {
        width: 64,
        height: 32,
        pixels: [255; 4].repeat(64 * 32).into(),
    };
    let stop = AtomicBool::new(false);
    let text = "token=ghp_example123";
    let mut doc = OcrDocument {
        source_width: 64,
        source_height: 32,
        full_text: text.into(),
        lines: vec![LineBox {
            text: text.into(),
            left: 6.,
            top: 9.,
            width: 38.,
            height: 10.,
            words: vec![],
        }],
    };
    let out = masked(image(), &doc, &stop).unwrap();
    let i = (10 * 64 + 10) * 4;
    assert_eq!(&out.pixels[i..i + 4], &[0, 0, 0, 255]);
    assert_eq!(&out.pixels[..4], &[255; 4]);
    doc.full_text.push_str("\nmissing line");
    assert_eq!(
        masked(image(), &doc, &stop).err().unwrap().exit_code,
        E_PRIVACY_POLICY_BLOCKED
    );
    doc.full_text.clear();
    doc.lines.clear();
    assert_eq!(
        masked(image(), &doc, &stop).err().unwrap().exit_code,
        E_PRIVACY_POLICY_BLOCKED
    );
}

#[test]
fn exact_output_is_unpublished_until_commit_and_never_overwrites() {
    let dir = std::env::temp_dir().join(format!("otter-cli-{:?}", unsafe {
        windows::Win32::System::Com::CoCreateGuid().unwrap()
    }));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("test.png");
    let req = CaptureReq {
        mode: CaptureMode::Screen,
        copy: false,
        quick_access: false,
        ocr: false,
        redact: false,
        out: Some(path.to_str().unwrap().into()),
        json: true,
    };
    let stage = || {
        let pending = prepare(
            &req,
            Image {
                width: 32,
                height: 32,
                pixels: [255; 4].repeat(32 * 32).into(),
            },
            POINT::default(),
            0,
            &AtomicBool::new(false),
        )
        .unwrap();
        let data = pending.response.data.unwrap();
        assert_eq!(data["mode"], "screen");
        assert_eq!(data["outPath"], req.out.as_deref().unwrap());
        assert_eq!(data["destination"], "file");
        assert!(data["ocrChars"].is_null());
        pending.file.unwrap()
    };
    let first = stage();
    assert!(!path.exists());
    drop(first);
    assert_eq!(dir.read_dir().unwrap().count(), 0);
    stage().commit_exact(Path::new("test.png")).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert!(stage().commit_exact(Path::new("test.png")).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&dir).unwrap();
}
