//! Favorite commands enqueue only the current window and source credential; background encoding/publication never enters window callbacks.
use super::*;
use windows::core::HSTRING;
pub(super) const SET: usize = 0x10b0;
pub(super) const REMOVE: usize = 0x10b1;
pub(super) const RECYCLE: usize = 0x10b2;
pub(super) const CONFIGURE: usize = 0x10b3;
pub(super) const CLEAR_RECYCLE: usize = 0x10b4;
pub(super) const CLEAR_REFERENCE: usize = 0x10b5;
pub(super) const RECYCLE_ROOT: usize = 0x10b6;
pub(super) const REFERENCE_ROOT: usize = 0x10b7;
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Set,
    Remove,
    Recycle,
    ClearRecycle,
    ClearReference,
}
pub(super) struct Request {
    pub source: crate::session_source::Source,
    pub unit: crate::workspace_id::UnitId,
    pub target: popup_menu::target::MenuTarget,
    pub action: Action,
}
pub(super) fn handles(command: usize) -> bool {
    matches!(
        command,
        SET | REMOVE | RECYCLE | CONFIGURE | CLEAR_RECYCLE | CLEAR_REFERENCE
    )
}
pub(super) fn check_recycle(state: &State) -> Result<()> {
    if state.canvas.borrow().editor.pin_layers().is_some() {
        return Err(Error::new(
            E_ABORT,
            crate::ui_text::text("pin-layer-recycle-blocked"),
        ));
    }
    Ok(())
}
pub(super) unsafe fn request(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    if !handles(command) {
        return Err(Error::new(E_INVALIDARG, "Unknown reference command"));
    }
    if state.modals.blocked()
        || (state.is_art() && matches!(command, SET | REMOVE | RECYCLE))
        || !IsWindow(Some(hwnd)).as_bool()
    {
        return Ok(());
    }
    if command == RECYCLE {
        check_recycle(state)?;
    }
    let mut view = state.frozen_library.borrow_mut();
    if view.busy
        || view.request.is_some()
        || view.reference.is_some()
        || view.configure_recycle.is_some()
    {
        return Ok(());
    }
    if command == CONFIGURE {
        drop(view);
        return preferences(hwnd, state, super::preferences_dialog::Page::Recycle);
    }
    let Some(source) = view.source.clone() else {
        return Ok(());
    };
    view.reference = Some(Request {
        source,
        unit: state.unit_id.clone(),
        target: popup_menu::target::MenuTarget::capture(&state.canvas.borrow()),
        action: match command {
            RECYCLE => Action::Recycle,
            REMOVE => Action::Remove,
            CLEAR_RECYCLE => Action::ClearRecycle,
            CLEAR_REFERENCE => Action::ClearReference,
            _ => Action::Set,
        },
    });
    if let Err(error) = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0)) {
        view.reference = None;
        return Err(error);
    }
    Ok(())
}
pub(super) unsafe fn preferences(
    hwnd: HWND,
    state: &State,
    page: super::preferences_dialog::Page,
) -> Result<()> {
    if state.modals.blocked() || !IsWindow(Some(hwnd)).as_bool() {
        return Ok(());
    }
    let mut view = state.frozen_library.borrow_mut();
    if view.busy
        || view.request.is_some()
        || view.reference.is_some()
        || view.configure_recycle.is_some()
    {
        return Ok(());
    }
    view.configure_recycle = Some(state.unit_id.clone());
    view.preferences_page = page;
    if let Err(error) = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0)) {
        view.configure_recycle = None;
        return Err(error);
    }
    Ok(())
}
pub(super) unsafe fn append_menu(menu: HMENU, state: &State) -> Result<()> {
    let view = state.frozen_library.borrow();
    let available = !view.busy && view.source.is_some();
    let flags = MF_STRING | if available { MF_ENABLED } else { MF_GRAYED };
    let layered = state.canvas.borrow().editor.pin_layers().is_some();
    AppendMenuW(
        menu,
        flags
            | if state.is_art() || layered {
                MF_GRAYED
            } else {
                MF_ENABLED
            },
        RECYCLE,
        &HSTRING::from(crate::ui_text::text(if layered {
            "pin-layer-recycle-menu"
        } else {
            "workspace-menu-close"
        })),
    )?;
    // The frozen library's original worker replaces placeholder submenus and asynchronously determines favorite/unfavorite state.
    AppendMenuW(
        menu,
        flags,
        RECYCLE_ROOT,
        &HSTRING::from(crate::ui_text::text("workspace-menu-recycle-bin")),
    )?;
    AppendMenuW(
        menu,
        flags,
        CLEAR_RECYCLE,
        &HSTRING::from(crate::ui_text::text("workspace-menu-clear-recycle")),
    )?;
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    AppendMenuW(
        menu,
        MF_STRING | MF_GRAYED,
        SET,
        &HSTRING::from(crate::ui_text::text("workspace-menu-favorite")),
    )?;
    AppendMenuW(
        menu,
        flags,
        REFERENCE_ROOT,
        &HSTRING::from(crate::ui_text::text("workspace-menu-favorites")),
    )?;
    AppendMenuW(
        menu,
        flags,
        CLEAR_REFERENCE,
        &HSTRING::from(crate::ui_text::text("workspace-menu-clear-favorites")),
    )
}
