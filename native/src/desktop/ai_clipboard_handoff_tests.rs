//! Actual pin menu, encoder and cache. Only the clipboard boundary and its sequence are synthetic.
use super::*;
use crate::desktop::{self, workspace_window_fixture as windows_fixture};
use std::{
    fs,
    time::{Duration, Instant},
};

struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let parent = project.join(".tmp");
        let _dirs = crate::install_file_leases::shared_directories(&parent).unwrap();
        let root = parent.join(format!(
            "f15-{:?}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn pngs(&self) -> Vec<PathBuf> {
        self.0
            .join("clipboard_cache")
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|v| v == "png"))
            .collect()
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".tmp")
            .canonicalize()
            .unwrap();
        assert_eq!(
            self.0.canonicalize().unwrap().parent(),
            Some(parent.as_path())
        );
        let cache = self.0.join("clipboard_cache");
        if cache.exists() {
            let pins = crate::install_file_leases::shared_directories(&cache).unwrap();
            for e in cache.read_dir().unwrap() {
                fs::remove_file(e.unwrap().path()).unwrap();
            }
            drop(pins);
            fs::remove_dir(cache).unwrap();
        }
        fs::remove_dir(&self.0).unwrap();
    }
}
fn wait(s: &State) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !s.ai_path.borrow().job.as_ref().unwrap().is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
#[test]
fn mosaic_and_blur_are_baked_before_the_path_is_offered() {
    use crate::{editor::Tool, viewport::Point};
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = Root::new();
        let pixels = (0..64 * 48)
            .flat_map(|n| {
                if n % 2 == 0 {
                    [255u8; 4]
                } else {
                    [0, 0, 0, 255]
                }
            })
            .collect::<Vec<_>>();
        let doc = desktop::document_window::DocumentWindow::create(
            windows_fixture::register(),
            State::new(
                Some(desktop::image::Image {
                    width: 64,
                    height: 48,
                    pixels: pixels.clone().into(),
                }),
                true,
            )
            .unwrap(),
            false,
        )
        .unwrap();
        for tool in [Tool::Mosaic, Tool::Blur] {
            {
                let mut c = doc.state.canvas.borrow_mut();
                c.pinned = true;
                let e = &mut c.editor;
                let p = Point { x: 8., y: 5. };
                if tool == Tool::Blur {
                    let blur = crate::blur_image::BlurImage::new(
                        64,
                        48,
                        [125u8, 123, 129, 255].repeat(64 * 48).into(),
                        8,
                    )
                    .unwrap();
                    e.begin_blur(p, blur).unwrap();
                } else {
                    e.begin(tool, p).unwrap();
                }
                e.mark_effect_rect().unwrap();
                e.extend(Point { x: 32., y: 40. }).unwrap();
                assert!(e.commit());
            }
            let writes = desktop::clipboard::capture_extension_copy(|| {
                start_at(doc.window.0, &doc.state, root.0.clone(), 51).unwrap();
                wait(&doc.state);
                finish(doc.window.0, &doc.state, || 51).unwrap();
            });
            assert_eq!(writes.len(), 1);
            let path = String::from_utf16(writes[0].strip_suffix(&[0]).unwrap()).unwrap();
            assert!(root.pngs().contains(&PathBuf::from(&path)));
            let img = desktop::export::decode_png(fs::read(path).unwrap());
            let at = |x: usize| &img.pixels[(64 * 22 + x) * 4..(64 * 22 + x + 1) * 4];
            assert_eq!(at(20), at(21), "{tool:?}: stripe detail survived");
            assert_ne!(at(2), at(3), "{tool:?}: unmasked reference lost");
            assert!(doc.state.canvas.borrow_mut().editor.undo());
        }
        assert_eq!(root.pngs().len(), 2);
    });
}
#[test]
fn private_pin_offers_only_a_leased_flat_png_path_and_revokes_stale_publication() {
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = Root::new();
        let doc = desktop::document_window::DocumentWindow::create(
            windows_fixture::register(),
            State::new(None, false).unwrap(),
            false,
        )
        .unwrap();
        let (h, s) = (doc.window.0, &*doc.state);
        *s.canvas.borrow_mut() = desktop::edit_properties::redaction_output_tests::fixture(true);
        let menu = desktop::context_menu::build(s).unwrap();
        assert_ne!(GetMenuState(menu.0, COMMAND as u32, MF_BYCOMMAND), u32::MAX);
        drop(menu);
        let copies = desktop::clipboard::capture_extension_copy(|| {
            start_at(h, s, root.0.clone(), 17).unwrap();
            assert!(start_at(h, s, root.0.clone(), 17).is_err());
            wait(s);
            finish(h, s, || 17).unwrap();
        });
        assert_eq!(copies.len(), 1);
        let units = &copies[0];
        assert_eq!(units.last(), Some(&0));
        let path = PathBuf::from(String::from_utf16(&units[..units.len() - 1]).unwrap());
        assert!(path.is_absolute());
        assert_eq!(root.pngs(), vec![path.clone()]);
        assert_eq!(path.file_name().unwrap(), "otter-context.png");
        let image = desktop::export::decode_png(fs::read(&path).unwrap());
        assert_eq!((image.width, image.height), (64, 64));
        for (x, y, expected) in [
            (10, 10, [64, 64, 64, 255]),
            (20, 20, [64, 64, 64, 255]),
            (30, 30, [64, 64, 64, 255]),
            (0, 0, [31, 77, 95, 255]),
        ] {
            assert_eq!(
                &image.pixels[(64 * y + x) * 4..(64 * y + x + 1) * 4],
                &expected
            );
        }
        assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
        let rejected = desktop::clipboard::capture_extension_copy(|| {
            for revoke in ["new clipboard", "source edit", "superseded", "overlay"] {
                start_at(h, s, root.0.clone(), 18).unwrap();
                wait(s);
                match revoke {
                    "source edit" => {
                        assert!(s.canvas.borrow_mut().editor.undo());
                    }
                    "superseded" => s.copy_authority.borrow().store(true, Ordering::Release),
                    "overlay" => {
                        let mut c = s.canvas.borrow_mut();
                        c.extension_views = Some(
                            desktop::extension_visuals::Views::prepare(Vec::new(), [64.; 2])
                                .unwrap()
                                .bind(&c, None),
                        );
                    }
                    _ => {}
                }
                assert!(finish(h, s, || if revoke == "new clipboard" { 19 } else { 18 }).is_err());
            }
            assert!(!eligible(s));
            s.canvas.borrow_mut().extension_views = None;
            s.canvas
                .borrow_mut()
                .editor
                .begin(
                    crate::editor::Tool::Brush,
                    crate::viewport::Point::default(),
                )
                .unwrap();
            assert!(!eligible(s));
            assert!(start_at(h, s, root.0.clone(), 18).is_err());
            let menu = desktop::context_menu::build(s).unwrap();
            assert_eq!(GetMenuState(menu.0, COMMAND as u32, MF_BYCOMMAND), u32::MAX);
        });
        assert!(rejected.is_empty());
        assert_eq!(root.pngs(), vec![path.clone()]);
        drop(doc);
        assert!(fs::OpenOptions::new().write(true).open(path).is_ok());
    });
}
