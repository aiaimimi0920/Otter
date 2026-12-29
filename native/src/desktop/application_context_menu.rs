//! Application owns the menu loop; between messages, advance only this menu's deletion work without reentering the general business pump.
use super::*;
use crate::desktop::device_authorization_ui::sender::card;
use crate::desktop::export_job::art_file;
use crate::desktop::{context_menu as ui, popup_menu as popup};
use std::cell::Cell;

// Suspend this menu's gate only during transaction admission/publication that pumps no messages; other windows' modal gates remain active.
struct Transaction<'a>(&'a Cell<bool>);
impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        self.0.set(true);
    }
}
#[derive(Default)]
struct Removal {
    active: bool,
}
impl Removal {
    unsafe fn step(
        &mut self,
        app: &mut Application,
        pending: &ui::Pending,
        flag: &Cell<bool>,
        choice: Option<crate::desktop::frozen_library_ui::Choice>,
    ) -> Result<Option<crate::session_source::Source>> {
        self.step_many(app, pending, flag, choice.map(|row| vec![row]))
    }
    unsafe fn step_many(
        &mut self,
        app: &mut Application,
        pending: &ui::Pending,
        flag: &Cell<bool>,
        choices: Option<Vec<crate::desktop::frozen_library_ui::Choice>>,
    ) -> Result<Option<crate::session_source::Source>> {
        if choices.is_none() && !self.active {
            return Ok(None);
        }
        if !flag.get() || !current(app, pending) {
            if self.active {
                if let Some((_, job)) = &app.save_job {
                    job.cancel();
                }
            }
            return Err(Error::new(E_ABORT, "Menu removal target changed"));
        }
        if self.active && !app.save_job.as_ref().is_some_and(|(_, job)| job.is_ready()) {
            return Ok(None);
        }
        let result = {
            flag.set(false);
            let _transaction = Transaction(flag);
            if let Some(choices) = choices {
                if self.active {
                    return Err(Error::new(E_ABORT, "Menu removal already active"));
                }
                app.request_frozen_remove_many(choices).map(|()| {
                    self.active = true;
                    None
                })
            } else {
                app.poll_reference().map(|()| {
                    self.active = false;
                    Some(app.restored_session.as_ref().unwrap().original.clone())
                })
            }
        };
        app.sync_frozen_menu();
        if !current(app, pending) {
            if self.active {
                if let Some((_, job)) = &app.save_job {
                    job.cancel();
                }
            }
            return Err(Error::new(E_ABORT, "Menu removal owner changed"));
        }
        result
    }
}
struct TraySession<'a> {
    app: &'a mut Application,
    pending: &'a ui::Pending,
    flag: &'a Cell<bool>,
    removal: Removal,
    groups: super::tray_groups::GroupSession,
}
impl popup::TrayOps for TraySession<'_> {
    unsafe fn remove(
        &mut self,
        choices: Option<Vec<crate::desktop::frozen_library_ui::Choice>>,
    ) -> Result<Option<crate::session_source::Source>> {
        self.removal
            .step_many(self.app, self.pending, self.flag, choices)
    }
    unsafe fn group(
        &mut self,
        action: Option<crate::desktop::tray_groups_flyout::GroupAction>,
    ) -> crate::desktop::tray_groups_flyout::GroupOutcome {
        self.groups.step(self.app, self.flag, action)
    }
}
unsafe fn current(app: &Application, pending: &ui::Pending) -> bool {
    app.documents.iter().any(|doc| {
        doc.state.unit_id == pending.origin
            && doc.is_alive()
            && pending.target.matches(&doc.state.canvas.borrow())
    })
}
impl Application {
    unsafe fn show_tray(&mut self, index: usize, position: WPARAM) -> Result<()> {
        use crate::desktop::tray;
        for d in &self.documents {
            if d.is_alive() {
                crate::desktop::capture_history_ui::sync_annotations(&d.state);
            }
        }
        self.capture_history.poll();
        let doc = &self.documents[index];
        if !doc.is_alive() || self.modals.blocked() || self.exit_requested.get() {
            return Ok(());
        }
        let hwnd = doc.window.0;
        let flag = doc.state.file_dialog.clone();
        let tray::Prepared {
            pending,
            contents,
            mut panel,
            finish,
        } = tray::prepare(&doc.state, position)?;
        let modals = self.modals.clone();
        let mut session = TraySession {
            app: self,
            pending: &pending,
            flag: &flag,
            removal: Removal::default(),
            groups: Default::default(),
        };
        let command = popup::track_tray(
            hwnd,
            contents,
            pending.point,
            &flag,
            &modals,
            &mut panel,
            &mut session,
        );
        let groups = session.groups;
        if let Some(job) = panel.retire() {
            self.retired_edits.retire_batch_drag(job)
        }
        let command = command?;
        if !current(self, &pending) || self.exit_requested.get() {
            return Ok(());
        }
        groups.finish(self)?;
        if let Some(deferred) = panel.take_deferred_group() {
            return self.finish_group_flyout_action(hwnd, deferred);
        }
        let state = &self.documents[index].state;
        if !panel.deliver(hwnd, state, pending.point)? {
            tray::finish(hwnd, state, finish, command)?;
        }
        Ok(())
    }
    pub(super) unsafe fn process_context_menu(&mut self) {
        if let Some((index, position)) = self
            .documents
            .iter()
            .enumerate()
            .find_map(|(i, d)| d.state.tray.pending.take().map(|p| (i, p)))
        {
            if let Err(error) = self.show_tray(index, position) {
                eprintln!("native-tray-menu: {error}")
            }
            return;
        }
        let pending = self.frozen_library.borrow_mut().menu.take();
        let Some(pending) = pending else { return };
        if let Err(error) = self.show_context_menu(&pending) {
            eprintln!("native-menu: {error}");
            if let Some(doc) = self
                .documents
                .iter()
                .find(|doc| doc.state.unit_id == pending.origin && doc.is_alive())
            {
                crate::desktop::modal_message::show(
                    Some(doc.window.0),
                    &HSTRING::from(crate::ui_text::format1(
                        "app-menu-operation-failed",
                        "error",
                        error.to_string(),
                    )),
                    w!("Otter"),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
    }
    unsafe fn show_context_menu(&mut self, pending: &ui::Pending) -> Result<()> {
        if !current(self, pending) || self.modals.blocked() {
            return Ok(());
        }
        // Independent snapshots and Rc gates do not borrow documents, so background completion can safely return to Application.
        let layout = pin_arrange::menu::Snapshot::capture(self, &pending.origin);
        let arts = art_menu::Snapshot::capture(self, &pending.origin)?;
        let (hwnd, flag, contents, encoded_file) = {
            let doc = self
                .documents
                .iter()
                .find(|doc| doc.state.unit_id == pending.origin)
                .unwrap();
            let menu = ui::build_with(
                &doc.state,
                arts.pair(),
                |menu| layout.append_stitch(menu),
                |menu| layout.append(menu),
            )?;
            (
                doc.window.0,
                doc.state.file_dialog.clone(),
                popup::contents(&doc.state, menu.0, false)?,
                art_file::Selection::capture(&doc.state),
            )
        };
        let modals = self.modals.clone();
        let mut removal = Removal::default();
        let selected = popup::track_contents(
            hwnd,
            contents,
            pending.point,
            &flag,
            &modals,
            &mut |choice| removal.step(self, pending, &flag, choice),
        )?;
        if !current(self, pending) {
            return Ok(());
        }
        if let popup::Selection::Command(id) = &selected {
            if arts.execute(self, &pending.origin, *id)? {
                return Ok(());
            }
            if pin_layer_actions::handles(*id) {
                return pin_layer_actions::open(self, hwnd, *id);
            }
            if layout.execute(self, &pending.origin, *id)? {
                return Ok(());
            }
        }
        let state = &self
            .documents
            .iter()
            .find(|doc| doc.state.unit_id == pending.origin)
            .unwrap()
            .state;
        match selected {
            popup::Selection::Command(id @ card::COPY) => {
                card::execute(hwnd, state, id, pending.point)
            }
            popup::Selection::Command(art_file::COMMAND) => {
                if let Some(selected) = encoded_file {
                    selected.start(hwnd, state);
                }
                Ok(())
            }
            popup::Selection::Command(id) if crate::desktop::ai_clipboard_handoff::handles(id) => {
                crate::desktop::ai_clipboard_handoff::start(hwnd, state, id)
            }
            popup::Selection::Command(command) => ui::execute(hwnd, state, command),
            popup::Selection::History(entry) => popup::deliver_history(hwnd, state, entry, || {
                pending.target.matches(&state.canvas.borrow())
            }),
            popup::Selection::Frozen(choice) => {
                crate::desktop::frozen_library_ui::enqueue(hwnd, state, choice, pending.point)
            }
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "application_context_menu_tests.rs"]
mod tests;
