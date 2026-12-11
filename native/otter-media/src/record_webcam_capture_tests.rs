use super::*;

fn device(index: usize, link: &str) -> WebcamDeviceInfo {
    WebcamDeviceInfo {
        index,
        friendly_name: "Identical camera name".into(),
        symbolic_link: Zeroizing::new(link.encode_utf16().chain(Some(0)).collect()),
    }
}

#[test]
fn preferred_camera_matches_private_identity_after_enumeration_reorders() {
    let selected = device(0, "camera-a-private-link");
    let reordered = vec![
        device(0, "camera-b-private-link"),
        device(1, "camera-a-private-link"),
    ];
    let resolved = preferred_video_device(reordered, Some(&selected)).unwrap();
    assert_eq!(resolved.index, 1);
    assert!(resolved.same_device(&selected));
    assert!(!resolved.same_device(&device(1, "camera-b-private-link")));
}

#[test]
fn missing_preferred_camera_never_reuses_its_index_or_friendly_name() {
    let selected = device(0, "camera-a-private-link");
    assert!(
        preferred_video_device(vec![device(0, "camera-b-private-link")], Some(&selected)).is_none()
    );
    assert!(preferred_video_device(Vec::new(), Some(&selected)).is_none());
    let initial = preferred_video_device(vec![device(0, "camera-b-private-link")], None).unwrap();
    assert!(initial.same_device(&device(0, "camera-b-private-link")));
    assert!(preferred_video_device(Vec::new(), None).is_none());
}

#[test]
fn cloned_camera_identity_stays_private_in_debug_output() {
    let original = device(3, "camera-private-symbolic-link");
    let remembered = original.clone();
    drop(original);
    assert!(remembered.same_device(&device(7, "camera-private-symbolic-link")));
    let debug = format!("{remembered:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("camera-private-symbolic-link"));
}
