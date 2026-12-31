//! Authorized TLS peer, real off-thread encoding and UI rendezvous.
use super::*;
use crate::desktop::{clipboard, sensitive_review};
#[test]
fn auto_redaction_worker_applies_only_to_the_original_base_and_discards_other_effects() {
    unsafe {
        for replace in [false, true] {
            let data = catalog();
            let mut f = Fixture::new(&data);
            let (sent, rx) = mpsc::channel();
            let (identity, server) = peer::peer(move |p| {
                handshake(p, data);
                authorize(p, OCR, false);
                let mut value = ocr();
                value["payload"]["textBlocks"] =
                    json!([{"text":"example@test.org","left":5,"top":3,"width":45,"height":15}]);
                let r = complete(p, OCR, value);
                assert!(r["params"]["resourceUploads"][0]["dataBase64"].is_string());
                sent.send(()).unwrap()
            });
            let (wake, wake_rx) = mpsc::channel();
            f.owner.test_set_notify(Arc::new(move || {
                let _ = wake.send(());
            }));
            let hwnd = f.documents[0].window.0;
            let writes = clipboard::capture_extension_copy(|| {
                // Exercise the Loom fallback even on machines that can start offline OCR.
                sensitive_review::auto_redact_with(hwnd, f.state(), |_, _| false).unwrap();
                assert_eq!(requested_command(f.state()).as_deref(), Some(OCR));
                f.owner.process_with(&f.documents, &Default::default(), || {
                    Source::Fixed(identity)
                });
                wake_rx.recv_timeout(Duration::from_secs(8)).unwrap();
                f.tick();
                rx.recv_timeout(Duration::from_secs(8)).unwrap();
                if replace {
                    let mut c = f.state().canvas.borrow_mut();
                    c.image.as_mut().unwrap().pixels = vec![22; 64 * 32 * 4].into();
                }
                f.finish()
            });
            server.join().unwrap();
            assert!(writes.is_empty());
            assert!(f
                .state()
                .extension_document
                .borrow()
                .store
                .items()
                .is_empty());
            let mut c = f.state().canvas.borrow_mut();
            assert_eq!(c.editor.elements().len(), if replace { 0 } else { 1 });
            if !replace {
                assert!(c.editor.undo());
                assert!(c.editor.elements().is_empty())
            }
        }
    }
}
