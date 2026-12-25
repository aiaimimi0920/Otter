//! Phase 2 (W3-5) host verification tests for Tutorial Capture (`教程截图`).
use super::{
    capture_input, sop_capture_hud,
    sop_capture_worker::{evaluate_privacy, PrivacyVerdict},
    sop_review_window,
};
use crate::{capture_uia_probe::SopProbeOutcome, shortcut_policy::Policy};
use otter_core::{
    sop_document::{SopDocument, SopRect},
    wave3_prefs::{StepCaptureScope, StepCropMode},
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowLongPtrW, GWL_EXSTYLE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

#[test]
fn sop_privacy_gate_hard_denies_password_and_protected_windows() {
    // Password control (`SopProbeOutcome::Denied`) must skip step completely.
    assert_eq!(
        evaluate_privacy(WDA_NONE.0, &SopProbeOutcome::Denied, (0, 0), (800, 600)),
        PrivacyVerdict::Deny
    );
    // Protected window (`WDA != WDA_NONE`) must skip step completely even if probe allowed.
    assert_eq!(
        evaluate_privacy(
            WDA_EXCLUDEFROMCAPTURE.0,
            &SopProbeOutcome::Allowed(vec![[10, 10, 120, 40]]),
            (0, 0),
            (800, 600),
        ),
        PrivacyVerdict::Deny
    );
    // Normal control on unprotected window yields relative control box.
    assert_eq!(
        evaluate_privacy(
            0,
            &SopProbeOutcome::Allowed(vec![[-100, -100, -80, -60]]),
            (0, 0),
            (800, 600)
        ),
        PrivacyVerdict::Allow(None)
    );
    let region = super::sop_capture_worker::Scope::Region(windows::Win32::Foundation::RECT {
        left: -500,
        top: 30,
        right: -300,
        bottom: 200,
    });
    let center = region.center().unwrap();
    assert_eq!((center.x, center.y), (-400, 115));
    assert!(region.accepts(Default::default(), center));
    assert!(!region.accepts(
        Default::default(),
        windows::Win32::Foundation::POINT { x: -300, y: 50 }
    ));
    let mut text = "联系 test@example.com / second@example.org".to_string();
    super::sop_review_export::redact_text(&mut text);
    assert_eq!(text, "联系 ••• / •••");
    assert_eq!(
        evaluate_privacy(
            WDA_NONE.0,
            &SopProbeOutcome::Allowed(vec![[110, 60, 210, 100]]),
            (100, 50),
            (800, 600),
        ),
        PrivacyVerdict::Allow(Some(SopRect {
            x: 10,
            y: 10,
            width: 100,
            height: 40,
        }))
    );
}

#[test]
fn sop_shortcut_policy_registers_unbound_capture_tutorial() {
    let policy = Policy::default();
    assert_eq!(policy.chord("capture.tutorial"), None);
    assert!(policy.validate().is_ok());
    assert_eq!(capture_input::TUTORIAL, 0x2372);
}

#[test]
fn sop_capture_hud_is_non_activating_and_capture_excluded() {
    super::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut hud =
            sop_capture_hud::create_hud(StepCaptureScope::Window, StepCropMode::Focus).unwrap();
        let ex = GetWindowLongPtrW(hud.hwnd, GWL_EXSTYLE) as u32;
        assert_ne!(ex & WS_EX_NOACTIVATE.0, 0);
        assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
        assert_ne!(ex & WS_EX_TOPMOST.0, 0);
        let mut affinity = 0u32;
        GetWindowDisplayAffinity(hud.hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        sop_capture_hud::destroy_hud(&mut hud);
    });
}

#[test]
fn sop_long_image_bakes_headings_notes_and_rejects_missing_steps() {
    use super::sop_review_export as export;
    let _apt = super::Apartment::new().unwrap();
    let dir = std::env::temp_dir().join(format!("otter-sop-text-{:?}", unsafe {
        windows::Win32::System::Com::CoCreateGuid().unwrap()
    }));
    std::fs::create_dir(&dir).unwrap();
    let mut doc = SopDocument::new("Guide A");
    doc.push(
        "打开菜单",
        "选择设置",
        "step.png",
        (96, 64),
        (12, 12),
        None,
        StepCropMode::Full,
    );
    let render = |doc: &SopDocument| unsafe { export::long_image(doc, &dir) };
    assert!(render(&doc).is_err());
    let path = dir.join("step.png");
    std::fs::write(
        &path,
        export::encode_png_bytes(96, 64, &[60, 90, 130, 255].repeat(96 * 64)).unwrap(),
    )
    .unwrap();
    let a = render(&doc).unwrap();
    assert!(a.pixels.chunks_exact(4).any(|p| p == [60, 90, 130, 255]));
    doc.title = "Guide B".into();
    let b = render(&doc).unwrap();
    assert!(
        a.pixels.as_ref() != b.pixels.as_ref(),
        "document title absent"
    );
    doc.steps[0].note = "关闭设置".into();
    let c = render(&doc).unwrap();
    assert!(b.pixels.as_ref() != c.pixels.as_ref(), "step note absent");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn sop_review_window_cleans_up_temp_directory_on_close() {
    super::workspace_window_fixture::with_private_input_desktop(|| {
        let dir = std::env::temp_dir().join(format!("otter-sop-cleanup-test-{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
        std::fs::create_dir(&dir).unwrap();
        let sentinel = dir.join("step-01.png");
        std::fs::write(&sentinel, b"temp").unwrap();
        assert!(dir.exists());

        let mut doc = SopDocument::new("Cleanup Check");
        doc.push(
            "Click OK",
            "",
            "step-01.png",
            (64, 64),
            (10, 10),
            None,
            StepCropMode::Focus,
        );
        unsafe {
            let hwnd = sop_review_window::open(doc, dir.clone());
            assert!(hwnd.is_some());
            sop_review_window::shutdown();
        }
        assert!(!dir.exists(), "SOP temp directory must be removed on close");
    });
}
