//! Native popup-menu modal scope; release admission after exiting the nested message loop, then let the caller execute the command.
use super::State;
use std::cell::Cell;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, HMENU};
#[path = "popup_history_deliver.rs"]
mod delivery;
#[path = "popup_frozen.rs"]
pub(super) mod frozen;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
pub(in crate::desktop) use frozen::test_close_index_menu;
pub(in crate::desktop) use frozen::Workers;
#[path = "popup_history.rs"]
mod history;
#[path = "menu_target.rs"]
pub(super) mod target;
pub(super) enum Selection {
    Command(usize),
    History(crate::clipboard_history::Entry),
    Frozen(super::frozen_library_ui::Choice),
}
impl Default for Selection {
    fn default() -> Self {
        Self::Command(0)
    }
}

fn while_open<T: Default>(
    busy: &Cell<bool>,
    modals: Option<&super::modal_scope::Scope>,
    show: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let Some(_modal) = super::file_dialog::Guard::begin(busy) else {
        return Ok(T::default());
    };
    let _popup = modals.map(|scope| scope.enter_popup(busy));
    show()
}

/// Text-selection commands act on a short-lived range, not on the whole pin.
/// Use the same popup gate, but never attach the two frozen library submenus.
pub(super) unsafe fn track_commands(
    hwnd: HWND,
    state: &State,
    items: Vec<crate::native_menu::Item>,
    point: POINT,
    current: impl FnOnce() -> bool,
) -> Result<usize> {
    let command = while_open(&state.file_dialog, Some(&state.modals), || {
        crate::native_menu::cascade::track(hwnd, items, point)
    })?;
    Ok(command
        .filter(|_| IsWindow(Some(hwnd)).as_bool() && current())
        .unwrap_or(0))
}

pub(super) unsafe fn track(
    hwnd: HWND,
    state: &State,
    menu: HMENU,
    point: POINT,
    current: impl FnOnce() -> bool,
) -> Result<usize> {
    let selection = while_open(&state.file_dialog, Some(&state.modals), || {
        choose(hwnd, state, menu, point, false)
    })?;
    match selection {
        Selection::Command(command) => Ok(if IsWindow(Some(hwnd)).as_bool() && current() {
            command
        } else {
            0
        }),
        Selection::History(entry) => {
            deliver_history(hwnd, state, entry, current)?;
            Ok(0)
        }
        Selection::Frozen(choice) => {
            if IsWindow(Some(hwnd)).as_bool() && current() {
                super::frozen_library_ui::enqueue(hwnd, state, choice, point)?;
            }
            Ok(0)
        }
    }
}

pub(super) struct Contents {
    tree: Vec<crate::native_menu::Item>,
    history: Option<history::History>,
    frozen: Option<frozen::LibraryMenu>,
}
impl Contents {
    #[cfg(test)]
    pub(super) fn tray_tree(self) -> Vec<crate::native_menu::Item> {
        assert!(self.history.is_none() && self.frozen.is_none());
        self.tree
    }

    pub(super) fn update(
        &mut self,
        menu: &mut crate::native_menu::cascade::Cascade,
        mut remove: Option<&mut Remove<'_>>,
    ) -> Result<()> {
        if let Some(command) = menu.take_delete() {
            if !self
                .history
                .as_mut()
                .is_some_and(|history| history.delete(command))
            {
                if let (Some(frozen), Some(remove)) = (&mut self.frozen, &mut remove) {
                    frozen.remove(menu, Some(command), *remove)?;
                } else {
                    menu.finish_command(command);
                    return Ok(());
                }
            }
        }
        if let Some(history) = &mut self.history {
            history.update(menu)?;
        }
        if let Some(frozen) = &mut self.frozen {
            if let Some(remove) = &mut remove {
                frozen.remove(menu, None, *remove)?;
            }
            frozen.update(menu)?;
        }
        Ok(())
    }
}
pub(super) fn contents(state: &State, menu: HMENU, tray: bool) -> Result<Contents> {
    // The business builder still owns HMENU; the owner-drawn host consumes only bounded read-only snapshots.
    // Do not fall back to another nested menu on failure, avoiding input replay or bypass of capture/foreground protection.
    let mut tree = crate::native_menu::snapshot(menu)?;
    super::group_menu::catalog::decorate_menu_tree(state, &mut tree);
    let (source, workers) = {
        let view = state.frozen_library.borrow();
        let source = if view.busy { None } else { view.source.clone() };
        (source, view.workers.clone())
    };
    let frozen = (!tray).then(|| {
        let mut frozen = frozen::LibraryMenu::attach(&mut tree, source, workers);
        frozen.bind_reference(
            &tree,
            &state.unit_id,
            !state.is_art() && !state.group_locked.get() && !state.frozen_library.borrow().busy,
        );
        frozen
    });
    let history = None;
    Ok(Contents {
        tree,
        history,
        frozen,
    })
}
fn choose(hwnd: HWND, state: &State, menu: HMENU, point: POINT, tray: bool) -> Result<Selection> {
    choose_contents(hwnd, contents(state, menu, tray)?, point, tray, None)
}

pub(super) type Remove<'a> = dyn FnMut(Option<super::frozen_library_ui::Choice>) -> Result<Option<crate::session_source::Source>>
    + 'a;

pub(super) fn track_contents(
    hwnd: HWND,
    contents: Contents,
    point: POINT,
    busy: &Cell<bool>,
    modals: &super::modal_scope::Scope,
    remove: &mut Remove<'_>,
) -> Result<Selection> {
    while_open(busy, Some(modals), || {
        choose_contents(hwnd, contents, point, false, Some(remove))
    })
}

fn choose_contents(
    hwnd: HWND,
    mut contents: Contents,
    point: POINT,
    tray: bool,
    mut remove: Option<&mut Remove<'_>>,
) -> Result<Selection> {
    let tree = std::mem::take(&mut contents.tree);
    let update = |menu: &mut crate::native_menu::cascade::Cascade| {
        contents.update(menu, remove.as_deref_mut())
    };
    let command = if tray {
        crate::native_menu::cascade::track_tray_live(hwnd, tree, point, update)?
    } else {
        crate::native_menu::cascade::track_live(hwnd, tree, point, update)?
    }
    .unwrap_or(0);
    let selection = if history::History::is_history(command) {
        contents
            .history
            .as_mut()
            .and_then(|history| history.take(command))
            .map_or(Selection::Command(0), Selection::History)
    } else if let Some(choice) = contents
        .frozen
        .as_ref()
        .and_then(|frozen| frozen.take(command))
    {
        Selection::Frozen(choice)
    } else {
        Selection::Command(command)
    };
    Ok(selection)
}
#[cfg(test)]
pub(in crate::desktop) use frozen::remove_tests::exercise as test_continuous_removal;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(in crate::desktop) use frozen::smoke::select as smoke_frozen_selection;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(in crate::desktop) use frozen::smoke::select_action as smoke_frozen_action;

/// The menu is closed, and callers must still supply the original target credential; smoke tests and production share this delivery path.
pub(in crate::desktop) unsafe fn deliver_history(
    hwnd: HWND,
    state: &State,
    entry: crate::clipboard_history::Entry,
    current: impl FnOnce() -> bool,
) -> Result<()> {
    if !IsWindow(Some(hwnd)).as_bool() || state.file_dialog.get() || !current() {
        return Ok(());
    }
    delivery::deliver(hwnd, state, entry)
}

pub(super) trait TrayOps {
    unsafe fn remove(
        &mut self,
        choices: Option<Vec<super::frozen_library_ui::Choice>>,
    ) -> Result<Option<crate::session_source::Source>>;
    unsafe fn group(
        &mut self,
        action: Option<super::tray_groups_flyout::GroupAction>,
    ) -> super::tray_groups_flyout::GroupOutcome;
}

/// The tray owner remains hidden; only the temporary menu root panel participates in foreground activation.
pub(super) unsafe fn track_tray(
    hwnd: HWND,
    contents: Contents,
    point: POINT,
    flag: &Cell<bool>,
    modals: &super::modal_scope::Scope,
    panel: &mut super::tray_library_flyout::Panel,
    ops: &mut dyn TrayOps,
) -> Result<usize> {
    while_open(flag, Some(modals), || {
        Ok(
            crate::native_menu::cascade::track_tray_live(hwnd, contents.tree, point, |menu| {
                panel.tick(hwnd, menu, ops)
            })?
            .unwrap_or(0),
        )
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_nested_popup_and_releases_gate_before_returning_command() {
        let busy = Cell::new(false);
        assert_eq!(
            while_open(&busy, None, || {
                assert!(busy.get());
                assert_eq!(
                    while_open::<usize>(&busy, None, || panic!("nested popup")).unwrap(),
                    0
                );
                assert!(busy.get());
                Ok(7)
            })
            .unwrap(),
            7
        );
        assert!(!busy.get());
    }
    #[test]
    fn snapshot_failure_releases_gate_without_running_another_menu() {
        let busy = Cell::new(false);
        let result: Result<usize> = while_open(&busy, None, || {
            crate::native_menu::snapshot(HMENU::default())?;
            panic!("invalid menu must fail before command delivery")
        });
        assert!(result.is_err());
        assert!(!busy.get());
        assert_eq!(while_open(&busy, None, || Ok(7)).unwrap(), 7);
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "popup_menu_baseline_tests.rs"]
mod baseline_tests;
