//! Credential-free display and explicit, scope-bound compute consent. Disk work belongs to the application owner.
use super::{queue, Request, State};
use crate::{
    desktop::context_menu::Menu,
    loom_compute::consent::{Choice, Scope},
    ui_text::{format1, text},
};
use std::{path::PathBuf, sync::Arc};
use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::{E_ABORT, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, IsWindow, HMENU, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_STRING,
};

const PROJECTS: usize = 0x109c;
const HERDR: usize = 0x109d;
const REMOVE_HERDR: usize = 0x109e;
const REVOKE: usize = 0x109f;

#[derive(Default)]
pub(in crate::desktop) struct View {
    pub scope: Option<Arc<Scope>>,
    pub projects: Option<PathBuf>,
    pub herdr: Option<PathBuf>,
    pub busy: bool,
    pub issue: Option<&'static str>,
    pub status: Option<&'static str>,
}
pub(in crate::desktop) struct Change {
    pub scope: Arc<Scope>,
    pub choice: Choice,
}

pub(in crate::desktop) fn handles(id: usize) -> bool {
    matches!(id, PROJECTS | HERDR | REMOVE_HERDR | REVOKE)
}

fn status_key(code: &str) -> &'static str {
    match code {
        "disabled" => "integration-compute-disabled",
        "preparing" => "integration-compute-preparing",
        "installing" => "integration-compute-installing",
        "connecting" => "integration-compute-connecting",
        "connected" => "integration-compute-connected",
        "updating" => "integration-compute-updating",
        "busy" => "integration-compute-busy",
        "restored" => "integration-compute-restored",
        "offline" => "integration-compute-offline",
        _ => "integration-compute-failed",
    }
}

pub(in crate::desktop) fn online(view: &super::View) -> bool {
    !view.closed
        && view.connected
        && view.compute.scope.as_ref().is_some_and(|s| {
            view.origin.as_ref() == Some(&s.origin) && view.loom_id.as_ref() == Some(&s.loom_id)
        })
}

fn allowed(view: &super::View, id: usize) -> bool {
    let c = &view.compute;
    if view.closed || c.busy || view.request.is_some() || c.scope.is_none() {
        return false;
    }
    if id == REVOKE {
        return c.projects.is_some() || c.issue.is_some();
    }
    online(view)
        && !view.busy
        && match id {
            PROJECTS => c.projects.is_none(),
            HERDR => c.projects.is_some() && c.herdr.is_none(),
            REMOVE_HERDR => c.herdr.is_some(),
            _ => false,
        }
}

unsafe fn label(menu: HMENU, value: &str) -> Result<()> {
    AppendMenuW(
        menu,
        MF_STRING | MF_GRAYED,
        0,
        &HSTRING::from(value.replace('&', "&&")),
    )
}

// A filesystem path can exceed the native menu's UTF-16 limit. Keep both the drive and the selected leaf visible.
fn path_label(path: &std::path::Path) -> String {
    let value = path.to_string_lossy();
    let len = value.chars().count();
    if len <= 180 {
        return value.into_owned();
    }
    value
        .chars()
        .take(60)
        .chain(['…'])
        .chain(value.chars().skip(len - 119))
        .collect()
}

pub(in crate::desktop) unsafe fn append(menu: HMENU, view: &super::View) -> Result<()> {
    let c = &view.compute;
    let Some(scope) = &c.scope else { return Ok(()) };
    if view.closed || (!online(view) && c.projects.is_none() && c.issue.is_none()) {
        return Ok(());
    }
    let sub = Menu(CreatePopupMenu()?);
    label(sub.0, &scope.origin)?;
    if let Some(path) = &c.projects {
        label(sub.0, &path_label(path))?;
    }
    if let Some(path) = &c.herdr {
        label(sub.0, &path_label(path))?;
    }
    if c.busy {
        label(sub.0, text("common-loading"))?;
    } else if let Some(key) = c.issue {
        label(sub.0, text(key))?;
    } else if !online(view) {
        label(sub.0, text("integration-compute-paused"))?;
    } else if let Some(status) = c.status {
        label(sub.0, text(status_key(status)))?;
    }
    let action = |id, key| {
        AppendMenuW(
            sub.0,
            MF_STRING
                | if allowed(view, id) {
                    MF_ENABLED
                } else {
                    MF_GRAYED
                },
            id,
            &HSTRING::from(text(key)),
        )
    };
    if online(view) {
        if c.projects.is_none() {
            action(PROJECTS, "integration-compute-grant")?;
        } else if c.herdr.is_none() {
            action(HERDR, "integration-compute-herdr")?;
        } else {
            action(REMOVE_HERDR, "integration-compute-herdr-remove")?;
        }
    }
    if c.projects.is_some() || c.issue.is_some() {
        action(REVOKE, "integration-compute-revoke")?;
    }
    AppendMenuW(
        menu,
        MF_POPUP,
        sub.0 .0 as usize,
        &HSTRING::from(text("integration-compute")),
    )?;
    std::mem::forget(sub);
    Ok(())
}

pub(super) unsafe fn execute(hwnd: HWND, state: &State, id: usize) -> Result<()> {
    choose_with(hwnd, state, id, |scope| {
        let projects = id == PROJECTS;
        let title = if projects {
            "integration-compute-projects-title"
        } else {
            "integration-compute-herdr-title"
        };
        crate::desktop::session_asset_dialog::choose_local(
            hwnd,
            &format1(title, "origin", scope.origin.clone()),
            projects,
            Some(text("integration-compute-allow")),
        )
    })
}

unsafe fn choose_with(
    hwnd: HWND,
    state: &State,
    id: usize,
    choose: impl FnOnce(&Scope) -> Result<Option<PathBuf>>,
) -> Result<()> {
    if state.modals.blocked() || state.exit_requested.get() || !IsWindow(Some(hwnd)).as_bool() {
        return Ok(());
    }
    let (scope, projects) = {
        let view = state.authorization.borrow();
        if !allowed(&view, id) {
            return Ok(());
        }
        let Some(scope) = view.compute.scope.clone() else {
            return Ok(());
        };
        (scope, view.compute.projects.clone())
    };
    let choice = if id == REVOKE {
        Choice::Revoke
    } else {
        let selected = if id == REMOVE_HERDR {
            None
        } else {
            let Some(_guard) = crate::desktop::file_dialog::Guard::begin(&state.file_dialog) else {
                return Ok(());
            };
            let Some(path) = choose(&scope)? else {
                return Ok(());
            };
            Some(path)
        };
        match (projects.as_ref(), selected) {
            (None, Some(path)) if id == PROJECTS => Choice::Projects(path),
            (Some(root), config) => Choice::Herdr {
                projects: root.clone(),
                config,
            },
            _ => return Err(Error::new(E_ABORT, "Missing project selection")),
        }
    };
    {
        let view = state.authorization.borrow();
        if !allowed(&view, id)
            || view.compute.projects != projects
            || !view
                .compute
                .scope
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &scope))
        {
            return Err(Error::new(E_ABORT, "Loom compute target changed"));
        }
    }
    queue(
        hwnd,
        state,
        Request::Compute(Box::new(Change { scope, choice })),
    )
}

#[cfg(test)]
pub(in crate::desktop) unsafe fn joint_choice(
    hwnd: HWND,
    state: &State,
    scope: &Scope,
    projects: Option<PathBuf>,
) {
    let command = if projects.is_some() { PROJECTS } else { REVOKE };
    assert!(state.authorization.borrow().compute.scope.as_deref() == Some(scope));
    assert!(allowed(&state.authorization.borrow(), command));
    choose_with(hwnd, state, command, |actual| {
        assert!(actual == scope);
        Ok(projects)
    })
    .unwrap();
    assert!(matches!(
        state.authorization.borrow().request,
        Some(Request::Compute(_))
    ));
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-live",
        feature = "test-loom"
    )
))]
#[path = "device_compute_ui_tests.rs"]
mod loom_compute;
