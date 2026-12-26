//! Actual pin menu, encoder and cache. Only the clipboard boundary and its sequence are synthetic.
use super::*;
use crate::desktop::{self, workspace_window_fixture as windows_fixture};
use std::fs;

pub(super) struct Root(pub(super) PathBuf);
fn parent() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join(".tmp")
}
impl Root {
    pub(super) fn new() -> Self {
        let parent = parent();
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
        let parent = parent().canonicalize().unwrap();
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
pub(super) fn wait(s: &State) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !s.ai_path.borrow().job.as_ref().unwrap().is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
unsafe fn document(state: State) -> desktop::document_window::DocumentWindow {
    desktop::document_window::DocumentWindow::create(windows_fixture::register(), state, false)
        .unwrap()
}
unsafe fn redacted_pin() -> desktop::document_window::DocumentWindow {
    let doc = document(State::new(None, false).unwrap());
    *doc.state.canvas.borrow_mut() =
        desktop::edit_properties::redaction_output_tests::fixture(true);
    doc
}
#[test]
fn cancellation_or_expiry_at_final_offer_refuses_path_and_releases_new_lease() {
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = Root::new();
        let doc = redacted_pin();
        let (h, s) = (doc.window.0, &*doc.state);
        for cancel in [false, true] {
            start_at(h, s, root.0.clone(), 17).unwrap();
            wait(s);
            let expires = s.ai_path.borrow().job.as_ref().unwrap().expires;
            let before = expires - Duration::from_nanos(1);
            let checks = std::cell::Cell::new(0);
            let writes = desktop::clipboard::capture_extension_copy(|| {
                let error = finish_with_clock(
                    h,
                    s,
                    || 17,
                    || {
                        let check = checks.get();
                        checks.set(check + 1);
                        if check == 0 {
                            return before;
                        }
                        if cancel {
                            s.copy_authority.borrow().store(true, Ordering::Release);
                            before
                        } else {
                            expires
                        }
                    },
                )
                .unwrap_err();
                assert_eq!(error.code(), E_ABORT);
            });
            assert_eq!(checks.get(), 2);
            assert!(writes.is_empty() && s.ai_path.borrow().lease.is_none());
        }
        // Already committed cache receipts persist; refusal does not pin either file.
        assert_eq!(root.pngs().len(), 2);
        for path in root.pngs() {
            assert!(fs::OpenOptions::new().write(true).open(path).is_ok());
        }
    });
}
#[test]
fn in_flight_job_is_cancelled_immediately_on_expiry_or_sequence_change() {
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let doc = redacted_pin();
        let (h, s) = (doc.window.0, &*doc.state);
        for expired in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let now = Instant::now();
            let expires = now + OFFER_TTL;
            let stamp = display_snapshot::Stamp::capture(&s.canvas.borrow(), None);
            s.ai_path.borrow_mut().job = Some(Job {
                cancel: cancel.clone(),
                stamp,
                base: s.canvas.borrow().image.as_ref().unwrap().pixels.downgrade(),
                private: false,
                bundle: None,
                sequence: 17,
                expires,
                worker: Some(otter_core::unwind::spawn_typed_unnamed(move || {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                    Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "cancelled",
                    ))
                })),
            });
            assert!(!cancel.load(Ordering::Acquire));
            finish_with_clock(
                h,
                s,
                || if expired { 17 } else { 18 },
                || if expired { expires } else { now },
            )
            .unwrap();
            assert!(cancel.load(Ordering::Acquire));
            let _ = tx.send(());
            s.ai_path.borrow_mut().job.take();
        }
    });
}
#[test]
fn ai_bundle_binds_flat_png_to_explicit_mode_and_refuses_a_late_policy_change() {
    use crate::viewport::Point;
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = Root::new();
        let doc = redacted_pin();
        let (h, s) = (doc.window.0, &*doc.state);
        {
            let mut canvas = s.canvas.borrow_mut();
            canvas
                .editor
                .insert_serial(Point { x: 48., y: 48. }, 8., "Arial")
                .unwrap()
                .unwrap();
            let metadata = serde_json::json!({"kind":"region","sourceRect":{
                "x": -16, "y": 2, "w": 64, "h": 64, "other": "nested-secret"
            }, "captureBackend":"gdi", "extension":"unknown-secret"});
            canvas.attach_capture(Some(
                desktop::canvas::CaptureSource::from_session(&metadata.to_string()).unwrap(),
            ));
        }
        let copy = || {
            let menu = desktop::context_menu::build(s).unwrap();
            assert_eq!(
                GetMenuState(menu.0, BUNDLE as u32, MF_BYCOMMAND),
                MF_STRING.0
            );
            let mut label = [0u16; 128];
            let n = GetMenuStringW(menu.0, BUNDLE as u32, Some(&mut label), MF_BYCOMMAND);
            let key = if s.force_redaction() {
                "ai-bundle-private"
            } else {
                "ai-bundle-copy"
            };
            assert_eq!(String::from_utf16(&label[..n as usize]).unwrap(), text(key));
            assert!(!text(key).ends_with('…'));
            let offered = desktop::clipboard::capture_extension_copy(|| {
                launch(h, s, root.0.clone(), 42, true).unwrap();
                wait(s);
                finish(h, s, || 42).unwrap();
            });
            assert_eq!(offered.len(), 1);
            let json = String::from_utf16(offered[0].strip_suffix(&[0]).unwrap()).unwrap();
            let data: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(data["format"], "otter.ai-context.v1");
            let png = PathBuf::from(data["pngPath"].as_str().unwrap());
            assert!(root.pngs().contains(&png));
            let flat = desktop::export::decode_png(fs::read(&png).unwrap());
            assert_eq!((flat.width, flat.height), (64, 64));
            assert_eq!(&flat.pixels[(64 * 20 + 20) * 4..][..4], &[64, 64, 64, 255]);
            assert!(fs::OpenOptions::new().write(true).open(png).is_err());
            data
        };
        let normal = copy();
        assert_eq!(normal["details"]["annotations"][0]["text"], "1");
        assert_eq!(normal["details"]["capture"]["sourceRect"]["x"], -16);
        assert!(!normal.to_string().contains("secret"));
        launch(h, s, root.0.clone(), 43, true).unwrap();
        wait(s);
        let mut policy = s.pin_interaction.get();
        policy.force_redaction = true;
        s.pin_interaction.set(policy);
        let stale = desktop::clipboard::capture_extension_copy(|| {
            assert_eq!(finish(h, s, || 43).unwrap_err().code(), E_ABORT);
        });
        assert!(stale.is_empty());
        assert_eq!(root.pngs().len(), 1);
        let private = copy();
        assert_eq!(
            private,
            serde_json::json!({"format":"otter.ai-context.v1","pngPath":private["pngPath"],"width":64,"height":64})
        );
        assert_eq!(root.pngs().len(), 2);
    });
}
#[test]
fn mosaic_and_blur_are_baked_before_the_path_is_offered() {
    use crate::{editor::Tool, viewport::Point};
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = Root::new();
        let pixels = [[255u8; 4], [0, 0, 0, 255]].concat().repeat(64 * 48 / 2);
        let doc = document(
            State::new(
                Some(desktop::image::Image {
                    width: 64,
                    height: 48,
                    pixels: pixels.into(),
                }),
                true,
            )
            .unwrap(),
        );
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
        let doc = redacted_pin();
        let (h, s) = (doc.window.0, &*doc.state);
        {
            let mut c = s.canvas.borrow_mut();
            c.extension_views = Some(
                desktop::extension_visuals::Views::prepare(Vec::new(), [64.; 2])
                    .unwrap()
                    .bind(&c, None),
            );
        }
        assert!(eligible(s), "an empty bound view has no overlay pixels");
        let menu = desktop::context_menu::build(s).unwrap();
        assert_eq!(
            GetMenuState(menu.0, COMMAND as u32, MF_BYCOMMAND),
            MF_STRING.0
        );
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
                        let visual = crate::extension_visual::local_ocr(&serde_json::json!({
                            "id":"ocr-overlay-root", "type":"stack", "children":[{
                                "id":"ocr-code-text-0", "type":"text", "props":{"text":"Decoded", "selectable":true}
                            }]
                        }), 1).unwrap();
                        c.extension_views = Some(
                            desktop::extension_visuals::Views::prepare(vec![visual], [64.; 2])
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
