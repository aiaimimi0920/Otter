//! Real BUTTON/commit credentials/feedback reclamation; inject a receiver only at the clipboard boundary without reading/writing the user's clipboard.
use super::projection::{caption, tooltip, LanguageReset};
use super::*;
use crate::desktop::{local_ocr_job as offline, pin_settings::text as cached};
use crate::ui_text::{self, DisplayLanguage};
use crate::unit_attachment_store::tests as store_fixture;
use std::cell::Cell;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODA_DRAWENTIRE, ODT_BUTTON};
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.dc, self.old);
            }
            if !self.bitmap.is_invalid() {
                assert!(DeleteObject(self.bitmap.into()).as_bool());
            }
            assert!(DeleteDC(self.dc).as_bool());
        }
    }
}
unsafe fn painted(hwnd: HWND) -> Vec<u8> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect).unwrap();
    assert!((1..=512).contains(&rect.right) && (1..=512).contains(&rect.bottom));
    let mut dib = Dib {
        dc: CreateCompatibleDC(None),
        bitmap: HBITMAP::default(),
        old: HGDIOBJ::default(),
    };
    assert!(!dib.dc.is_invalid());
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: rect.right,
            biHeight: -rect.bottom,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    dib.bitmap = CreateDIBSection(Some(dib.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
    dib.old = SelectObject(dib.dc, dib.bitmap.into());
    let length = rect.right as usize * rect.bottom as usize * 4;
    std::ptr::write_bytes(bits.cast::<u8>(), 0xa5, length);
    let draw = DRAWITEMSTRUCT {
        CtlType: ODT_BUTTON,
        itemAction: ODA_DRAWENTIRE,
        hwndItem: hwnd,
        hDC: dib.dc,
        rcItem: rect,
        ..Default::default()
    };
    assert_eq!(
        SendMessageW(
            GetParent(hwnd).unwrap(),
            WM_DRAWITEM,
            None,
            Some(LPARAM(&draw as *const _ as isize))
        )
        .0,
        1
    );
    assert!(GdiFlush().as_bool());
    let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
    assert!(pixels.iter().any(|v| *v != 0xa5));
    pixels
}
unsafe fn populated() -> Fixture {
    let f = Fixture::new();
    let raw = serde_json::value::RawValue::from_string("{\"revision\":4}".into()).unwrap();
    *f.state.extension_document.borrow_mut() = crate::desktop::extension_document::Owner::restore(
        store_fixture::store(crate::sticker_extra_text::tests::attachments(
            " 原文😀\n全文 ",
            " 译文\n全文 ",
        )),
        Some(&raw),
    );
    f
}
unsafe fn queue_click(f: &Fixture, window: HWND, id: u16) {
    SendMessageW(field(window, id), BM_CLICK, None, None);
    let mut message = MSG::default();
    assert!(PeekMessageW(
        &mut message,
        Some(f.owner.0),
        super::super::super::super::EXECUTE,
        super::super::super::super::EXECUTE,
        PM_REMOVE
    )
    .as_bool());
    assert_eq!(message.wParam.0, id as usize);
    assert_eq!(message.lParam.0, neuro_mini_ui::PANEL);
}
unsafe fn invoke(
    f: &Fixture,
    window: HWND,
    id: u16,
    publish: impl FnOnce(&str, &dyn Fn() -> bool) -> Result<()>,
) {
    queue_click(f, window, id);
    settings::execute_with(f.owner.0, &f.state, id, |owner, state, id| {
        cached::copy_with(owner, state, id, publish)
    })
    .unwrap();
    refresh(&f.state);
}
#[test]
fn actual_copy_buttons_share_a_row_copy_hidden_full_text_and_keep_document_and_tool_state() {
    let _reset = LanguageReset(ui_text::current_language());
    for language in DisplayLanguage::ALL {
        ui_text::set_language(language);
        unsafe {
            let f = populated();
            let window = open(&f);
            let stamp = f.state.canvas.borrow().editor.document_stamp();
            let attachment = f.state.extension_document.borrow().stamp();
            let mut first = RECT::default();
            let mut second = RECT::default();
            let controls = [
                field(window, cached::OCR),
                field(window, cached::TRANSLATION),
            ];
            for display in DisplayLanguage::ALL {
                ui_text::set_language(display);
                refresh(&f.state);
                for ((id, key), hwnd) in [
                    (cached::OCR, "pin-copy-ocr"),
                    (cached::TRANSLATION, "pin-copy-translation"),
                ]
                .into_iter()
                .zip(controls)
                {
                    assert_eq!(field(window, id), hwnd);
                    assert_eq!(caption(hwnd), ui_text::text(key));
                    assert_eq!(tooltip(window, hwnd), ui_text::text(key));
                }
                GetWindowRect(field(window, cached::OCR), &mut first).unwrap();
                GetWindowRect(field(window, cached::TRANSLATION), &mut second).unwrap();
                assert_eq!(first.top, second.top);
                assert!(first.right < second.left);
                let width = (72 * GetDpiForWindow(window).max(96) as i32 + 48) / 96;
                assert_eq!(first.right - first.left, width);
                assert_eq!(second.right - second.left, width);
            }
            ui_text::set_language(language);
            refresh(&f.state);
            let opacity_floor_locked = f.state.opacity_floor_locked.get();
            for (id, expected) in [
                (cached::OCR, " 原文😀\n全文 "),
                (cached::TRANSLATION, " 译文\n全文 "),
            ] {
                assert!(IsWindowEnabled(field(window, id)).as_bool());
                let before = painted(field(window, id));
                invoke(&f, window, id, |text, current| {
                    assert!(current());
                    assert_eq!(text, expected);
                    Ok(())
                });
                assert_eq!(f.state.opacity_floor_locked.get(), opacity_floor_locked);
                // The Action's HWND name is an accessibility label; visible feedback requires checking actual owner-drawn output.
                assert_ne!(painted(field(window, id)), before);
                assert_eq!(caption(field(window, id)), ui_text::text("pin-text-copied"));
                assert_eq!(
                    tooltip(window, field(window, id)),
                    ui_text::text("pin-text-copied")
                );
            }
            assert!(stamp.matches(&f.state.canvas.borrow().editor));
            assert!(attachment.matches(&f.state.extension_document.borrow()));
            assert_eq!(f.state.canvas.borrow().tool, crate::editor::Tool::Select);
            assert!(!crate::desktop::extension_commands::busy(&f.state));
            assert!(f.state.error.borrow().is_none());
        }
    }
}
#[test]
fn copy_feedback_is_icon_only_with_complete_localized_tooltips() {
    let _reset = LanguageReset(ui_text::current_language());
    unsafe {
        let f = populated();
        let panel = open(&f);
        let control = field(panel, cached::OCR);
        let mut faces = [None, None];
        for language in DisplayLanguage::ALL {
            ui_text::set_language(language);
            for copied in [true, false] {
                invoke(&f, panel, cached::OCR, |_, _| {
                    if copied {
                        Ok(())
                    } else {
                        Err(windows::core::Error::new(
                            E_ACCESSDENIED,
                            "synthetic copy failure",
                        ))
                    }
                });
                assert_eq!(field(panel, cached::OCR), control);
                let label = ui_text::text(if copied {
                    "pin-text-copied"
                } else {
                    "pin-text-copy-failed"
                });
                assert_eq!(caption(control), label);
                assert_eq!(tooltip(panel, control), label);
                // Accessibility and tooltip names change language; the owner-drawn glyph never does.
                let pixels = painted(control);
                let reference = faces[usize::from(copied)].get_or_insert_with(|| pixels.clone());
                assert!(
                    *reference == pixels,
                    "language-specific button face: {language:?}"
                );
            }
        }
        assert!(faces[0] != faces[1]);
    }
}
#[test]
fn empty_or_stale_translation_disables_only_its_button_and_queued_old_copy_is_rejected() {
    unsafe {
        {
            let f = Fixture::new();
            let window = open(&f);
            assert!(IsWindowEnabled(field(window, cached::OCR)).as_bool());
            assert!(!IsWindowEnabled(field(window, cached::TRANSLATION)).as_bool());
            assert_eq!(
                tooltip(window, field(window, cached::OCR)),
                ui_text::text("pin-recognize-copy")
            );
            assert_eq!(
                caption(field(window, cached::TRANSLATION)),
                ui_text::text("pin-run-translation")
            );
            assert!(IsWindowEnabled(field(window, settings::OPACITY)).as_bool());
        }
        let f = populated();
        let window = open(&f);
        let called = Cell::new(false);
        let before = painted(field(window, cached::TRANSLATION));
        invoke(&f, window, cached::TRANSLATION, |_, current| {
            // A source generation change before publication must invalidate the same production credential without clearing the original clipboard.
            f.state
                .extension_document
                .borrow_mut()
                .store
                .visibility(&[("neuro.official/ocr.result", true)])
                .unwrap();
            assert!(!current());
            called.set(true);
            Ok(())
        });
        assert!(called.get());
        assert_eq!(painted(field(window, cached::TRANSLATION)), before);
        queue_click(&f, window, cached::OCR);
        f.state.extension_document.borrow_mut().store = Default::default();
        settings::execute_with(f.owner.0, &f.state, cached::OCR, |_, _, _| {
            panic!("stale click reached clipboard")
        })
        .unwrap();
        refresh(&f.state);
        assert!(IsWindowEnabled(field(window, cached::OCR)).as_bool());
        assert_eq!(
            caption(field(window, cached::OCR)),
            ui_text::text("pin-recognize-copy")
        );
    }
}
#[test]
fn offline_full_text_including_qr_beats_hidden_attachments_but_preserves_translation() {
    unsafe {
        let f = populated();
        let window = open(&f);
        let code = otter_core::native_ocr_codes::DecodedCode {
            format: "QRCode".into(),
            text: "QR-123".into(),
            bounds: None,
        };
        offline::seed_for_test(&f.state, "本地😀", &[code]);
        refresh(&f.state);
        assert!(offline::overlay_token(&f.state).is_none());
        for (id, expected) in [
            (cached::OCR, "本地😀\nQR-123"),
            (cached::TRANSLATION, " 译文\n全文 "),
        ] {
            let called = Cell::new(false);
            invoke(&f, window, id, |text, current| {
                assert!(current());
                assert_eq!(text, expected);
                called.set(true);
                Ok(())
            });
            assert!(called.get());
        }
        assert!(!crate::desktop::extension_commands::busy(&f.state));
    }
}

#[test]
fn unlocated_text_copies_but_replaced_cache_and_changed_pixels_invalidate_clicks() {
    unsafe {
        let f = Fixture::new();
        let window = open(&f);
        let control = field(window, cached::OCR);
        offline::seed_for_test(&f.state, "first", &[]);
        refresh(&f.state);
        assert_eq!(tooltip(window, control), ui_text::text("pin-copy-ocr"));
        queue_click(&f, window, cached::OCR);
        offline::seed_for_test(&f.state, "second", &[]);
        settings::execute_with(f.owner.0, &f.state, cached::OCR, |_, _, _| {
            panic!("old click reached newer OCR generation")
        })
        .unwrap();
        refresh(&f.state);
        let called = Cell::new(false);
        invoke(&f, window, cached::OCR, |text, current| {
            assert_eq!(text, "second");
            assert!(current());
            f.state.canvas.borrow_mut().image.as_mut().unwrap().pixels =
                vec![127; 64 * 64 * 4].into();
            assert!(!current());
            called.set(true);
            Ok(())
        });
        assert!(called.get());
        assert!(offline::cached_payload(&f.state).is_none());
        assert_eq!(
            tooltip(window, field(window, cached::OCR)),
            ui_text::text("pin-recognize-copy")
        );
    }
}
#[test]
fn failed_copy_has_local_feedback_timer_resets_it_and_toolbar_close_cleans_it_up() {
    unsafe {
        let f = populated();
        let window = open(&f);
        let before = painted(field(window, cached::OCR));
        invoke(&f, window, cached::OCR, |_, _| {
            Err(windows::core::Error::new(
                E_ACCESSDENIED,
                "synthetic clipboard busy",
            ))
        });
        let failed = painted(field(window, cached::OCR));
        assert_ne!(failed, before);
        SendMessageW(f.owner.0, WM_TIMER, Some(WPARAM(cached::TIMER)), None);
        assert_eq!(painted(field(window, cached::OCR)), failed);
        // Advance only the feedback deadline; exercise the same HWND message and paint path.
        cached::set_feedback_deadline(&f.state, std::time::Instant::now());
        SendMessageW(f.owner.0, WM_TIMER, Some(WPARAM(cached::TIMER)), None);
        assert_eq!(painted(field(window, cached::OCR)), before);
        assert!(KillTimer(Some(f.owner.0), cached::TIMER).is_err());
        invoke(&f, window, cached::OCR, |_, current| {
            assert!(current());
            Ok(())
        });
        let success = painted(field(window, cached::OCR));
        assert_ne!(success, before);
        assert_ne!(success, failed);
        close(f.owner.0, &f.state);
        assert!(!settings::is_open(&f.state));
        assert!(KillTimer(Some(f.owner.0), cached::TIMER).is_err());
        assert_eq!(f.state.canvas.borrow().tool, crate::editor::Tool::Pan);
    }
}
