//! The cascade owns focus and capture. This controller only consumes forwarded
//! events and publishes intents after the modal guard has been released.
use crate::{
    capture_history::Data,
    desktop::{
        self,
        capture_history_ui::{self as history, previews, Action},
        frozen_library_ui::{self, Choice},
        popup_frozen_worker as worker,
        popup_menu::{
            self,
            frozen::{index, preview},
        },
        State,
    },
    image_thumbnail::Thumbnail,
    native_menu::cascade::Cascade,
    session_library::Kind,
    session_source::Source,
};
use std::{collections::VecDeque, sync::Arc};
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL},
            WindowsAndMessaging::*,
        },
    },
};
#[path = "tray_library_flyout_actions.rs"]
mod actions;
#[path = "tray_library_flyout_input.rs"]
mod input;
#[path = "tray_library_flyout_paint.rs"]
mod paint;
use input::{Hit, Model};
#[path = "tray_library_flyout_load.rs"]
mod load;
#[path = "tray_library_flyout_window.rs"]
mod window;
use window::Window;
pub(super) const BASE: usize = 0x26d0;
pub(super) enum Images {
    History(previews::Decoded),
    Frozen(Vec<(usize, Thumbnail)>),
}
enum Intent {
    Open,
    Settings,
    History(Action),
    Restore(Vec<Choice>),
}
#[derive(Default)]
struct Loading {
    index: Option<index::Job>,
    loaded: bool,
    job: Option<worker::Job<Images>>,
    requested: Vec<usize>,
    deferred: Option<Hit>,
}
pub(super) struct Panel {
    window: Option<Window>,
    history: history::Shared,
    history_previews: previews::Previews,
    frozen_index: [Option<Vec<index::Entry>>; 2],
    frozen_thumbs: [Vec<(usize, Thumbnail)>; 2],
    source: Option<Source>,
    workers: popup_menu::Workers,
    loading: Loading,
    intent: Option<Intent>,
    deletes: VecDeque<Choice>,
    saving: bool,
    copy: Option<(u32, desktop::drag_batch_prepare::Job)>,
}
fn kind(lib: usize) -> Kind {
    if lib == 1 {
        Kind::RecycleBin
    } else {
        Kind::ReferenceLibrary
    }
}
impl Panel {
    pub(super) fn new(state: &State) -> Self {
        let v = state.frozen_library.borrow();
        let mut history_previews = previews::Previews::default();
        history_previews.open();
        Self {
            window: None,
            history: state.capture_history.clone(),
            history_previews,
            frozen_index: [None, None],
            frozen_thumbs: [Vec::new(), Vec::new()],
            source: v.source.clone().filter(|_| !v.busy && v.batch.is_empty()),
            workers: v.workers.clone(),
            loading: Default::default(),
            intent: None,
            deletes: VecDeque::new(),
            saving: false,
            copy: None,
        }
    }

    pub(super) unsafe fn tick(
        &mut self,
        hwnd: HWND,
        menu: &mut Cascade,
        remove: &mut popup_menu::Remove<'_>,
    ) -> Result<()> {
        menu.side.commands = BASE..BASE + 3;
        if self.saving {
            if let Some(s) = remove(None)? {
                self.saving = false;
                self.source = Some(s);
                self.frozen_index = [None, None];
                self.frozen_thumbs = [Vec::new(), Vec::new()];
                if let Some(win) = self.window.as_ref().filter(|w| w.lib != 0) {
                    self.loading = Default::default();
                    let mut m = win.model.borrow_mut();
                    m.entries.clear();
                    m.thumbs.clear();
                    m.filter();
                    win.redraw();
                }
            }
        }
        if !self.saving {
            if let Some(mut c) = self.deletes.pop_front() {
                c.source = self.source.clone().ok_or_else(|| Error::from(E_ABORT))?;
                remove(Some(c))?;
                self.saving = true
            }
        }
        if self.poll_copy(hwnd)? {
            menu.cancel();
            return Ok(());
        }
        let Some((cmd, anchor)) = menu.side.anchor else {
            if let Some(win) = self.window.take() {
                if win.lib != 0 && self.loading.loaded {
                    self.frozen_index[win.lib - 1] =
                        Some(std::mem::take(&mut win.model.borrow_mut().entries));
                }
            }
            self.loading = Default::default();
            menu.side.clear();
            return Ok(());
        };
        let lib = cmd - BASE;
        let mut changed = false;
        let data = self.history.borrow().data.clone();
        let win = match self.window.take() {
            None => {
                self.loading = Default::default();
                menu.side.dragging = false;
                let win = Window::new(anchor, lib, data)?;
                self.hydrate_model(&mut win.model.borrow_mut());
                changed = true;
                win
            }
            Some(mut win) if win.lib != lib || win.anchor != anchor => {
                let lib_changed = win.lib != lib;
                if lib_changed {
                    if win.lib != 0 && self.loading.loaded {
                        self.frozen_index[win.lib - 1] =
                            Some(std::mem::take(&mut win.model.borrow_mut().entries));
                    }
                    self.loading = Default::default();
                    menu.side.dragging = false;
                }
                win.retarget(anchor, lib, data)?;
                if lib_changed {
                    self.hydrate_model(&mut win.model.borrow_mut());
                }
                changed = true;
                win
            }
            Some(win) => win,
        };
        let b = win.bounds;
        menu.side.bounds = Some(b);
        {
            let mut m = win.model.borrow_mut();
            if !self.saving {
                changed |= self.load(&mut m)?;
                if self.loading.deferred.is_some()
                    && self.loading.job.is_none()
                    && self.history_previews.batch(&m.data).is_none()
                {
                    if let Some(hit) = self.loading.deferred.take() {
                        self.action(&mut m, hit)?;
                    }
                }
            }
            if m.queued_wheel != 0 {
                let delta = std::mem::take(&mut m.queued_wheel);
                let prev = m.scroll;
                if !self.saving && self.copy.is_none() && self.loading.deferred.is_none() {
                    m.apply_wheel(delta);
                }
                if m.scroll != prev {
                    let mut cursor = POINT::default();
                    if GetCursorPos(&mut cursor).is_ok() {
                        m.clear_press_and_hover(POINT {
                            x: cursor.x - b.left,
                            y: cursor.y - b.top,
                        });
                    }
                    changed = true;
                }
            }
            while let Some((msg, w, p)) = menu.side.events.pop_front() {
                let p = POINT {
                    x: p.x - b.left,
                    y: p.y - b.top,
                };
                if msg == WM_KEYDOWN && matches!(w, 27 | 0x25) && m.query.is_empty() {
                    menu.side.clear();
                    return Ok(());
                }
                let prev = (m.scroll, m.hot, m.scroll_hot, m.scroll_drag.is_some());
                if !self.saving && self.copy.is_none() && self.loading.deferred.is_none() {
                    if let Some(hit) = m.input(msg, w, p, GetKeyState(VK_CONTROL.0 as i32) < 0) {
                        self.action(&mut m, hit)?;
                    }
                } else if msg == WM_LBUTTONUP {
                    m.release_capture_state();
                }
                let next = (m.scroll, m.hot, m.scroll_hot, m.scroll_drag.is_some());
                changed |= msg != WM_MOUSEMOVE || prev != next;
                if self.intent.is_some() {
                    break;
                }
            }
            menu.side.dragging = m.scroll_drag.is_some();
            if changed && !self.saving && self.intent.is_none() {
                changed |= self.load(&mut m)?;
            }
            let busy = self.saving
                || self.copy.is_some()
                || !self.deletes.is_empty()
                || self.loading.deferred.is_some();
            changed |= m.busy != busy;
            m.busy = busy;
        }
        if self.intent.is_some() {
            menu.cancel();
            return Ok(());
        }
        if changed {
            win.redraw()
        }
        self.window = Some(win);
        Ok(())
    }

    fn hydrate_model(&mut self, m: &mut Model) {
        if m.lib == 0 {
            m.thumbs = m
                .data
                .screenshots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| Some((i, self.history_previews.get(s)?.small.clone())))
                .collect();
        } else if let Some(entries) = self.frozen_index[m.lib - 1].take() {
            m.entries = entries;
            m.filter();
            m.thumbs = self.frozen_thumbs[m.lib - 1].clone();
            self.loading.loaded = true;
            self.loading.requested = m.thumbs.iter().map(|(i, _)| *i).collect();
        }
    }
}
#[cfg(test)]
#[path = "tray_library_flyout_tests.rs"]
mod tests;
