//! One cancellable repair per live EDIT. Only immutable source pixels cross
//! threads; the HWND, timer, and pending confirmation stay on the UI thread.
use super::{Patch, Source};
use crate::desktop::popup_frozen_worker::{Job, Slot};
use otter_core::translation_inpaint::{inpaint_block_cancellable, Error as InpaintError};
use std::{
    cell::{Cell, OnceCell, RefCell},
    sync::atomic::Ordering,
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*,
        UI::WindowsAndMessaging::{KillTimer, SetTimer},
    },
};

pub(in crate::desktop) const TIMER: usize = 0x4f545250;

#[derive(Default)]
pub(in crate::desktop) struct Repair {
    input: Option<HWND>,
    job: RefCell<Option<Job<Result<Patch>>>>,
    ready: OnceCell<Patch>,
    pub(in crate::desktop) notice: Cell<Option<u32>>,
}

pub(in crate::desktop) fn failure(error: InpaintError) -> Error {
    match error {
        InpaintError::Geometry => E_INVALIDARG,
        InpaintError::Budget => E_OUTOFMEMORY,
        InpaintError::Cancelled => E_ABORT,
    }
    .into()
}

impl Repair {
    pub(in crate::desktop) fn new(input: HWND) -> Self {
        Self {
            input: Some(input),
            ..Self::default()
        }
    }

    pub(in crate::desktop) fn ready(&self) -> Option<&Patch> {
        self.ready.get()
    }

    pub(in crate::desktop) fn pending(&self) -> bool {
        self.job.borrow().is_some()
    }

    pub(super) fn request(&self, source: &Source) -> Result<Option<&Patch>> {
        if self.ready().is_some() || self.pending() {
            return Ok(self.ready());
        }
        let (size, rect, frost) = (source.size, source.rect, source.frost);
        if let Some(input) = self.input.filter(|_| rect.width * rect.height >= 16 * 1024) {
            let pixels = source.pixels.clone();
            let job = Slot::default().start_output("otter-ocr-draft", move |stop| {
                inpaint_block_cancellable(&pixels, size, rect, frost, &|| {
                    stop.load(Ordering::Acquire)
                })
                .map_err(failure)
            })?;
            if unsafe { SetTimer(Some(input), TIMER, 32, None) } == 0 {
                return Err(Error::new(E_FAIL, "Cannot schedule OCR repair preview"));
            }
            *self.job.borrow_mut() = Some(job);
        } else {
            let _ = self.ready.set(source.patch(&|| false)?);
        }
        Ok(self.ready())
    }

    pub(in crate::desktop) fn poll(&self) -> Result<bool> {
        let mut job = self.job.borrow_mut();
        let Some(result) = job.as_mut().and_then(Job::poll) else {
            return Ok(false);
        };
        job.take();
        // An EDIT's remaining timers are also destroyed by HWND teardown.
        unsafe {
            let _ = KillTimer(self.input, TIMER);
        }
        let patch = result.map_err(|_| Error::new(E_FAIL, "OCR repair worker failed"))??;
        let _ = self.ready.set(patch);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{
        self as host,
        image::Image,
        translation_blocks::Blocks,
        translation_editor_window::{Window, DONE},
        translation_export_bake::{Data, Map},
        translation_overrides::Table,
    };
    use std::time::{Duration, Instant};
    use windows::{
        core::w,
        Win32::UI::{Input::KeyboardAndMouse::VK_RETURN, WindowsAndMessaging::*},
    };

    #[test]
    fn incremental_ocr_commit_matches_rebuild_when_other_rows_survive_reset() {
        let _apt = host::Apartment::new().unwrap();
        let mut raw = vec![255; 200 * 96 * 4];
        for y in 14..65 {
            for x in (22..78).step_by(5) {
                raw[(y * 200 + x) * 4..][..3].fill(20);
            }
        }
        let image = Image {
            width: 200,
            height: 96,
            pixels: raw.into(),
        };
        for second in [42, 26] {
            let blocks = Blocks::read_local_ocr(
                &serde_json::json!({
                "sourceWidth":200,"sourceHeight":96,"textBlocks":[
                    {"left":20,"top":10,"width":64,"height":24,"text":"Original"},
                    {"left":20,"top":second,"width":70,"height":24,"text":"Second"}
                ]}),
                "test",
                1,
                (200, 96),
                crate::crop_geometry::Rect {
                    x: 0.,
                    y: 0.,
                    width: 200.,
                    height: 96.,
                },
            )
            .unwrap();
            assert_eq!(blocks.items.len(), 2);
            let mut table = Table::default();
            let mut data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
            for (index, value) in [
                (1, Some("New")),
                (0, Some("")),
                (0, Some("Other")),
                (0, None),
                (1, None),
            ] {
                assert!(table.change(&blocks.key, index, value.map(str::to_owned)));
                let edits = table.load(&blocks.key);
                data = data.edit_ocr(&image, &blocks, edits, index, None).unwrap();
                let full = Data::prepare(&image, &blocks, data.map, edits).unwrap();
                assert!(
                    data.base.pixels[..] == full.base.pixels[..],
                    "y={second}, index={index}, value={value:?}"
                );
                for (row, expected) in data.blocks.iter().zip(full.blocks.iter()) {
                    assert_eq!(row.text, expected.text);
                }
            }
            assert!(data.base.pixels.same_storage(&image.pixels));
        }
    }

    #[test]
    fn large_ocr_draft_defers_enter_and_reuses_exact_patch() {
        host::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _apt = host::Apartment::new().unwrap();
            windows::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState(&[0; 256]).unwrap();
            let (width, height) = (3840, 2160);
            let mut raw = vec![255; (width * height * 4) as usize];
            for y in 0..68 {
                for x in 0..1028 {
                    let at = (y * width as usize + x) * 4;
                    raw[at..at + 3].fill(if (x + y) % 2 == 0 { 20 } else { 240 });
                }
            }
            let image = Image {
                width,
                height,
                pixels: raw.into(),
            };
            let blocks = Blocks::read_local_ocr(
                &serde_json::json!({
                "sourceWidth":width,"sourceHeight":height,"textBlocks":[
                    {"left":2,"top":2,"width":1024,"height":64,"text":"Original"},
                    {"left":20,"top":100,"width":110,"height":24,"text":"Second"}
                ]}),
                "test",
                1,
                (width, height),
                crate::crop_geometry::Rect {
                    x: 0.,
                    y: 0.,
                    width: width as f64,
                    height: height as f64,
                },
            )
            .unwrap();
            let data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
            let doc = host::document_window::DocumentWindow::create(
                host::workspace_window_fixture::register(),
                host::State::new(Some(image.clone()), true).unwrap(),
                false,
            )
            .unwrap();
            let owner = doc.window.0;
            let open = || {
                Window::new(
                    owner,
                    [2., 2., 1026., 66.],
                    [1., 1.],
                    1,
                    data.blocks[0].clone(),
                    data.theme(0),
                )
                .unwrap()
            };
            let window = open();
            let input = window.hwnd();
            assert!(!window.repair.pending() && window.repair.ready().is_none());
            let start = Instant::now();
            SetWindowTextW(input, w!("First edit")).unwrap();
            let draft = start.elapsed();
            let stop = window.repair.job.borrow().as_ref().unwrap().cancel.clone();
            SendMessageW(input, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
            let mut first = MSG::default();
            assert!(PeekMessageW(&mut first, Some(owner), DONE, DONE, PM_REMOVE).as_bool());
            assert!(window
                .notify(first.message, first.wParam, first.lParam)
                .is_none());
            assert_eq!(window.repair.notice.get(), Some(DONE));
            SetWindowTextW(input, w!("Final edit")).unwrap();
            assert!(window.repair.notice.get().is_none());
            assert!(!stop.load(Ordering::Acquire));
            SendMessageW(input, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
            let mut m = MSG::default();
            assert!(PeekMessageW(&mut m, Some(owner), DONE, DONE, PM_REMOVE).as_bool());
            assert!(window.notify(m.message, m.wParam, m.lParam).is_none());
            assert_eq!(window.repair.notice.get(), Some(DONE));
            let deadline = Instant::now() + Duration::from_secs(15);
            while !window.repair.job.borrow().as_ref().unwrap().is_finished() {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            SendMessageW(input, WM_TIMER, Some(WPARAM(TIMER)), None);
            assert!(PeekMessageW(&mut m, Some(owner), DONE, DONE, PM_REMOVE).as_bool());
            assert!(window.notify(m.message, m.wParam, m.lParam).unwrap().commit);
            assert_eq!(window.value().unwrap(), "Final edit");
            let patch = window.repair.ready().unwrap();
            let mut table = Table::default();
            assert!(table.change(&blocks.key, 0, Some(window.value().unwrap())));
            let overrides = table.load(&blocks.key);
            let start = Instant::now();
            let next = data
                .edit_ocr(&image, &blocks, overrides, 0, Some(patch))
                .unwrap();
            eprintln!(
                "ocr-first-draft={draft:?} ocr-ready-commit={:?}",
                start.elapsed()
            );
            assert!(std::sync::Arc::ptr_eq(&data.blocks[1], &next.blocks[1]));
            let full = Data::prepare(&image, &blocks, data.map, overrides).unwrap();
            assert!(next.base.pixels[..] == full.base.pixels[..]);
            assert!(next.base.pixels[..] != image.pixels[..]);
            let reset = next.edit_ocr(&image, &blocks, None, 0, None).unwrap();
            assert!(reset.base.pixels.same_storage(&image.pixels));
            drop(window);
            let cancelled = open();
            SetWindowTextW(cancelled.hwnd(), w!("Discard")).unwrap();
            let stop = cancelled
                .repair
                .job
                .borrow()
                .as_ref()
                .unwrap()
                .cancel
                .clone();
            drop(cancelled);
            assert!(stop.load(Ordering::Acquire));
            assert!(data.base.pixels.same_storage(&image.pixels));
        });
    }
}
