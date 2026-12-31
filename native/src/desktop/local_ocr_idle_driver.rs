//! Observe settled window state on the UI thread. A deadline timer wakes an otherwise
//! sleeping pump, without polling hidden pins or retaining any image snapshot.
use super::Application;
use crate::{
    desktop::{self as d, local_ocr_job as job, pin_palette_source::Source},
    editor::DocumentStamp,
};
use otter_core::local_ocr_scheduler::{Decision, Scheduler};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, IsWindowVisible, KillTimer, SetTimer,
};

#[derive(Default)]
pub(super) struct Driver {
    queue: Scheduler,
    stamps: HashMap<usize, (DocumentStamp, u64)>,
    foreground: usize,
    timer: Option<(usize, Instant)>,
    epoch: u64,
    next: Option<Instant>,
}
impl Drop for Driver {
    fn drop(&mut self) {
        unsafe { self.arm(None) }
    }
}
impl Driver {
    unsafe fn arm(&mut self, due: Option<Instant>) {
        if self.timer.map(|(_, t)| t) == due {
            return;
        }
        if let Some((id, _)) = self.timer.take() {
            let _ = KillTimer(None, id);
        }
        if let Some(t) = due {
            let id = SetTimer(
                None,
                0,
                t.saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(10, 2000) as u32,
                None,
            );
            if id != 0 {
                self.timer = Some((id, t));
            } else {
                eprintln!("native-ocr-deadline: timer unavailable");
            }
        }
    }
    pub(super) unsafe fn tick(&mut self, app: &Application) {
        let now = Instant::now();
        // Coalesce paint / pointer storms. Do not lose the last transition before sleep.
        if let Some(t) = self.next.filter(|&t| t > now) {
            if self.timer.is_none_or(|(_, d)| d > t) {
                self.arm(Some(t));
            }
            return;
        }
        self.next = Some(now + Duration::from_millis(32));
        let fg = GetForegroundWindow().0 as usize;
        let mut busy = app.capture_active.get()
            || app.record_studio.occupied()
            || app.long_recorder.occupied()
            || d::sop_capture_session::occupied()
            || app.modals.blocked()
            || app.session_end.paused();
        self.epoch += 1;
        for doc in app.documents.iter().filter(|doc| doc.is_alive()) {
            let s = &doc.state;
            let hwnd = doc.window.0;
            let id = hwnd.0 as usize;
            let c = s.canvas.borrow();
            let moving = s.drag.is_busy()
                || c.drag.is_some()
                || c.editor.draft().is_some()
                || c.draft_pointer.is_some()
                || c.crop_drag.is_some();
            busy |= c.pinned
                && (moving
                    || s.inline_text.borrow().is_some()
                    || c.translation.as_ref().is_some_and(|l| l.editing.is_some()));
            if !d::display_snapshot::static_pin(s)
                || s.anim_pin.borrow().is_some()
                || s.anim_active.get()
            {
                continue;
            }
            let visible = c.minified.is_none()
                && !s.group_hidden.get()
                && !s.shake.hidden.get()
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                && c.image
                    .as_ref()
                    .is_some_and(|im| u64::from(im.width) * u64::from(im.height) <= 16_777_216);
            let first = !self.stamps.contains_key(&id);
            let (stamp, epoch) = self
                .stamps
                .entry(id)
                .or_insert_with(|| (c.editor.document_stamp(), self.epoch));
            *epoch = self.epoch;
            let changed = !stamp.matches_content(&c.editor);
            if changed {
                *stamp = c.editor.document_stamp();
            }
            drop(c);
            let eligible = visible
                && !s.group_locked.get()
                && !s.file_dialog.get()
                && Source::display_available(s);
            let settled = !moving && eligible && d::display_snapshot::ready(s);
            busy |= eligible && !settled;
            let mut cached = job::has_cache(s);
            if cached && settled && !job::current(s) {
                job::evict(hwnd, s);
                cached = false;
            }
            if job::indexing() == Some(hwnd) && (!settled || changed) {
                job::retire(Some(hwnd));
                self.queue.complete(now, true);
            }
            self.queue.observe(
                id,
                eligible,
                first || (fg == id && fg != self.foreground),
                changed,
                cached,
                now,
            );
        }
        self.foreground = fg;
        self.stamps.retain(|_, (_, epoch)| *epoch == self.epoch);
        self.queue.retain(|id| self.stamps.contains_key(&id));
        if self.queue.running().is_some() && job::indexing().is_none() {
            self.queue
                .complete(now, job::busy() || job::idle_interrupted());
        }
        let lookup = |id| {
            app.documents
                .iter()
                .find(|d| d.window.0 .0 as usize == id && d.is_alive())
        };
        let deadline = loop {
            match self.queue.decide(now, busy || job::busy()) {
                Decision::Idle => break None,
                Decision::Wait(t) => break Some(t),
                Decision::Evict(id) => {
                    if let Some(doc) = lookup(id) {
                        job::evict(doc.window.0, &doc.state);
                    }
                }
                Decision::Start(id) => {
                    if let Some(doc) = lookup(id) {
                        if job::start_idle(doc.window.0, &doc.state) {
                            break None;
                        }
                    }
                    self.queue.complete(now, false);
                }
            }
        };
        self.arm(deadline);
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[test]
fn local_ocr_idle_timer_indexes_visible_pin_silently_and_copy_reuses_it() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = d::Apartment::new().unwrap();
        let mut app = d::application::chrome::tests::app();
        let value = "https://example.invalid/idle";
        let (width, height, pixels) = crate::native_barcode::tests::render_qr_pbgra(value, 6, 24);
        let state = d::State::new(
            Some(d::image::Image {
                width,
                height,
                pixels: pixels.into(),
            }),
            true,
        )
        .unwrap();
        app.add_state(state, false).unwrap();
        let mut driver = Driver::default();
        let pin = app.documents.last().unwrap();
        let hwnd = pin.window.0;
        driver.tick(&app);
        assert!(driver.timer.is_none() && !job::busy());
        pin.show_content(SW_SHOWNOACTIVATE);
        app.capture_active.set(true);
        driver.next = None;
        driver.tick(&app);
        assert!(driver.timer.is_none() && !job::busy());
        app.capture_active.set(false);
        driver.next = None;
        driver.tick(&app);
        assert!(driver.timer.is_some() && !job::busy());
        // Exercise the actual thread deadline and worker completion timers. No synthetic sleep.
        let limit = SetTimer(None, 0, 10000, None);
        assert_ne!(limit, 0);
        let mut msg = MSG::default();
        while !job::has_cache(&pin.state) {
            assert!(GetMessageW(&mut msg, None, WM_TIMER, WM_TIMER).0 > 0);
            assert!(
                msg.hwnd.0 as usize != 0 || msg.wParam.0 != limit,
                "index failed to settle"
            );
            if msg.hwnd == hwnd && msg.wParam.0 == job::TIMER {
                DispatchMessageW(&msg);
            }
            driver.tick(&app);
        }
        KillTimer(None, limit).unwrap();
        assert!(d::silent_capture_toast::test_title().is_empty());
        assert_eq!(
            job::code_at(&pin.state, [width as f32 / 2., height as f32 / 2.])
                .unwrap()
                .1,
            value
        );
        let writes =
            d::clipboard::capture_extension_copy(|| assert!(job::start_copy(hwnd, &pin.state)));
        assert!(!job::busy());
        assert_eq!(writes.len(), 1);
        assert!(String::from_utf16_lossy(&writes[0]).contains(value));
        d::silent_capture_toast::shutdown();
        job::shutdown();
    });
}
