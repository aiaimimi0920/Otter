use super::*;
#[path = "export_policy_output_tests.rs"]
mod policy_output;
use std::{
    fs,
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        Self(
            crate::test_temp_root().join(format!("otter-drag-prepare-{:?}", unsafe {
                windows::Win32::System::Com::CoCreateGuid().unwrap()
            })),
        )
    }
    fn input(&self) -> Input {
        let pixels: crate::pixels::Pixels = vec![255; 64].into();
        let editor = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
            size: (4, 4),
            base: pixels.clone(),
            annotation_size: None,
            annotations: None,
        })
        .unwrap();
        Input {
            original: None,
            width: 4,
            height: 4,
            pixels,
            deferred: None,
            editor,
            opacity: 0.5,
            style: Default::default(),
            root: self.0.clone(),
            stem: "拖出 🦦".into(),
            policy: Default::default(),
        }
    }
    fn entries(&self) -> usize {
        fs::read_dir(self.0.join("clipboard_cache"))
            .unwrap()
            .count()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let cache = self.0.join("clipboard_cache");
        if cache.exists() {
            for entry in fs::read_dir(&cache).unwrap() {
                fs::remove_file(entry.unwrap().path()).unwrap();
            }
            fs::remove_dir(cache).unwrap();
        }
        let originals = crate::capture_history::originals::dir(&self.0);
        if originals.exists() {
            for entry in fs::read_dir(&originals).unwrap() {
                fs::remove_file(entry.unwrap().path()).unwrap();
            }
            fs::remove_dir(originals).unwrap();
        }
        if self.0.exists() {
            fs::remove_dir(&self.0).unwrap();
        }
    }
}
fn wait(job: &Job) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !job.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn capture_uses_resolved_content_without_carrying_live_history_or_draft() {
    use crate::{editor::Tool, viewport::Point, workspace_id::UnitId};
    let fixture = Fixture::new();
    let mut source = fixture.input();
    let point = Point { x: 1.0, y: 1.0 };
    source.editor.begin(Tool::Brush, point).unwrap();
    assert!(source.editor.commit());
    let frame = super::super::display_frame::Frame::capture(
        UnitId::parse("drag-source").unwrap(),
        super::super::image::Image {
            width: 4,
            height: 4,
            pixels: source.pixels.clone(),
        },
        Some(&source.editor),
    );
    let state = super::super::State::new(None, true).unwrap();
    let mut canvas = state.canvas.borrow_mut();
    let capture = |canvas: &super::super::canvas::Canvas| {
        Input::capture(
            canvas,
            Some(&frame),
            fixture.0.clone(),
            "drag".into(),
            Default::default(),
        )
    };
    let mut frozen = capture(&canvas).unwrap();
    assert!(frozen.pixels.same_storage(&source.pixels));
    assert_eq!(frozen.editor.elements()[0].points.as_slice(), &[point]);
    assert!(!frozen.editor.undo());
    assert!(source.editor.undo());
    canvas.editor.begin(Tool::Brush, point).unwrap();
    assert!(capture(&canvas).is_none());
    assert_eq!(frozen.editor.elements().len(), 1);
}

#[test]
fn worker_encodes_committed_crop_opacity_and_publishes_only_on_explicit_commit() {
    let fixture = Fixture::new();
    let _apartment = super::super::Apartment::new().unwrap();
    let mut input = fixture.input();
    input
        .editor
        .crop_to(crate::crop_geometry::Rect {
            x: 1.0,
            y: 1.0,
            width: 2.0,
            height: 2.0,
        })
        .unwrap();
    let mut job = Job::start(input).unwrap();
    wait(&job);
    let staged = job.take_ready().unwrap().unwrap().unwrap();
    assert_eq!((staged.preview.width, staged.preview.height), (2, 2));
    assert!(staged
        .preview
        .pixels
        .chunks_exact(4)
        .all(|pixel| (127..=128).contains(&pixel[3])));
    assert!(job.take_ready().is_none());
    assert_eq!(fixture.entries(), 2); // lock plus exclusive staging; no PNG/ownership record yet.
    let path = staged.commit(&AtomicBool::new(false)).unwrap();
    assert_eq!(path.file_name().unwrap(), "拖出 🦦.png");
    let image = super::super::image::Image::open(&path).unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    assert!(image
        .pixels
        .chunks_exact(4)
        .all(|pixel| (127..=128).contains(&pixel[3])));
    drop(job);
    assert!(path.exists());
    let mut next = Job::start(fixture.input()).unwrap();
    wait(&next);
    let next_path = next
        .take_ready()
        .unwrap()
        .unwrap()
        .unwrap()
        .commit(&AtomicBool::new(false))
        .unwrap();
    assert_eq!(next_path.file_name().unwrap(), "拖出 🦦_2.png");
    assert!(path.exists());
}

#[test]
fn cancellation_and_owner_drop_discard_completed_staging_and_release_lock() {
    let fixture = Fixture::new();
    let mut job = Job::start(fixture.input()).unwrap();
    wait(&job);
    assert_eq!(fixture.entries(), 2);
    job.cancel();
    assert!(job.take_ready().unwrap().unwrap().is_none());
    assert_eq!(fixture.entries(), 1);
    let next = Job::start(fixture.input()).unwrap();
    wait(&next);
    assert_eq!(fixture.entries(), 2);
    drop(next);
    assert_eq!(fixture.entries(), 1);
}

#[test]
fn invalid_dimensions_opacity_and_policy_fail_without_starting_worker_or_touching_disk() {
    let fixture = Fixture::new();
    let mut input = fixture.input();
    input.width = 0;
    assert!(Job::start(input).is_err());
    let mut input = fixture.input();
    input
        .editor
        .begin(
            crate::editor::Tool::Brush,
            crate::viewport::Point { x: 1.0, y: 1.0 },
        )
        .unwrap();
    assert!(Job::start(input).is_err());
    for opacity in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        let mut input = fixture.input();
        input.opacity = opacity;
        assert!(Job::start(input).is_err());
    }
    let mut input = fixture.input();
    input.policy.temp_cache_retention_days = 3651;
    assert!(Job::start(input).is_err());
    assert!(!fixture.0.exists());
}

#[test]
fn pre_cancelled_prepare_does_not_create_cache_and_invalid_root_error_is_observable() {
    let fixture = Fixture::new();
    assert!(prepare(fixture.input(), &AtomicBool::new(true))
        .unwrap()
        .is_none());
    assert!(!fixture.0.exists());
    fs::write(&fixture.0, b"not a directory").unwrap();
    let mut job = Job::start(fixture.input()).unwrap();
    wait(&job);
    assert!(job.take_ready().unwrap().is_err());
    assert_eq!(fs::read(&fixture.0).unwrap(), b"not a directory");
    fs::remove_file(&fixture.0).unwrap();
}

#[test]
fn corrupt_and_missing_history_originals_fall_back_without_losing_valid_batch_items() {
    use crate::{capture_history::originals, desktop::drag_batch_prepare, image_decode::Image};
    let fixture = Fixture::new();
    let image = |width: u32, height: u32, value| Image {
        width,
        height,
        pixels: [value, value, value, 255]
            .repeat((width * height) as usize)
            .into(),
    };
    let source = image(16, 8, 151);
    let valid = originals::encode_png(&source).unwrap();
    let good = originals::digest(&valid);
    originals::write(&fixture.0, &good, &valid).unwrap();
    let corrupt = originals::digest(&originals::encode_png(&image(16, 8, 93)).unwrap());
    // A PNG signature alone would accept the wrong original for this row.
    fs::write(
        originals::dir(&fixture.0).join(format!("{corrupt}.png")),
        &*valid,
    )
    .unwrap();
    let missing = "a".repeat(64);
    let cases = [
        ("good", good, 1),
        ("corrupt", corrupt, 27),
        ("missing", missing, 53),
    ];
    let inputs = cases
        .into_iter()
        .map(|(stem, digest, value)| {
            Input::from_history_original(
                image(4, 2, value),
                Some(fixture.0.clone()),
                Some(digest),
                None,
                fixture.0.clone(),
                stem.into(),
                Default::default(),
            )
        })
        .collect();
    let mut job = drag_batch_prepare::Job::start(inputs).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !job.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let ready = job.take_ready().unwrap().unwrap().unwrap();
    let (paths, _, _lock, _handles) = ready.commit_with_handles(&AtomicBool::new(false)).unwrap();
    assert_eq!(paths.len(), 3);
    assert_eq!(fs::read(&paths[0]).unwrap().as_slice(), &*valid);
    let _apartment = super::super::Apartment::new().unwrap();
    for (path, value) in paths[1..].iter().zip([27, 53]) {
        let decoded = Image::open(path).unwrap();
        assert_eq!((decoded.width, decoded.height), (4, 2));
        assert_eq!(&*decoded.pixels, &*image(4, 2, value).pixels);
    }
}
