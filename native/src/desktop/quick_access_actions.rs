//! Background QR decode, clipboard copy, zero-modifier OLE drag-out, and Application action/recycle polling
//! for Quick Access (Scheme A).
use super::{
    application::Application, image::Image, open_image::PreparedDocument, quick_access_dock,
};
use crate::workspace_id::UnitId;
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::core::Result;
#[cfg(test)]
use windows::Win32::Foundation::WPARAM;
use windows::Win32::Foundation::{E_HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

pub(super) enum DockAction {
    PinText {
        id: u64,
        text: Arc<str>,
        origin: POINT,
    },
    CopyText {
        id: u64,
        text: Arc<str>,
    },
    PromoteToPin {
        id: u64,
        image: Image,
        origin: POINT,
        center: bool,
        edit: bool,
        meta: Option<super::capture_window_meta::Meta>,
        session_meta: Option<serde_json::Value>,
    },
    RunOcr {
        id: u64,
        image: Image,
        origin: POINT,
    },
    QuickSave {
        id: u64,
        image: Image,
        origin: POINT,
    },
    VaultExport {
        id: u64,
        unit: UnitId,
        meta: Option<super::capture_window_meta::Meta>,
        image: Image,
        origin: POINT,
    },
    CopyImage {
        beautify: bool,
        sequence: u32,
        id: u64,
        image: Image,
    },
    CopyQr {
        id: u64,
        text: String,
    },
}

#[derive(Default)]
pub(super) struct QrScanner {
    queue: VecDeque<(u64, Image)>,
    active: Option<(u64, Arc<AtomicBool>, JoinHandle<Option<String>>)>,
}

impl QrScanner {
    pub(super) fn pending(&self) -> bool {
        self.active.is_some() || !self.queue.is_empty()
    }
    pub(super) fn enqueue(&mut self, id: u64, image: Image) {
        if self.queue.len() >= 20 {
            self.queue.pop_front();
        }
        self.queue.push_back((id, image));
    }

    pub(super) fn cancel_id(&mut self, id: u64) {
        self.queue.retain(|(item_id, _)| *item_id != id);
        if let Some((active_id, cancel, _)) = &self.active {
            if *active_id == id {
                cancel.store(true, Ordering::Release);
            }
        }
    }

    pub(super) fn poll(&mut self) -> Option<(u64, String)> {
        if self
            .active
            .as_ref()
            .is_some_and(|(_, _, h)| h.is_finished())
        {
            let (id, cancel, handle) = self.active.take().unwrap();
            if let Ok(Some(text)) = handle.join() {
                if !cancel.load(Ordering::Acquire) {
                    return Some((id, text));
                }
            }
        }
        if self.active.is_none() {
            if let Some((id, image)) = self.queue.pop_front() {
                let cancel = Arc::new(AtomicBool::new(false));
                let sig = cancel.clone();
                if let Ok(handle) = spawn_typed("otter-qa-qr", move || decode_qr(&image, &sig)) {
                    self.active = Some((id, cancel, handle));
                }
            }
        }
        None
    }

    pub(super) fn shutdown(&mut self) {
        self.queue.clear();
        if let Some((_, cancel, handle)) = self.active.take() {
            cancel.store(true, Ordering::Release);
            let _ = handle.join();
        }
    }
}

fn decode_qr(image: &Image, cancel: &AtomicBool) -> Option<String> {
    crate::native_barcode::decode_primary_qr(
        image.width,
        image.height,
        image.pixels.as_ref(),
        cancel,
    )
}

#[derive(Default)]
pub(super) struct CopyWorker {
    active: Option<(
        u64,
        u32,
        JoinHandle<std::result::Result<super::clipboard_bitmap::Payload, String>>,
    )>,
}

impl CopyWorker {
    pub(super) fn pending(&self) -> bool {
        self.active.is_some()
    }
    pub(super) fn start(
        &mut self,
        id: u64,
        sequence: u32,
        image: Image,
        style: Option<super::export::style::Snapshot>,
    ) -> std::result::Result<(), &'static str> {
        if self.active.is_some() {
            return Err("qa-notice-copy-busy");
        }
        if let Ok(handle) = spawn_typed("otter-qa-copy", move || {
            if let Some(style) = style {
                return style
                    .clipboard_cancellable(
                        &image,
                        &crate::editor::Editor::default(),
                        1.,
                        &AtomicBool::new(false),
                    )
                    .map_err(|e| e.to_string());
            }
            super::export::clipboard_raw(&image).map_err(|e| e.to_string())
        }) {
            self.active = Some((id, sequence, handle));
            return Ok(());
        }
        Err("qa-notice-worker")
    }

    pub(super) fn poll(&mut self) -> Option<(u64, u32, Option<super::clipboard_bitmap::Payload>)> {
        if !self
            .active
            .as_ref()
            .is_some_and(|(_, _, h)| h.is_finished())
        {
            return None;
        }
        let (id, sequence, handle) = self.active.take().unwrap();
        let payload = handle.join().ok().and_then(|result| result.ok());
        Some((id, sequence, payload))
    }

    pub(super) fn shutdown(&mut self) {
        if let Some((_, _, handle)) = self.active.take() {
            let _ = handle.join();
        }
    }
}

type DragPayload = (
    super::drag_batch_prepare::Ready,
    Option<crate::pixels::Pixels>,
);

#[derive(Default)]
pub(super) struct DragController {
    source: u64,
    job: Option<super::drag_batch_prepare::Job>,
    pub dragged_ids: Vec<u64>,
    single_dib_job: Option<JoinHandle<Option<crate::pixels::Pixels>>>,
}

impl DragController {
    pub(super) fn is_busy(&self) -> bool {
        self.job.is_some() || !self.dragged_ids.is_empty()
    }

    pub(super) fn start(
        &mut self,
        source: u64,
        items: Vec<(u64, Image)>,
    ) -> std::result::Result<(), &'static str> {
        if self.is_busy() || items.is_empty() {
            return Err("qa-notice-drag-stage");
        }
        let root = super::drag_input::profile().map_err(|_| "qa-notice-folder")?;
        let single_img = (items.len() == 1).then(|| items[0].1.clone());
        let ids: Vec<u64> = items.iter().map(|(id, _)| *id).collect();
        let inputs: Vec<_> = items
            .into_iter()
            .enumerate()
            .map(|(i, (_, img))| {
                let stem = format!("quick_access_{}_{}x{}", i + 1, img.width, img.height);
                super::drag_prepare::Input::from_quick_access_image(
                    img,
                    root.clone(),
                    stem,
                    Default::default(),
                )
            })
            .collect();
        let job =
            super::drag_batch_prepare::Job::start(inputs).map_err(|_| "qa-notice-drag-stage")?;
        self.source = source;
        self.dragged_ids = ids;
        self.job = Some(job);
        if let Some(img) = single_img {
            // DIB is an optional second format. Files remain available if this encoding fails.
            self.single_dib_job = spawn_typed("otter-qa-dib", move || {
                super::export::clipboard_raw(&img).ok().map(|p| p.dibv5)
            })
            .ok();
        }
        Ok(())
    }

    pub(super) fn take_ready(
        &mut self,
    ) -> Option<(u64, std::result::Result<DragPayload, &'static str>)> {
        let ready = self.job.as_ref().is_some_and(|j| j.is_finished());
        if !ready {
            return None;
        }
        let dib_done = self.single_dib_job.as_ref().is_none_or(|h| h.is_finished());
        if !dib_done {
            return None;
        }
        let mut job = self.job.take().unwrap();
        let dibv5 = self
            .single_dib_job
            .take()
            .and_then(|h| h.join().ok())
            .flatten();
        match job.take_ready() {
            Some(Ok(Some(ready))) => Some((self.source, Ok((ready, dibv5)))),
            Some(Ok(None)) => {
                self.dragged_ids.clear();
                None
            }
            _ => Some((self.source, Err("qa-notice-drag-stage"))),
        }
    }

    pub(super) fn shutdown(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel();
            drop(job);
        }
        if let Some(h) = self.single_dib_job.take() {
            let _ = h.join();
        }
        self.dragged_ids.clear();
    }
}

unsafe fn centered_origin(anchor: POINT, w: u32, h: u32) -> POINT {
    let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        let rc = info.rcWork;
        POINT {
            x: rc.left + ((rc.right - rc.left) - w as i32) / 2,
            y: rc.top + ((rc.bottom - rc.top) - h as i32) / 2,
        }
    } else {
        anchor
    }
}

// Apply the preference once, before selection. Q can then override it in either direction.
pub(super) fn capture_preset(
    state: &super::State,
    preset: Option<otter_core::capture_commit_intent::Intent>,
) -> Option<otter_core::capture_commit_intent::Intent> {
    use otter_core::{capture_commit_intent::Intent, wave3_prefs::AfterCaptureAction};
    preset.or_else(|| {
        (state.quick_access_prefs.get().after_capture == AfterCaptureAction::QuickAccess)
            .then_some(Intent::QuickAccess)
    })
}

pub(super) unsafe fn finalize_delivery(
    state: &super::State,
    delivery: &mut Option<super::capture_input::dynamic::Delivery>,
    remember_rect: Option<RECT>,
    screen: RECT,
    clean: bool,
    shadow: bool,
) {
    use super::capture_input::dynamic::Delivery;
    let origin_pin = crate::desktop::capture_window_clean::pin_origin(screen, clean, shadow);
    if let Some(Delivery::Prepared {
        remember_rect: remember,
        origin,
        ..
    }) = delivery
    {
        *remember = remember_rect;
        *origin = origin_pin;
    } else if let Some(Delivery::QuickAccess {
        remember_rect: remember,
        origin,
        meta,
        image,
    }) = delivery
    {
        *remember = remember_rect;
        *origin = origin_pin;
        *meta = super::capture_window_meta::region(
            &state.naming.borrow(),
            origin_pin,
            image.width,
            image.height,
        );
    }
}

pub(super) unsafe fn enqueue(
    _owner: HWND,
    state: &super::State,
    image: Image,
    origin: POINT,
    remember_rect: Option<RECT>,
    meta: Option<super::capture_window_meta::Meta>,
) -> Result<()> {
    quick_access_dock::enqueue_with_source(None, state, image, origin, remember_rect, meta)
}

pub(super) unsafe fn deliver_long_recording(
    hwnd: HWND,
    state: &super::State,
    output: super::capture_input::long_capture_dialog::Output,
) -> Result<()> {
    let (origin, context) = super::capture_input::dynamic::recording_context(&output)?;
    let image = output.image;
    if state.quick_access_prefs.get().after_capture
        == otter_core::wave3_prefs::AfterCaptureAction::QuickAccess
    {
        let rect = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x.saturating_add(image.width as i32),
            bottom: origin.y.saturating_add(image.height as i32),
        };
        let meta = super::capture_window_meta::region(
            &state.naming.borrow(),
            origin,
            image.width,
            image.height,
        );
        // Promotion must retain the same capture identity as direct pinning.
        quick_access_dock::enqueue_with_source(
            Some(context.metadata(false, false)),
            state,
            image,
            origin,
            Some(rect),
            meta,
        )
    } else {
        super::open_job::start_long_context(hwnd, state, image, origin, context)
    }
}

pub(super) unsafe fn frozen_delivery(
    state: &super::State,
    image: Image,
    origin: POINT,
) -> super::capture_input::dynamic::Delivery {
    if state.quick_access_prefs.get().after_capture
        == otter_core::wave3_prefs::AfterCaptureAction::QuickAccess
    {
        let rect = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x.saturating_add(image.width as i32),
            bottom: origin.y.saturating_add(image.height as i32),
        };
        let meta = super::capture_window_meta::region(
            &state.naming.borrow(),
            origin,
            image.width,
            image.height,
        );
        super::capture_input::dynamic::Delivery::QuickAccess {
            image,
            origin,
            remember_rect: Some(rect),
            meta,
        }
    } else {
        super::capture_input::dynamic::Delivery::Delayed(image, origin)
    }
}

#[path = "quick_access_dispatch.rs"]
mod dispatch;
pub(super) use dispatch::poll_application;
