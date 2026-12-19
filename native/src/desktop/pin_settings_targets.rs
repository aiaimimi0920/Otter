//! Dispatch target drafts only after confirmation; retain presentation during query gaps, and use fixed device IDs for confirmed batches.
use super::*;
use std::collections::{HashMap, VecDeque};
#[path = "pin_targets_entries.rs"]
mod directory;
#[path = "pin_targets_window.rs"]
mod window;
use directory::entries;
#[cfg(test)]
#[path = "pin_settings_targets_tests.rs"]
pub(in crate::desktop) mod tests;
#[derive(Clone, PartialEq)]
struct Entry {
    id: String,
    name: String,
    checked: bool,
    enabled: bool,
    command: usize,
}
pub(super) struct Popup {
    snapshot: bool,
    consent: Option<auth::sender::card::Consent>,
    menu: window::Window,
    kind: u16,
    origin: Option<String>,
    rows: Vec<Entry>,
    draft: HashMap<String, bool>,
    queue: VecDeque<(String, bool)>,
    inflight: Option<(String, bool)>,
    pub(super) applying: bool,
    failed: bool,
    target: crate::editor::DocumentStamp,
    mouse_down: bool,
}
fn merge_draft(draft: &mut HashMap<String, bool>, rows: &[Entry]) {
    draft.retain(|id, _| rows.iter().any(|row| &row.id == id));
    for row in rows {
        if !draft.contains_key(&row.id) {
            draft.insert(row.id.clone(), row.checked);
        }
    }
}
fn select_all(draft: &mut HashMap<String, bool>, rows: &[Entry]) {
    for row in rows.iter().filter(|r| r.enabled) {
        draft.insert(row.id.clone(), true);
    }
}
fn changes(draft: &HashMap<String, bool>, rows: &[Entry]) -> Vec<(String, bool)> {
    rows.iter()
        .filter_map(|r| {
            draft
                .get(&r.id)
                .filter(|wanted| **wanted != r.checked)
                .map(|wanted| (r.id.clone(), *wanted))
        })
        .collect()
}
impl Popup {
    pub(super) unsafe fn translate(&self, message: &MSG) -> bool {
        self.menu.translate(message)
    }
    pub(super) unsafe fn open(owner: HWND, state: &State, kind: u16, anchor: RECT) -> Result<Self> {
        let rows = entries(state, kind);
        let menu = window::Window::open(owner, &rows, anchor)?;
        if state.authorization.borrow().targets.directory.is_none()
            && auth::targets::request(&state.authorization.borrow()).is_ok()
        {
            auth::execute(owner, state, auth::targets::REFRESH)?;
        }
        let draft: HashMap<String, bool> = rows.iter().map(|r| (r.id.clone(), r.checked)).collect();
        if rows.is_empty() {
            menu.status(&directory_status(state));
        }
        Ok(Self {
            snapshot: state.pin_settings.borrow().connections.snapshot_mode,
            consent: None,
            menu,
            kind,
            rows,
            draft,
            origin: state.authorization.borrow().origin.clone(),
            queue: VecDeque::new(),
            inflight: None,
            applying: false,
            failed: false,
            target: state.canvas.borrow().editor.document_stamp(),
            mouse_down: true,
        })
    }
    fn confirm(&mut self, state: &State) {
        let changed = changes(&self.draft, &entries(state, self.kind));
        let view = state.authorization.borrow();
        let directory = view
            .targets
            .directory
            .as_ref()
            .expect("confirmed current directory");
        let devices = self.snapshot.then(|| entries(state, DEVICES));
        for (id, wanted) in changed {
            // Expand groups/users at confirmation; later catalog refreshes must not broaden the confirmed projection scope.
            let targets = if self.kind == DEVICES {
                vec![id]
            } else if self.kind == GROUPS {
                directory
                    .groups()
                    .unwrap_or_default()
                    .iter()
                    .find(|g| g.id() == id)
                    .map(|g| g.target_ids().to_vec())
                    .unwrap_or_default()
            } else {
                directory
                    .users()
                    .iter()
                    .find(|u| u.id() == id)
                    .map(|u| u.target_ids().to_vec())
                    .unwrap_or_default()
            };
            for target in targets {
                if devices
                    .as_ref()
                    .is_some_and(|rows| !rows.iter().any(|r| r.enabled && r.id == target))
                {
                    continue;
                }
                self.queue.retain(|(old, _)| old != &target);
                self.queue.push_back((target, wanted));
            }
        }
        self.applying = true;
    }
    unsafe fn begin_confirmed(&mut self, owner: HWND, state: &State) -> Result<bool> {
        self.failed = false;
        self.confirm(state);
        if self.snapshot {
            if self.queue.is_empty() {
                return Ok(false);
            }
            let Some(consent) = auth::sender::card::authorize(owner, state)? else {
                return Ok(false);
            };
            self.consent = Some(consent);
        }
        Ok(true)
    }
    pub(super) unsafe fn poll(&mut self, owner: HWND, state: &State) -> Result<bool> {
        match self.advance(owner, state) {
            Ok(open) => Ok(open),
            Err(error) => {
                // Retain user drafts on failure; declare completion only after authoritative binding succeeds.
                self.applying = false;
                self.failed = true;
                self.inflight = None;
                self.queue.clear();
                self.menu.status(&crate::ui_text::format(
                    "pin-targets-incomplete",
                    &[("error", error.to_string().into())],
                ));
                self.menu
                    .update_draft(&self.rows, Some(&self.draft), true, true, false);
                Ok(!self.menu.closed())
            }
        }
    }
    unsafe fn advance(&mut self, owner: HWND, state: &State) -> Result<bool> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON,
        };
        // Target selection belongs to pin identity; ordinary editing and collaboration writeback must not revoke user-confirmed batches.
        if (!self.applying
            && self.snapshot != state.pin_settings.borrow().connections.snapshot_mode)
            || state.authorization.borrow().origin != self.origin
            || !self.target.same_document(&state.canvas.borrow().editor)
        {
            return Ok(false);
        }
        if !self.applying {
            if !super::super::is_open(state)
                || self.menu.closed()
                || GetAncestor(GetForegroundWindow(), GA_ROOTOWNER)
                    != GetAncestor(owner, GA_ROOTOWNER)
            {
                return Ok(false);
            }
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
            let outside = down && !self.mouse_down && !self.menu.contains(point);
            self.mouse_down = down;
            if GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 || outside {
                return Ok(false);
            }
        }
        if !self.applying {
            self.sync_directory(state);
        }
        while let Some(event) = self.menu.event() {
            if self.applying {
                continue;
            }
            match event {
                window::Event::All => select_all(&mut self.draft, &self.rows),
                window::Event::Toggle(id, checked) => {
                    if self.draft.contains_key(&id) {
                        self.draft.insert(id, checked);
                    }
                }
                window::Event::Refresh => {
                    if auth::targets::request(&state.authorization.borrow()).is_ok() {
                        auth::execute(owner, state, auth::targets::REFRESH)?;
                        self.failed = false;
                        self.menu.status("");
                    }
                }
                window::Event::Confirm => {
                    if state.authorization.borrow().targets.directory.is_some() {
                        if !self.begin_confirmed(owner, state)? {
                            return Ok(false);
                        }
                        self.menu
                            .status(crate::ui_text::text("pin-targets-applying"));
                    }
                }
            }
        }
        let (current, idle) = {
            let v = state.authorization.borrow();
            if self.applying
                && (v.closed || !v.connected || v.sender.retry.as_ref() == Some(&state.unit_id))
            {
                return Err(windows::core::Error::new(
                    E_ABORT,
                    crate::ui_text::text("pin-projection-incomplete"),
                ));
            }
            (
                v.targets.directory.is_some(),
                v.sender.ready
                    && !state.modals.blocked()
                    && !state.exit_requested.get()
                    && !v.sender.busy
                    && !v.editing.busy
                    && !v.account.busy
                    && !v.targets.busy
                    && !v.projection.busy
                    && !v.busy
                    && v.request.is_none(),
            )
        };
        if self.applying && idle && current {
            if let Some(consent) = &self.consent {
                let Some((id, true)) = self.queue.pop_front() else {
                    return Ok(false);
                };
                auth::sender::card::queue_snapshot(owner, state, &id, consent)?;
                return Ok(!self.queue.is_empty());
            }
            let choices = entries(state, DEVICES);
            if let Some((id, wanted)) = self.inflight.take() {
                if !choices
                    .iter()
                    .any(|row| row.id == id && row.checked == wanted)
                {
                    return Err(windows::core::Error::new(
                        E_FAIL,
                        state.authorization.borrow().sender.status.as_str(),
                    ));
                }
            }
            if let Some((id, wanted, command)) =
                next_choice(&mut self.queue, &choices, |c| dispatch_ready(state, c))
            {
                auth::sender::execute(owner, state, command)?;
                if state.authorization.borrow().request.is_none() {
                    return Err(windows::core::Error::new(
                        E_ABORT,
                        crate::ui_text::text("pin-projection-not-queued"),
                    ));
                }
                self.inflight = Some((id, wanted));
            } else if !self.queue.is_empty() {
                return Err(windows::core::Error::new(
                    E_ABORT,
                    crate::ui_text::text("pin-target-unavailable"),
                ));
            }
            if self.queue.is_empty() && self.inflight.is_none() {
                return Ok(false);
            }
        }
        if self.applying && idle && !current {
            return Err(windows::core::Error::new(
                E_ABORT,
                crate::ui_text::text("pin-target-directory-unavailable"),
            ));
        }
        self.menu.update_draft(
            &self.rows,
            Some(&self.draft),
            current,
            self.origin.is_some(),
            self.applying,
        );
        Ok(true)
    }
    unsafe fn sync_directory(&mut self, state: &State) {
        let was_empty = self.rows.is_empty();
        if state.authorization.borrow().targets.directory.is_some() {
            let rows = entries(state, self.kind);
            if rows != self.rows {
                merge_draft(&mut self.draft, &rows);
                self.rows = rows;
            }
        }
        // Clear projection failures only through explicit refresh/retry; background empty-catalog hints must not overwrite failure causes.
        if !self.failed {
            if self.rows.is_empty() {
                self.menu.status(&directory_status(state));
            } else if was_empty {
                self.menu.status("");
            }
        }
    }
}
fn directory_status(state: &State) -> String {
    let view = state.authorization.borrow();
    if view.targets.busy || matches!(view.request, Some(auth::Request::ProjectionTargets)) {
        crate::ui_text::text("common-loading").into()
    } else if view.targets.directory.is_some() {
        crate::ui_text::text("pin-no-targets").into()
    } else if !view.targets.status.is_empty() {
        view.targets.status.clone()
    } else {
        crate::ui_text::text("pin-directory-refresh").into()
    }
}
fn next_choice(
    queue: &mut VecDeque<(String, bool)>,
    rows: &[Entry],
    ready: impl Fn(usize) -> bool,
) -> Option<(String, bool, usize)> {
    // Visit only intents already present in this round; one temporarily unavailable item must not block other targets.
    for _ in 0..queue.len() {
        let (id, wanted) = queue.pop_front()?;
        let Some(row) = rows.iter().find(|row| row.id == id) else {
            queue.push_back((id, wanted));
            continue;
        };
        if row.checked == wanted {
            continue;
        }
        if ready(row.command) {
            return Some((id, wanted, row.command));
        }
        queue.push_back((id, wanted));
    }
    None
}

fn dispatch_ready(state: &State, command: usize) -> bool {
    let view = state.authorization.borrow();
    if let Some(index) = command
        .checked_sub(auth::sender::groups::STOP_BASE)
        .filter(|i| *i < crate::projection_delivery::targets::MAX_GROUPS)
    {
        auth::sender::groups::stop_enabled(&view, &state.unit_id, index)
    } else if let Some(index) = command
        .checked_sub(auth::sender::groups::BASE)
        .filter(|i| *i < crate::projection_delivery::targets::MAX_GROUPS)
    {
        auth::sender::groups::enabled(&view, &state.unit_id, index)
    } else if let Some(index) = command
        .checked_sub(auth::sender::STOP_BASE)
        .filter(|i| *i < crate::projection_delivery::sender::binding::MAX_PER_UNIT)
    {
        auth::sender::stops(&view, &state.unit_id)
            .nth(index)
            .is_some_and(|binding| auth::sender::stop_enabled(&view, binding))
    } else {
        command
            .checked_sub(auth::sender::BASE)
            .is_some_and(|index| auth::sender::enabled(&view, &state.unit_id, index))
    }
}
