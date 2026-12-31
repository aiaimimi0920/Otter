//! The cascade owns mouse capture. Native search owns keyboard focus, while
//! business intents are published only after the modal guard has been released.
use crate::desktop::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    capture_history::Data,
    desktop::{
        self,
        capture_history_ui::{self as history, previews, Action, Page},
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
use std::sync::Arc;
use windows::core::{w, Error, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
#[path = "tray_library_flyout_actions.rs"]
mod actions;
#[path = "tray_library_flyout_input.rs"]
mod input;
#[path = "tray_library_flyout_paint.rs"]
mod paint;
use input::{Hit, Model};
#[path = "tray_library_flyout_load.rs"]
mod load;
#[path = "tray_library_flyout_search.rs"]
mod search;
#[path = "tray_library_flyout_window.rs"]
mod window;
use crate::desktop::tray_groups_flyout::{DeferredGroupAction, GroupOutcome};
use window::Window;
pub(super) const BASE: usize = 0x26d0;
pub(super) const GROUPS_LIB: usize = 3;
pub(super) const GROUPS_CMD: usize = BASE + GROUPS_LIB;
pub(super) enum Images {
    History(previews::Decoded),
    Frozen(Vec<(usize, Thumbnail)>),
}
enum Intent {
    Open(Page),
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
    deferred_group: Option<DeferredGroupAction>,
    deletes: Vec<Choice>,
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
            deferred_group: None,
            deletes: Vec::new(),
            saving: false,
            copy: None,
        }
    }

    pub(in crate::desktop) fn take_deferred_group(&mut self) -> Option<DeferredGroupAction> {
        self.deferred_group.take()
    }

    pub(super) unsafe fn tick(
        &mut self,
        hwnd: HWND,
        menu: &mut Cascade,
        ops: &mut dyn popup_menu::TrayOps,
    ) -> Result<()> {
        menu.side.commands = BASE..BASE + 4;
        if self.saving {
            if let Some(s) = ops.remove(None)? {
                self.saving = false;
                self.source = Some(s);
                self.frozen_index = [None, None];
                self.frozen_thumbs = [Vec::new(), Vec::new()];
                if let Some(win) = self.window.as_ref().filter(|w| matches!(w.lib, 1 | 2)) {
                    self.loading = Default::default();
                    let mut m = win.model.borrow_mut();
                    m.entries.clear();
                    m.thumbs.clear();
                    m.filter();
                    win.redraw();
                }
            }
        }
        if self.poll_copy(hwnd)? {
            menu.cancel();
            return Ok(());
        }
        let Some((cmd, anchor)) = menu.side.anchor else {
            if let Some(win) = self.window.take() {
                if matches!(win.lib, 1 | 2) && self.loading.loaded {
                    self.frozen_index[win.lib - 1] =
                        Some(std::mem::take(&mut win.model.borrow_mut().entries));
                }
            }
            self.loading = Default::default();
            menu.side.clear();
            return Ok(());
        };
        let lib = cmd - BASE;
        if lib == GROUPS_LIB {
            menu.side.release_edit();
        }
        let mut changed = false;
        let data = self.history.borrow().data.clone();
        let mut group_entered = false;
        let win = match self.window.take() {
            None => {
                self.loading = Default::default();
                menu.side.dragging = false;
                let win = Window::new(anchor, lib, data)?;
                self.hydrate_model(&mut win.model.borrow_mut());
                group_entered = lib == GROUPS_LIB;
                changed = true;
                win
            }
            Some(mut win) if win.lib != lib || win.anchor != anchor => {
                let lib_changed = win.lib != lib;
                if lib_changed {
                    if matches!(win.lib, 1 | 2) && self.loading.loaded {
                        self.frozen_index[win.lib - 1] =
                            Some(std::mem::take(&mut win.model.borrow_mut().entries));
                    }
                    self.loading = Default::default();
                    menu.side.dragging = false;
                }
                win.retarget(anchor, lib, data)?;
                if lib_changed {
                    self.hydrate_model(&mut win.model.borrow_mut());
                    group_entered = lib == GROUPS_LIB;
                }
                changed = true;
                win
            }
            Some(win) => win,
        };
        let b = win.bounds;
        menu.side.bounds = Some(b);
        if lib == GROUPS_LIB {
            let mut raised = false;
            {
                let mut m = win.model.borrow_mut();
                m.groups.dpi = m.dpi;
                if group_entered {
                    if let GroupOutcome::Refresh {
                        snapshot,
                        sync_preview,
                    } = ops.group(None)
                    {
                        m.groups.apply_snapshot(snapshot, sync_preview);
                    }
                }
                if m.queued_wheel != 0 {
                    let delta = std::mem::take(&mut m.queued_wheel);
                    let mut cursor = POINT::default();
                    let local = if GetCursorPos(&mut cursor).is_ok() {
                        POINT {
                            x: cursor.x - b.left,
                            y: cursor.y - b.top,
                        }
                    } else {
                        POINT {
                            x: m.px(200),
                            y: m.px(80),
                        }
                    };
                    let prev = (m.groups.scroll, m.groups.rail_scroll);
                    m.groups.apply_wheel(delta, local);
                    if (m.groups.scroll, m.groups.rail_scroll) != prev {
                        m.groups.clear_press_and_hover(local);
                        changed = true;
                    }
                }
                while let Some((msg, w, p)) = menu.side.events.pop_front() {
                    let p = POINT {
                        x: p.x - b.left,
                        y: p.y - b.top,
                    };
                    if msg == WM_KEYDOWN && matches!(w, 27 | 0x25) && !m.groups.is_editing() {
                        menu.side.clear();
                        return Ok(());
                    }
                    let prev = (
                        m.groups.scroll,
                        m.groups.rail_scroll,
                        m.groups.hot,
                        m.groups.scroll_hot,
                        m.groups.scroll_drag.is_some(),
                        m.groups.is_editing(),
                    );
                    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                    if let Some(action) = m.groups.input(msg, w, p, ctrl) {
                        match ops.group(Some(action)) {
                            GroupOutcome::Refresh {
                                snapshot,
                                sync_preview,
                            } => {
                                m.groups.apply_snapshot(snapshot, sync_preview);
                                changed = true;
                                raised = true;
                            }
                            GroupOutcome::Defer(deferred) => {
                                self.deferred_group = Some(deferred);
                                menu.cancel();
                                return Ok(());
                            }
                        }
                    }
                    let next = (
                        m.groups.scroll,
                        m.groups.rail_scroll,
                        m.groups.hot,
                        m.groups.scroll_hot,
                        m.groups.scroll_drag.is_some(),
                        m.groups.is_editing(),
                    );
                    changed |= msg != WM_MOUSEMOVE || prev != next;
                }
                menu.side.dragging = m.groups.scroll_drag.is_some();
            }
            if changed {
                win.redraw();
            }
            if raised {
                menu.raise_topmost();
                win.raise_topmost();
            }
            self.window = Some(win);
            return Ok(());
        }
        let mut clear = false;
        changed |= win.search.sync(&win, &mut menu.side);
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
                        if hit == Hit::Clear {
                            clear = true;
                            m.set_query(String::new());
                        } else {
                            self.action(&mut m, hit)?;
                        }
                    }
                } else if msg == WM_LBUTTONUP {
                    m.release_capture_state();
                }
                let next = (m.scroll, m.hot, m.scroll_hot, m.scroll_drag.is_some());
                changed |= msg != WM_MOUSEMOVE || prev != next;
                if self.intent.is_some() || !self.deletes.is_empty() {
                    break;
                }
            }
            menu.side.dragging = m.scroll_drag.is_some() || win.search.dragging();
            if changed && !self.saving && self.intent.is_none() {
                changed |= self.load(&mut m)?;
            }
            let busy = self.saving
                || self.copy.is_some()
                || !self.deletes.is_empty()
                || self.loading.deferred.is_some();
            changed |= m.busy != busy;
            m.busy = busy;
            m.loading = lib != 0 && self.source.is_some() && !self.loading.loaded;
        }
        // Submit the entire selection against its captured source in this tick.
        // Closing the menu cannot strand the tail of a partially executed delete.
        if !self.deletes.is_empty() {
            ops.remove(Some(std::mem::take(&mut self.deletes)))?;
            self.saving = true;
        }
        if clear {
            win.search.clear()?;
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
        if m.lib == GROUPS_LIB {
            return;
        }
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
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "tray_library_flyout_search_tests.rs"]
mod search_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "tray_library_flyout_tests.rs"]
mod tests;
