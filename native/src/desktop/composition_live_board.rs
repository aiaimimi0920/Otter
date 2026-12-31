//! Real-time Pin-aligned `OverlayBoard` + `OverlayStrip` (`neuro_mini_ui` Pin Edit-Strip)
//! integration inside `LiveWindow`: annotate 60fps WGC frames live without freezing video,
//! while mounting the exact same Pin toolbar & secondary property bar right above/below `LiveWindow`!
use crate::{
    desktop::{
        overlay_board::{BoardOutcome, OverlayBoard},
        overlay_board_strip::{OverlayStrip, StripPlacement},
        overlay_board_text::{InlineBoardEdit, INLINE_CANCEL, INLINE_COMMIT, INLINE_RESIZE},
    },
    viewport::{Point, Viewport},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, SetTimer, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
};

pub(in crate::desktop) const LIVE_BOARD_CMD: usize = 0x1f60;
pub(in crate::desktop) const LIVE_BOARD_TIMER: usize = 0x5743;

pub(in crate::desktop) struct LiveBoard {
    active: Cell<bool>,
    pointer_captured: Cell<bool>,
    board: RefCell<OverlayBoard>,
    strip: RefCell<Option<Rc<OverlayStrip>>>,
    inline_edit: RefCell<Option<InlineBoardEdit>>,
    last_viewport: Cell<Viewport>,
    clock: Instant,
    timer_on: Cell<bool>,
}

impl Default for LiveBoard {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveBoard {
    pub fn new() -> Self {
        Self {
            active: Cell::new(false),
            pointer_captured: Cell::new(false),
            board: RefCell::new(OverlayBoard::new()),
            strip: RefCell::new(None),
            inline_edit: RefCell::new(None),
            last_viewport: Cell::new(Viewport {
                origin: Point::default(),
                scale: 1.0,
            }),
            clock: Instant::now(),
            timer_on: Cell::new(false),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    pub fn blocks_source_input(&self) -> bool {
        // A reentrant message during a board update cannot authorize source input.
        self.active.get() && self.board.try_borrow().map_or(true, |b| !b.pass_through())
    }

    pub fn owns_pointer(&self) -> bool {
        self.pointer_captured.get()
    }

    #[cfg(test)]
    pub fn stroke_count(&self) -> usize {
        self.board.borrow().editor().elements().len()
    }

    unsafe fn release_pointer(&self, hwnd: HWND) {
        // ReleaseCapture synchronously reenters the Live window procedure.
        if self.pointer_captured.replace(false) && !hwnd.is_invalid() && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }

    pub unsafe fn cancel_pointer(&self, hwnd: HWND) {
        if self.owns_pointer() {
            self.board.borrow_mut().clear_transient();
            self.release_pointer(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    pub unsafe fn stop(&self, hwnd: HWND) {
        self.active.set(false);
        self.cancel_pointer(hwnd);
        self.inline_edit.borrow_mut().take();
        self.strip.borrow_mut().take();
        if self.timer_on.replace(false) && !hwnd.is_invalid() {
            let _ = KillTimer(Some(hwnd), LIVE_BOARD_TIMER);
        }
    }

    pub unsafe fn toggle(&self, hwnd: HWND) {
        self.set_active(hwnd, !self.active.get());
    }

    pub unsafe fn set_active(&self, hwnd: HWND, enable: bool) {
        if enable {
            if self.strip.borrow().is_none() {
                let spawned = {
                    let b = self.board.borrow();
                    OverlayStrip::spawn(hwnd, StripPlacement::AttachedPin, false, &b)
                };
                if let Ok(strip) = spawned {
                    self.strip.replace(Some(Rc::new(strip)));
                } else {
                    return;
                }
            }
            self.active.set(true);
            if !self.timer_on.replace(true) {
                SetTimer(Some(hwnd), LIVE_BOARD_TIMER, 28, None);
            }
        } else {
            self.active.set(false);
            self.cancel_pointer(hwnd);
            self.finish_inline(hwnd, true);
            self.strip.borrow_mut().take();
            if self.timer_on.replace(false) {
                let _ = KillTimer(Some(hwnd), LIVE_BOARD_TIMER);
            }
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    pub unsafe fn on_window_moved(&self) {
        if let Some(strip) = self.strip.borrow().clone() {
            let _ = strip.follow_owner();
        }
    }

    unsafe fn finish_inline(&self, hwnd: HWND, commit: bool) {
        let Some(ed) = self.inline_edit.borrow_mut().take() else {
            return;
        };
        let content = ed.current_text();
        let next = self
            .board
            .try_borrow_mut()
            .map_or(BoardOutcome::Idle, |mut b| {
                b.finish_inline_draft(&ed.spec, &content, commit)
            });
        drop(ed);
        if let Some(strip) = self.strip.borrow().clone() {
            if let Ok(b) = self.board.try_borrow() {
                strip.refresh(&b);
            }
        }
        self.apply_outcome(hwnd, next);
    }

    pub unsafe fn on_inline_msg(&self, hwnd: HWND, wp: WPARAM, lp: LPARAM) -> bool {
        let sender = HWND(lp.0 as *mut _);
        let matches = self
            .inline_edit
            .borrow()
            .as_ref()
            .is_some_and(|ed| ed.popup_hwnd() == sender);
        if !matches {
            return false;
        }
        match wp.0 {
            INLINE_RESIZE => {
                if let Some(ed) = self.inline_edit.borrow().as_ref() {
                    let txt = ed.current_text();
                    let sz = self
                        .board
                        .try_borrow_mut()
                        .map_or(Point { x: 120.0, y: 34.0 }, |mut b| {
                            b.sync_inline_frame(&ed.spec, &txt)
                        });
                    ed.place(hwnd, self.last_viewport.get(), sz);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            INLINE_COMMIT => self.finish_inline(hwnd, true),
            INLINE_CANCEL => self.finish_inline(hwnd, false),
            _ => {}
        }
        true
    }

    pub unsafe fn on_strip_exec(
        &self,
        hwnd: HWND,
        wp: WPARAM,
        lp: LPARAM,
        permitted: impl Fn() -> bool,
    ) -> bool {
        self.finish_inline(hwnd, true);
        let Some(strip) = self.strip.borrow().clone() else {
            return false;
        };
        let out = strip.dispatch_exec(&self.board, wp, lp, || {
            permitted()
                && self
                    .strip
                    .borrow()
                    .as_ref()
                    .is_some_and(|active| Rc::ptr_eq(active, &strip))
        });
        self.apply_outcome(hwnd, out);
        true
    }

    pub unsafe fn on_timer(&self, hwnd: HWND) {
        if !self.active.get() {
            return;
        }
        let now = self.now();
        let trail = self
            .board
            .try_borrow_mut()
            .is_ok_and(|mut b| b.trail.advance(now));
        if let Some(strip) = self.strip.borrow().clone() {
            strip.tick_auto_collapse(now);
        }
        let has_trail = self
            .board
            .try_borrow()
            .is_ok_and(|b| b.trail.points().next().is_some());
        if trail || has_trail {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn live_viewport(source_size: [u32; 2], size: D2D_SIZE_U) -> Viewport {
        if let Some(vp) =
            crate::live_viewport::Viewport::fit(source_size, [size.width, size.height])
        {
            let [l, t, r, _] = vp.destination();
            let scale = ((r - l) / (source_size[0].max(1) as f32)).max(0.01);
            Viewport {
                origin: Point { x: l, y: t },
                scale,
            }
        } else {
            Viewport {
                origin: Point::default(),
                scale: 1.0,
            }
        }
    }

    pub unsafe fn draw_in_surface(
        &self,
        target: &ID2D1RenderTarget,
        size: D2D_SIZE_U,
        source_size: [u32; 2],
    ) -> windows::core::Result<()> {
        let now = self.now();
        let has_ink = self.board.try_borrow().is_ok_and(|b| b.has_ink());
        if !self.active.get() && !has_ink {
            return Ok(());
        }
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        let vp = Self::live_viewport(source_size, size);
        if let Ok(mut b) = self.board.try_borrow_mut() {
            if let Err(err) = b.draw_annotations(target, &brush, vp, now) {
                eprintln!("native-live-board-draw: {err}");
            }
        }
        Ok(())
    }

    pub unsafe fn handle_input(
        &self,
        hwnd: HWND,
        size: [u32; 2],
        source_size: [u32; 2],
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> bool {
        if !self.active.get() || size[0] == 0 || size[1] == 0 {
            return false;
        }
        let pt = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };

        if msg == WM_KEYDOWN {
            let pass = self.board.try_borrow().is_ok_and(|b| b.pass_through());
            if pass && wp.0 != 27 && wp.0 != 9 {
                return false;
            }
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let out = self
                .board
                .try_borrow_mut()
                .map_or(BoardOutcome::Idle, |mut b| b.on_key(wp.0, ctrl));
            if let Some(strip) = self.strip.borrow().clone() {
                if let Ok(b) = self.board.try_borrow() {
                    strip.refresh(&b);
                }
            }
            let handled = out != BoardOutcome::Idle;
            self.apply_outcome(hwnd, out);
            return handled;
        }

        // Preserve Alt+drag / Alt+Shift+resize on `LiveWindow` even while `LiveBoard` is open.
        if msg == WM_LBUTTONDOWN && GetKeyState(VK_MENU.0 as i32) < 0 {
            return false;
        }

        if !self.blocks_source_input()
            || !matches!(
                msg,
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP
            )
        {
            return false;
        }
        if msg == WM_RBUTTONDOWN && !self.board.try_borrow().is_ok_and(|b| b.is_aiming_callout()) {
            if self.inline_edit.borrow().is_some() {
                self.finish_inline(hwnd, true);
                return true;
            }
            return false;
        }
        if msg == WM_LBUTTONDOWN && self.inline_edit.borrow().is_some() {
            self.finish_inline(hwnd, true);
            return true;
        }

        if msg == WM_LBUTTONDOWN {
            if self.owns_pointer() || !GetCapture().is_invalid() {
                return true;
            }
            self.pointer_captured.set(true);
            SetCapture(hwnd);
            if !self.owns_pointer() || GetCapture() != hwnd {
                self.cancel_pointer(hwnd);
                return true;
            }
        } else if msg == WM_LBUTTONUP && !self.owns_pointer() {
            return true;
        }
        let mut screen_pt = pt;
        let _ = ClientToScreen(hwnd, &mut screen_pt);
        let vp = Self::live_viewport(
            source_size,
            D2D_SIZE_U {
                width: size[0],
                height: size[1],
            },
        );
        self.last_viewport.set(vp);
        let out = self
            .board
            .try_borrow_mut()
            .map_or(BoardOutcome::Idle, |mut b| {
                let left_down = self.owns_pointer() && wp.0 & 1 != 0;
                b.handle_canvas_pointer(hwnd, vp, msg, pt, left_down, screen_pt, self.now())
            });
        if msg == WM_LBUTTONUP {
            self.release_pointer(hwnd);
            if let Some(strip) = self.strip.borrow().clone() {
                if let Ok(b) = self.board.try_borrow() {
                    strip.refresh(&b);
                }
            }
        }
        self.apply_outcome(hwnd, out);
        true
    }

    unsafe fn apply_outcome(&self, hwnd: HWND, out: BoardOutcome) {
        match out {
            BoardOutcome::Idle => {}
            BoardOutcome::TogglePassThrough(true) => {
                self.cancel_pointer(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            BoardOutcome::Repaint | BoardOutcome::TogglePassThrough(false) => {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            BoardOutcome::BeginInlineText(spec) => {
                self.finish_inline(hwnd, true);
                let vp = self.last_viewport.get();
                let init_sz = self
                    .board
                    .try_borrow_mut()
                    .map_or(Point { x: 120.0, y: 34.0 }, |mut b| {
                        b.sync_inline_frame(&spec, &spec.initial_text)
                    });
                let spec = *spec;
                if let Ok(ed) = InlineBoardEdit::spawn(hwnd, hwnd, vp, spec.clone(), init_sz) {
                    self.inline_edit.replace(Some(ed));
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else if let Ok(mut b) = self.board.try_borrow_mut() {
                    b.finish_inline_draft(&spec, "", false);
                }
            }
            BoardOutcome::Exit | BoardOutcome::SavePin => {
                self.set_active(hwnd, false);
            }
        }
    }
}

pub(in crate::desktop) type SharedLiveBoard = Rc<LiveBoard>;
