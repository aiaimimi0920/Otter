//! Standalone `OverlayWindowSession` (`InkCanvas` + real `neuro_mini_ui` Pin Edit-Strip `OverlayStrip`)
//! shared by Screen Whiteboard 2.0 and Region Recording 2.0 live in-region annotation!
use crate::{
    desktop::{
        composition::Composition,
        overlay_board::{BoardOutcome, OverlayBoard},
        overlay_board_strip::{OverlayStrip, StripPlacement, STRIP_EXEC_MSG},
        overlay_board_text::{
            InlineBoardEdit, INLINE_CANCEL, INLINE_COMMIT, INLINE_EDIT_MSG, INLINE_RESIZE,
        },
        pin_click_through::Styles,
    },
    editor::Editor,
    viewport::{Point, Viewport},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::OnceLock,
    time::Instant,
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::Common::*,
            Gdi::{BeginPaint, EndPaint, PAINTSTRUCT},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const TICK_ID: usize = 0x5742;
const USER: WINDOW_LONG_PTR_INDEX = GWLP_USERDATA;
const SCREEN_VP: Viewport = Viewport {
    origin: Point { x: 0.0, y: 0.0 },
    scale: 1.0,
};

pub(in crate::desktop) struct OverlayWindowSession {
    canvas_hwnd: HWND,
    raw: *mut SessionState,
}

struct SessionState {
    bounds: Cell<RECT>,
    board: RefCell<OverlayBoard>,
    strip: RefCell<Option<Rc<OverlayStrip>>>,
    inline_edit: RefCell<Option<InlineBoardEdit>>,
    canvas_comp: RefCell<Option<Composition>>,
    pass_styles: Cell<Option<Styles>>,
    canvas_hwnd: Cell<HWND>,
    clock: Instant,
    dirty: Cell<bool>,
    last_paint_ms: Cell<u64>,
    save_pin_requested: Cell<bool>,
    closed: Cell<bool>,
}

impl SessionState {
    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    unsafe fn sync_pass_through(&self, enable: bool) {
        let ch = self.canvas_hwnd.get();
        if ch.is_invalid() {
            return;
        }
        if enable && self.pass_styles.get().is_none() {
            if let Ok(saved) = Styles::snapshot(ch, &|| !self.closed.get()) {
                let _ = Styles::enable(ch, &|| !self.closed.get());
                self.pass_styles.set(Some(saved));
            }
        } else if !enable {
            if let Some(saved) = self.pass_styles.take() {
                let _ = saved.restore(ch, &|| !self.closed.get());
            }
        }
    }

    unsafe fn paint_now(&self) -> Result<()> {
        let now = self.now();
        self.dirty.set(false);
        self.last_paint_ms.set(now);
        if let Ok(comp_ref) = self.canvas_comp.try_borrow() {
            if let Some(comp) = comp_ref.as_ref() {
                comp.draw(|t| {
                    t.Clear(Some(&D2D1_COLOR_F::default()));
                    let brush = t.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
                    if let Ok(mut b) = self.board.try_borrow_mut() {
                        b.draw_annotations(t, &brush, SCREEN_VP, now)?;
                    }
                    Ok(())
                })?;
                comp.present()?;
            }
        }
        Ok(())
    }

    unsafe fn request_paint(&self, immediate: bool) {
        let now = self.now();
        if immediate || now.saturating_sub(self.last_paint_ms.get()) >= 15 {
            let _ = self.paint_now();
        } else {
            self.dirty.set(true);
        }
    }

    unsafe fn finish_inline(&self, commit: bool) {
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
        self.apply_outcome(next, true);
    }

    unsafe fn apply_outcome(&self, out: BoardOutcome, immediate: bool) {
        match out {
            BoardOutcome::Idle => {}
            BoardOutcome::Repaint => {
                self.request_paint(immediate);
            }
            BoardOutcome::TogglePassThrough(enable) => {
                self.finish_inline(true);
                self.sync_pass_through(enable);
                self.request_paint(true);
            }
            BoardOutcome::BeginInlineText(spec) => {
                self.finish_inline(true);
                let ch = self.canvas_hwnd.get();
                let init_sz = self
                    .board
                    .try_borrow_mut()
                    .map_or(Point { x: 120.0, y: 34.0 }, |mut b| {
                        b.sync_inline_frame(&spec, &spec.initial_text)
                    });
                let spec = *spec;
                if let Ok(ed) = InlineBoardEdit::spawn(ch, ch, SCREEN_VP, spec.clone(), init_sz) {
                    self.inline_edit.replace(Some(ed));
                    self.request_paint(true);
                } else if let Ok(mut b) = self.board.try_borrow_mut() {
                    b.finish_inline_draft(&spec, "", false);
                }
            }
            BoardOutcome::SavePin => {
                self.finish_inline(true);
                self.save_pin_requested.set(true);
                self.closed.set(true);
            }
            BoardOutcome::Exit => {
                self.finish_inline(false);
                self.closed.set(true);
            }
        }
    }
}

fn ensure_canvas_class() -> Result<()> {
    static REG: OnceLock<bool> = OnceLock::new();
    if REG.get().is_some() {
        return Ok(());
    }
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(canvas_proc),
            hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            lpszClassName: w!("Otter.OverlayBoard.Canvas"),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let _ = REG.set(true);
    Ok(())
}

unsafe extern "system" fn canvas_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(h, USER, cs.lpCreateParams as isize);
    }
    let ptr = GetWindowLongPtrW(h, USER) as *const SessionState;
    if ptr.is_null() {
        return DefWindowProcW(h, msg, wp, lp);
    }
    let st = &*ptr;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            if st.dirty.get() {
                let _ = st.paint_now();
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DISPLAYCHANGE => {
            st.closed.set(true);
            LRESULT(0)
        }
        INLINE_EDIT_MSG => {
            let sender = HWND(lp.0 as *mut _);
            let matches = st
                .inline_edit
                .borrow()
                .as_ref()
                .is_some_and(|ed| ed.popup_hwnd() == sender);
            if matches {
                match wp.0 {
                    INLINE_RESIZE => {
                        if let Some(ed) = st.inline_edit.borrow().as_ref() {
                            let txt = ed.current_text();
                            let sz = st
                                .board
                                .try_borrow_mut()
                                .map_or(Point { x: 120.0, y: 34.0 }, |mut b| {
                                    b.sync_inline_frame(&ed.spec, &txt)
                                });
                            ed.place(h, SCREEN_VP, sz);
                        }
                        st.request_paint(true);
                    }
                    INLINE_COMMIT => st.finish_inline(true),
                    INLINE_CANCEL => st.finish_inline(false),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        STRIP_EXEC_MSG => {
            st.finish_inline(true);
            let strip = st.strip.borrow().clone();
            let out = strip.map_or(BoardOutcome::Idle, |s| s.dispatch_exec(&st.board, wp, lp));
            st.apply_outcome(out, true);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if st.inline_edit.borrow().is_some() {
                return LRESULT(0);
            }
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let out = st
                .board
                .try_borrow_mut()
                .map_or(BoardOutcome::Idle, |mut b| b.on_key(wp.0, ctrl));
            if let Some(strip) = st.strip.borrow().clone() {
                if let Ok(b) = st.board.try_borrow() {
                    strip.refresh(&b);
                }
            }
            st.apply_outcome(out, true);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
            if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) && st.inline_edit.borrow().is_some() {
                st.finish_inline(true);
                return LRESULT(0);
            }
            if msg == WM_LBUTTONDOWN {
                SetCapture(h);
            } else if msg == WM_LBUTTONUP && GetCapture() == h {
                let _ = ReleaseCapture();
            }
            let pt = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let b = st.bounds.get();
            let screen_pt = POINT {
                x: b.left + pt.x,
                y: b.top + pt.y,
            };
            let out = st
                .board
                .try_borrow_mut()
                .map_or(BoardOutcome::Idle, |mut brd| {
                    brd.handle_canvas_pointer(
                        h,
                        SCREEN_VP,
                        msg,
                        pt,
                        wp.0 & 1 != 0,
                        screen_pt,
                        st.now(),
                    )
                });
            if msg == WM_LBUTTONUP {
                if let Some(strip) = st.strip.borrow().clone() {
                    if let Ok(brd) = st.board.try_borrow() {
                        strip.refresh(&brd);
                    }
                }
            }
            st.apply_outcome(out, msg != WM_MOUSEMOVE);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TICK_ID => {
            let now = st.now();
            let trail_live = st
                .board
                .try_borrow_mut()
                .is_ok_and(|mut b| b.trail.advance(now));
            if let Some(strip) = st.strip.borrow().clone() {
                strip.tick_auto_collapse(now);
            }
            let has_points = st
                .board
                .try_borrow()
                .is_ok_and(|b| b.trail.points().next().is_some());
            if st.dirty.get() || trail_live || has_points {
                let _ = st.paint_now();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

impl OverlayWindowSession {
    pub unsafe fn spawn(
        owner: HWND,
        bounds: RECT,
        show_save_pin: bool,
        _show_exit: bool,
        exclude_canvas_capture: bool,
    ) -> Result<Self> {
        ensure_canvas_class()?;
        let w = (bounds.right - bounds.left).max(1);
        let h = (bounds.bottom - bounds.top).max(1);
        let raw = Box::into_raw(Box::new(SessionState {
            bounds: Cell::new(bounds),
            board: RefCell::new(OverlayBoard::new()),
            strip: RefCell::new(None),
            inline_edit: RefCell::new(None),
            canvas_comp: RefCell::new(None),
            pass_styles: Cell::new(None),
            canvas_hwnd: Cell::new(HWND::default()),
            clock: Instant::now(),
            dirty: Cell::new(false),
            last_paint_ms: Cell::new(0),
            save_pin_requested: Cell::new(false),
            closed: Cell::new(false),
        }));
        let canvas_hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            w!("Otter.OverlayBoard.Canvas"),
            w!("Otter Board"),
            WS_POPUP,
            bounds.left,
            bounds.top,
            w,
            h,
            Some(owner),
            None,
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            Some(raw.cast()),
        ) {
            Ok(ch) => ch,
            Err(e) => {
                drop(Box::from_raw(raw));
                return Err(e);
            }
        };
        (*raw).canvas_hwnd.set(canvas_hwnd);
        let _ = SetPropW(canvas_hwnd, w!("NonRudeHWND"), Some(HANDLE(1usize as _)));
        if exclude_canvas_capture {
            let _ = SetWindowDisplayAffinity(canvas_hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        (*raw).canvas_comp.replace(Some(Composition::new(
            canvas_hwnd,
            D2D_SIZE_U {
                width: w as u32,
                height: h as u32,
            },
        )?));
        // Present the cleared transparent DComp frame BEFORE showing `canvas_hwnd` so DWM never flashes an uninitialized surface!
        (*raw).paint_now()?;
        let _ = ShowWindow(canvas_hwnd, SW_SHOWNOACTIVATE);
        if !exclude_canvas_capture {
            let _ = SetForegroundWindow(canvas_hwnd);
        }

        let strip = match OverlayStrip::spawn(
            canvas_hwnd,
            StripPlacement::ScreenDock(bounds),
            show_save_pin,
            &(*raw).board.borrow(),
        ) {
            Ok(s) => s,
            Err(e) => {
                SetWindowLongPtrW(canvas_hwnd, USER, 0);
                let _ = DestroyWindow(canvas_hwnd);
                drop(Box::from_raw(raw));
                return Err(e);
            }
        };
        (*raw).strip.replace(Some(Rc::new(strip)));
        SetTimer(Some(canvas_hwnd), TICK_ID, 16, None);
        Ok(Self { canvas_hwnd, raw })
    }

    pub fn canvas_hwnd(&self) -> HWND {
        self.canvas_hwnd
    }

    pub unsafe fn dispatch_global_key(&self, vk: usize, ctrl: bool) -> bool {
        let st = &*self.raw;
        let Ok(b_ref) = st.board.try_borrow() else {
            return false;
        };
        if b_ref.prompt_active {
            return false;
        }
        drop(b_ref);
        let Ok(mut b_mut) = st.board.try_borrow_mut() else {
            return false;
        };
        let out = b_mut.on_key(vk, ctrl);
        drop(b_mut);
        if out == BoardOutcome::Idle {
            return false;
        }
        if let Some(strip) = st.strip.borrow().clone() {
            if let Ok(b) = st.board.try_borrow() {
                strip.refresh(&b);
            }
        }
        st.apply_outcome(out, true);
        true
    }

    pub fn is_closed(&self) -> bool {
        unsafe { (*self.raw).closed.get() }
    }

    pub fn take_save_pin_snapshot(&self) -> Option<Editor> {
        unsafe {
            (*self.raw)
                .save_pin_requested
                .get()
                .then(|| (*self.raw).board.borrow().editor().export_snapshot())
        }
    }

    pub unsafe fn set_bounds(&self, next: RECT) {
        if (*self.raw).bounds.replace(next) == next {
            return;
        }
        let w = (next.right - next.left).max(1);
        let h = (next.bottom - next.top).max(1);
        let _ = SetWindowPos(
            self.canvas_hwnd,
            Some(HWND_TOPMOST),
            next.left,
            next.top,
            w,
            h,
            SWP_NOACTIVATE,
        );
        if let Some(comp) = (*self.raw).canvas_comp.borrow_mut().as_mut() {
            let _ = comp.resize(D2D_SIZE_U {
                width: w as u32,
                height: h as u32,
            });
        }
        if let Some(strip) = (*self.raw).strip.borrow().as_ref() {
            strip.set_screen_bounds(next);
        }
        let _ = (*self.raw).paint_now();
    }
}

impl Drop for OverlayWindowSession {
    fn drop(&mut self) {
        unsafe {
            (*self.raw).closed.set(true);
            let _ = KillTimer(Some(self.canvas_hwnd), TICK_ID);
            (*self.raw).inline_edit.borrow_mut().take();
            (*self.raw).strip.borrow_mut().take();
            (*self.raw).canvas_comp.borrow_mut().take();
            if IsWindow(Some(self.canvas_hwnd)).as_bool() {
                SetWindowLongPtrW(self.canvas_hwnd, USER, 0);
                let _ = DestroyWindow(self.canvas_hwnd);
            }
            drop(Box::from_raw(self.raw));
        }
    }
}
