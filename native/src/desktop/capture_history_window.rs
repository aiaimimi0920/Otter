//! Application-level modeless history window: single search EDIT child + offscreen double-buffered virtual grid.
use crate::desktop::capture_history_ui::{Action, Origin, Page, Shared};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};
use windows::core::{w, Result, HSTRING};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(test)]
use windows::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[path = "capture_history_card_paint.rs"]
mod card_paint;
#[path = "capture_history_chrome_paint.rs"]
mod chrome;
#[path = "capture_history_drag.rs"]
mod drag;
#[path = "capture_history_window_draw.rs"]
mod draw;
#[path = "capture_history_grid_input.rs"]
mod grid;
#[path = "capture_history_grid_nav.rs"]
mod grid_nav;
#[path = "capture_history_window_layout.rs"]
mod layout;
#[path = "capture_history_window_library.rs"]
mod library;
#[path = "capture_history_search.rs"]
mod search;
#[path = "capture_history_window_proc.rs"]
mod window_proc;

struct State {
    library: Option<library::View>,
    filter: RefCell<search::Filter>,
    view: Shared,
    origin: Origin,
    data: RefCell<Arc<crate::capture_history::Data>>,
    status: RefCell<String>,
    language: Cell<crate::ui_text::DisplayLanguage>,
    scroll: Cell<i32>,
    wheel_delta: Cell<i32>,
    grid: RefCell<grid::GridState>,
    paint: RefCell<draw::PaintCache>,
    drag: drag::DragState,
}

impl State {
    fn page(&self) -> Page {
        self.library
            .as_ref()
            .map_or(Page::History, |library| library.page)
    }
    fn key(&self, slot: usize) -> Option<Arc<()>> {
        if let Some(lib) = &self.library {
            return lib.rows.borrow().keys.get(slot).cloned();
        }
        self.data
            .borrow()
            .screenshots
            .get(slot)
            .map(|s| s.key.clone())
    }
}

pub(in crate::desktop::application) struct Window {
    hwnd: HWND,
    state: Box<State>,
    _paint_session: Option<crate::desktop::buffered_paint::Session>,
    revision: u64,
    preview_revision: u64,
    restore: HWND,
}

impl Window {
    pub fn new(source: HWND, origin: Origin, view: Shared) -> Result<Self> {
        Self::create(source, origin, view, None)
    }
    pub fn new_library(
        source: HWND,
        origin: Origin,
        view: Shared,
        page: Page,
        shared: std::rc::Rc<RefCell<crate::desktop::frozen_library_ui::View>>,
    ) -> Result<Self> {
        Self::create(source, origin, view, Some(library::View::new(page, shared)))
    }
    pub fn page(&self) -> Page {
        self.state.page()
    }
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.state.library.as_ref()?.deadline()
    }
    fn create(
        source: HWND,
        origin: Origin,
        view: Shared,
        library: Option<library::View>,
    ) -> Result<Self> {
        unsafe {
            window_proc::register()?;
            let paint_session = crate::desktop::buffered_paint::Session::new().ok();
            let state = Box::new(State {
                library,
                filter: Default::default(),
                view,
                origin,
                data: Default::default(),
                status: Default::default(),
                language: Cell::new(crate::ui_text::current_language()),
                scroll: Cell::new(0),
                wheel_delta: Cell::new(0),
                grid: Default::default(),
                paint: Default::default(),
                drag: Default::default(),
            });
            let mut rect = RECT::default();
            GetWindowRect(source, &mut rect)?;
            let hwnd = CreateWindowExW(
                // Keep the caption iconless without making the history window modal.
                WS_EX_APPWINDOW | WS_EX_DLGMODALFRAME,
                w!("Otter.Native.CaptureHistory"),
                &HSTRING::from(crate::ui_text::text(state.page().title())),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_CLIPCHILDREN,
                rect.left.saturating_add(24),
                rect.top.saturating_add(24),
                470,
                650,
                None,
                None,
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                Some((&*state as *const State).cast()),
            )?;
            let mut window = Self {
                hwnd,
                state,
                _paint_session: paint_session,
                revision: u64::MAX,
                preview_revision: u64::MAX,
                restore: source,
            };
            search::create(hwnd, window.page())?;
            window_proc::style_frame(hwnd)?;
            draw::apply_search_font(hwnd, &window.state);
            if window.state.library.is_none() {
                window.state.view.borrow_mut().previews.open();
            }
            window.update()?;
            Ok(window)
        }
    }

    pub fn handle(&self) -> Option<HWND> {
        unsafe {
            (IsWindow(Some(self.hwnd)).as_bool()
                && GetWindowLongPtrW(self.hwnd, GWLP_USERDATA)
                    == &*self.state as *const State as isize)
                .then_some(self.hwnd)
        }
    }

    pub fn show(&self) {
        if let Some(hwnd) = self.handle() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            }
        }
    }

    pub fn focus(&self) {
        if let Some(hwnd) = self.handle() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn update(&mut self) -> Result<()> {
        let Some(hwnd) = self.handle() else {
            return Ok(());
        };
        self.refresh_language(crate::ui_text::current_language())?;
        if unsafe { GetCapture() == hwnd } || self.state.drag.is_busy() {
            return Ok(());
        }
        if let Some(library) = &self.state.library {
            return unsafe { library.update(hwnd, &self.state) };
        }
        let view = self.state.view.borrow();
        let data_changed = self.revision != view.revision;
        let previews_changed = self.preview_revision != view.previews.revision;
        self.preview_revision = view.previews.revision;
        if data_changed {
            self.revision = view.revision;
        }
        if !Arc::ptr_eq(&self.state.data.borrow(), &view.data) {
            *self.state.data.borrow_mut() = view.data.clone();
        }
        let status = view.status.as_deref().unwrap_or_else(|| {
            if view.previews.failed() {
                crate::ui_text::text("capture-history-preview-unavailable")
            } else {
                ""
            }
        });
        let status_changed = self.state.status.borrow().as_str() != status;
        if status_changed {
            status.clone_into(&mut self.state.status.borrow_mut());
        }
        drop(view);
        unsafe {
            if data_changed {
                search::refresh(hwnd, &self.state);
                grid_nav::reconcile(&self.state);
                layout::clamp_and_invalidate(hwnd, &self.state)?;
            } else if status_changed {
                layout::clamp_and_invalidate(hwnd, &self.state)?;
            } else if previews_changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        Ok(())
    }

    fn refresh_language(&self, language: crate::ui_text::DisplayLanguage) -> Result<()> {
        if self.state.language.get() == language {
            return Ok(());
        }
        let Some(hwnd) = self.handle() else {
            return Ok(());
        };
        unsafe {
            SetWindowTextW(
                hwnd,
                &HSTRING::from(crate::ui_text::text_for(language, self.page().title())),
            )?;
            if let Ok(edit) = GetDlgItem(Some(hwnd), search::ID as i32) {
                search::cue(edit, language, self.page());
            }
            self.state.language.set(language);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        Ok(())
    }

    pub fn translate(&self, message: &MSG) -> bool {
        self.handle()
            .is_some_and(|hwnd| unsafe { window_proc::translate(hwnd, &self.state, message) })
    }

    pub fn retire_drag(&self) -> Option<crate::desktop::drag_batch_prepare::Job> {
        if let Some(hwnd) = self.handle() {
            unsafe {
                let _ = KillTimer(Some(hwnd), drag::DRAG_TIMER);
            }
        }
        self.state.drag.retire()
    }

    #[cfg(test)]
    pub fn install_gated_drag(
        &self,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Arc<std::sync::atomic::AtomicBool> {
        self.state.drag.install_gated(gate)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if self.state.library.is_none() {
            self.state.view.borrow_mut().previews.close();
        }
        unsafe {
            if let Some(hwnd) = self.handle() {
                drag::cancel(hwnd, &self.state);
                let foreground = GetForegroundWindow();
                let restore = foreground == hwnd || IsChild(hwnd, foreground).as_bool();
                let _ = DestroyWindow(hwnd);
                if restore && IsWindow(Some(self.restore)).as_bool() {
                    let _ = SetForegroundWindow(self.restore);
                }
            }
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_window_library_tests.rs"]
mod library_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_window_tests.rs"]
mod tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_viewport_tests.rs"]
mod viewport_tests;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_window_fixture.rs"]
mod fixture;
