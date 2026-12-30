use super::*;
use std::fs;
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        Self(
            std::env::temp_dir().join(format!("otter-default-export-{:?}", unsafe {
                windows::Win32::System::Com::CoCreateGuid().unwrap()
            })),
        )
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let saved = self.0.join("saved");
        if saved.is_dir() {
            for entry in fs::read_dir(&saved).unwrap() {
                fs::remove_file(entry.unwrap().path()).unwrap();
            }
            fs::remove_dir(saved).unwrap();
        } else if saved.is_file() {
            fs::remove_file(saved).unwrap();
        }
        for name in ["app-settings.json", "static-export-policy.json"] {
            let path = self.0.join(name);
            if path.is_file() {
                fs::remove_file(path).unwrap();
            }
        }
        if self.0.exists() {
            fs::remove_dir(&self.0).unwrap();
        }
    }
}
fn state() -> State {
    let state = State::new(
        Some(crate::desktop::image::Image {
            width: 2,
            height: 2,
            pixels: vec![255; 16].into(),
        }),
        false,
    )
    .unwrap();
    state.naming.borrow_mut().sticker_save_pattern = "固定_{width}x{height}".into();
    state
}
#[test]
fn default_save_creates_png_on_worker_increments_and_keeps_frozen_settings() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let directory = Directory::new();
    let state = state();
    let first = prepare(&state, directory.0.clone()).unwrap().unwrap();
    assert!(!directory.0.exists());
    state.naming.borrow_mut().sticker_save_pattern = "后来的名字".into();
    let (path, extent) = std::thread::spawn(move || first.save())
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(path, directory.0.join("saved/固定_2x2.png"));
    assert_eq!(extent, (2, 2));
    let original = fs::read(&path).unwrap();
    let image = export::decode_png(original.clone());
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(&*image.pixels, &[255; 16]);
    state.naming.borrow_mut().sticker_save_pattern = "固定_{width}x{height}".into();
    let second = prepare(&state, directory.0.clone()).unwrap().unwrap();
    let (next, _) = std::thread::spawn(move || second.save())
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(next.file_name().unwrap(), "固定_2x2_2.png");
    assert_eq!(fs::read(path).unwrap(), original);
}
#[test]
fn quick_save_applies_beautify_and_watermark_independently() {
    use crate::app_settings_document::{BeautifyPresets, Document};
    use crate::desktop::{application::appearance::Shared, image::Image, Apartment};
    let _apt = Apartment::new().unwrap();
    let directory = Directory::new();
    fs::create_dir(&directory.0).unwrap();
    let settings = directory.0.join("app-settings.json");
    let policy = directory.0.join("static-export-policy.json");
    let original = [37, 51, 79, 255].repeat(192 * 96);
    for beautify in [false, true] {
        let mut document = Document::decode(br#"{"schemaVersion":2}"#).unwrap();
        let mut template = BeautifyPresets::default().active_slot().template.clone();
        template.enabled = beautify;
        template.padding = 24;
        document
            .set_export_beautify_memory(Some((template, false)))
            .unwrap();
        // A separately stored preset slot must not override the remembered export default.
        document
            .set_export_beautify_presets(BeautifyPresets::default())
            .unwrap();
        fs::write(&settings, document.encode().unwrap()).unwrap();
        let mut state = State::new(
            Some(Image {
                width: 192,
                height: 96,
                pixels: original.clone().into(),
            }),
            false,
        )
        .unwrap();
        state.appearance = Shared::fixture(settings.clone());
        let save = |enabled: bool| {
            fs::write(&policy, format!(r#"{{"watermark":{enabled}}}"#)).unwrap();
            let request = prepare(&state, directory.0.clone()).unwrap().unwrap();
            let (path, extent) = std::thread::spawn(move || request.save())
                .join()
                .unwrap()
                .unwrap();
            let decoded = export::decode_png(fs::read(path).unwrap());
            assert_eq!(extent, (decoded.width, decoded.height));
            decoded
        };
        let clean = save(false);
        let marked = save(true);
        if beautify {
            assert_eq!((clean.width, clean.height), (240, 144));
        } else {
            assert_eq!(&*clean.pixels, &original[..]);
        }
        assert_eq!((clean.width, clean.height), (marked.width, marked.height));
        assert!(
            *clean.pixels != *marked.pixels,
            "watermark missing: beautify={beautify}"
        );
    }
}

#[test]
fn long_pin_annotation_save_reopens_at_source_dimensions() {
    use crate::{desktop::image::Image, editor::Tool, viewport::Point};
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let directory = Directory::new();
    for (width, height) in [(12, 16384), (16384, 12)] {
        let color = [17, 33, 65, 255];
        let state = State::new(
            Some(Image {
                width,
                height,
                pixels: color.repeat((width * height) as usize).into(),
            }),
            true,
        )
        .unwrap();
        state.naming.borrow_mut().sticker_save_pattern = "{width}x{height}".into();
        let point = if width < height {
            Point { x: 6.5, y: 16000.5 }
        } else {
            Point { x: 16000.5, y: 6.5 }
        };
        {
            let mut canvas = state.canvas.borrow_mut();
            canvas.viewport.scale = 0.5; // The filename and output must not be viewport sized.
            canvas.editor.begin(Tool::Brush, point).unwrap();
            assert!(canvas.editor.commit());
        }
        let prepared = prepare(&state, directory.0.clone()).unwrap().unwrap();
        // A later edit must not silently alter the already requested export.
        assert!(state.canvas.borrow_mut().editor.undo());
        let (path, extent) = std::thread::spawn(move || prepared.save())
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            format!("{width}x{height}.png")
        );
        let reopened = crate::desktop::open_image::PreparedDocument::open(&path, true).unwrap();
        assert_eq!(extent, (width, height));
        assert_eq!(
            (reopened.image.width, reopened.image.height),
            (width, height)
        );
        let bytes = &reopened.image.pixels;
        assert_eq!(&bytes[..4], &color);
        assert_eq!(&bytes[bytes.len() - 4..], &color);
        let offset = 4 * (point.y as usize * width as usize + point.x as usize);
        assert_ne!(&bytes[offset..offset + 4], &color);
    }
}

#[test]
fn missing_image_and_bad_name_do_not_create_directories() {
    let directory = Directory::new();
    let empty = State::new(None, false).unwrap();
    assert!(prepare(&empty, directory.0.clone()).unwrap().is_none());
    let state = state();
    state.naming.borrow_mut().sticker_save_pattern = "{bad}".into();
    assert!(prepare(&state, directory.0.clone()).is_err());
    assert!(!directory.0.exists());
}
#[test]
fn existing_non_directory_is_preserved_and_command_is_allowed_when_group_locked() {
    let directory = Directory::new();
    fs::create_dir(&directory.0).unwrap();
    let blocker = directory.0.join("saved");
    fs::write(&blocker, b"keep").unwrap();
    let prepared = prepare(&state(), directory.0.clone()).unwrap().unwrap();
    assert!(std::thread::spawn(move || prepared.save())
        .join()
        .unwrap()
        .is_err());
    assert_eq!(fs::read(blocker).unwrap(), b"keep");
    assert!(crate::desktop::application::handles(
        crate::desktop::application::SAVE_PNG_DEFAULT
    ));
    assert!(crate::desktop::group_lock::allows(
        crate::desktop::application::SAVE_PNG_DEFAULT
    ));
}
