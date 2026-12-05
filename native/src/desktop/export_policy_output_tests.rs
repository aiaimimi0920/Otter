//! Read each persisted policy in a fresh process; never change the runner's profile
//! or start a clipboard, shell drag loop, desktop capture or application instance.
use super::*;
use crate::desktop::{
    export_image_autosave as archive, export_job::ExportPreference, image::Image, Apartment, State,
};
const PHASE: &str = "OTTER_TEST_STATIC_EXPORT_PHASE";

#[test]
fn reopened_profile_controls_drag_and_archive_png_not_the_flat_copy() {
    if let Ok(phase) = std::env::var(PHASE) {
        let root = PathBuf::from(std::env::var_os("OTTER_NATIVE_PROFILE_DIR").unwrap());
        assert_eq!(
            root.parent().unwrap().canonicalize().unwrap(),
            crate::test_temp_root().canonicalize().unwrap()
        );
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("otter-drag-prepare-"));
        verify_outputs(root, phase == "enabled");
        return;
    }
    let fixture = Fixture::new();
    fs::create_dir(&fixture.0).unwrap();
    let policy = fixture.0.join("static-export-policy.json");
    fs::write(&policy, b"{}").unwrap(); // old configuration missing the toggle
    for (phase, enabled) in [("legacy", false), ("enabled", true), ("disabled", false)] {
        let settings = ExportPreference::load(Some(&fixture.0)).unwrap();
        if phase == "legacy" {
            assert!(!settings.mark.enabled);
        } else {
            fs::write(&policy, format!(r#"{{"watermark":{enabled}}}"#)).unwrap();
        }
        let thread = std::thread::current();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", thread.name().unwrap(), "--nocapture"])
            .env("OTTER_NATIVE_PROFILE_DIR", &fixture.0)
            .env(PHASE, phase)
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{phase}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_file(policy).unwrap();
}

fn verify_outputs(root: PathBuf, enabled: bool) {
    let _apt = Apartment::new().unwrap();
    assert_eq!(ExportPreference::current().unwrap().mark.enabled, enabled);
    let image = Image {
        width: 192,
        height: 96,
        pixels: [37, 51, 79, 255].repeat(192 * 96).into(),
    };
    let state = State::new(Some(image.clone()), false).unwrap();
    let input = Input::capture(
        &state.canvas.borrow(),
        None,
        root,
        "synthetic".into(),
        Default::default(),
    )
    .unwrap();
    let original = crate::desktop::export::png_raw(&image, &AtomicBool::new(false)).unwrap();
    let target = Fixture::new();
    fs::create_dir(&target.0).unwrap();
    {
        let mut owner = state.image_archive.borrow_mut();
        owner.copy = true;
        owner.target = Some(archive::grant(&target.0).unwrap());
    }
    archive::copied(
        &state,
        crate::desktop::display_snapshot::Stamp::capture(&state.canvas.borrow(), None),
        original.clone(),
    );
    state.image_archive.borrow_mut().pump(true);
    assert!(state.image_archive.borrow().error.is_none());
    let archived = target.0.join("Otter_pin.png");
    let a = Image::open(&archived).unwrap();
    let mut job = Job::start(input).unwrap();
    wait(&job);
    let file = job
        .take_ready()
        .unwrap()
        .unwrap()
        .unwrap()
        .commit(&AtomicBool::new(false))
        .unwrap();
    let b = Image::open(&file).unwrap();
    assert_eq!((a.width, a.height, b.width, b.height), (192, 96, 192, 96));
    assert_eq!(a.pixels.as_ref(), b.pixels.as_ref());
    assert_eq!(a.pixels.as_ref() != image.pixels.as_ref(), enabled);
    assert_eq!(
        Image::from_encoded(&original).unwrap().pixels.as_ref(),
        image.pixels.as_ref()
    );
    drop(state);
    fs::remove_file(archived).unwrap();
}
