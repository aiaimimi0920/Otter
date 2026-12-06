//! Explicit unbinding/saved-receipt recovery for unsettled delivery; no credential ownership, automatic authority restoration, or hidden-image display.
use super::*;
use crate::{
    desktop::State,
    projection_delivery::journal::{Ticket, MAX_ENTRIES},
};
use windows::Win32::Foundation::{E_ABORT, HWND};
pub(in crate::desktop) const BASE: usize = 0x1380;
pub(in crate::desktop) const DISPLAY_BASE: usize = 0x1480;
#[derive(Default)]
pub(in crate::desktop) struct View {
    pub entries: Vec<Arc<Ticket>>,
    pub saved: Vec<Arc<Ticket>>,
    pub status: String,
}
pub(super) fn handles(command: usize) -> bool {
    (BASE..BASE + MAX_ENTRIES).contains(&command)
}
pub(super) fn handles_display(command: usize) -> bool {
    (DISPLAY_BASE..DISPLAY_BASE + MAX_ENTRIES).contains(&command)
}
pub(super) fn display_request(view: &AuthorizationView, command: usize) -> Result<Arc<Ticket>> {
    let index = command
        .checked_sub(DISPLAY_BASE)
        .filter(|index| *index < MAX_ENTRIES)
        .ok_or_else(|| Error::new(E_ABORT, "Projection recovery selection expired"))?;
    let ticket = request(view, BASE + index)?;
    if ticket.cleanup_pending()
        || !view
            .projection
            .recovery
            .saved
            .iter()
            .any(|old| Arc::ptr_eq(old, &ticket))
    {
        return Err(Error::new(
            E_ABORT,
            "Projection is not a saved recovery candidate",
        ));
    }
    Ok(ticket)
}
pub(super) fn request(view: &AuthorizationView, command: usize) -> Result<Arc<Ticket>> {
    if !available(view) {
        return Err(Error::new(E_ABORT, "Projection recovery unavailable"));
    }
    command
        .checked_sub(BASE)
        .filter(|index| *index < MAX_ENTRIES)
        .and_then(|index| view.projection.recovery.entries.get(index))
        .filter(|entry| view.origin.as_deref() == Some(entry.origin()))
        .cloned()
        .ok_or_else(|| Error::new(E_ABORT, "Projection recovery selection expired"))
}
pub(super) unsafe fn append_menu(menu: HMENU, view: &AuthorizationView) -> Result<()> {
    if !view.projection.recovery.status.is_empty() {
        AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            &HSTRING::from(&view.projection.recovery.status),
        )?;
    }
    for (index, entry) in view
        .projection
        .recovery
        .entries
        .iter()
        .enumerate()
        .take(MAX_ENTRIES)
    {
        if view.origin.as_deref() != Some(entry.origin()) {
            continue;
        }
        let label = crate::ui_text::format(
            "integration-detach-delivery-label",
            &[
                (
                    "saved",
                    if view
                        .projection
                        .recovery
                        .saved
                        .iter()
                        .any(|saved| Arc::ptr_eq(saved, entry))
                    {
                        "yes"
                    } else {
                        "no"
                    }
                    .into(),
                ),
                ("id", (&entry.envelope().projection_id()[11..19]).into()),
            ],
        );
        AppendMenuW(
            menu,
            MF_STRING
                | if available(view) {
                    MF_ENABLED
                } else {
                    MF_GRAYED
                },
            BASE + index,
            &HSTRING::from(label),
        )?;
        if !entry.cleanup_pending()
            && view
                .projection
                .recovery
                .saved
                .iter()
                .any(|old| Arc::ptr_eq(old, entry))
        {
            AppendMenuW(
                menu,
                MF_STRING
                    | if available(view) {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
                DISPLAY_BASE + index,
                &HSTRING::from(format!(
                    "{}：{}",
                    if entry.invitation().requires_receipt() {
                        crate::ui_text::text("integration-retry-presentation-receipt")
                    } else {
                        crate::ui_text::text("integration-retry-presentation")
                    },
                    &entry.envelope().projection_id()[11..19]
                )),
            )?;
        }
    }
    Ok(())
}
pub(super) unsafe fn confirm(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    confirm_with(hwnd, state, command, |entry| {
        crate::desktop::modal_message::show(
            Some(hwnd),
            &HSTRING::from(crate::ui_text::format(
                "integration-detach-delivery-confirm",
                &[
                    ("origin", entry.envelope().origin().into()),
                    ("id", entry.envelope().projection_id().into()),
                ],
            )),
            &windows::core::HSTRING::from(crate::ui_text::text("integration-detach-delivery")),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    })
}
pub(in crate::desktop) unsafe fn confirm_with(
    hwnd: HWND,
    state: &State,
    command: usize,
    choose: impl FnOnce(&Ticket) -> bool,
) -> Result<()> {
    if state.modals.blocked() || state.exit_requested.get() {
        return Ok(());
    }
    if !IsWindow(Some(hwnd)).as_bool() {
        return Err(Error::new(E_ABORT, "Projection requester closed"));
    }
    let entry = request(&state.authorization.borrow(), command)?;
    let flag = state.file_dialog.clone();
    let guard = crate::desktop::file_dialog::Guard::begin(&flag)
        .ok_or_else(|| Error::new(E_ABORT, "Another dialog is active"))?;
    let accepted = choose(&entry);
    drop(guard);
    if !accepted {
        return Ok(());
    }
    let current = request(&state.authorization.borrow(), command)?;
    if !Arc::ptr_eq(&entry, &current) {
        return Err(Error::new(
            E_ABORT,
            "Projection recovery changed during confirmation",
        ));
    }
    super::super::queue(
        hwnd,
        state,
        AuthorizationRequest::Projection(Request::Compensate(entry)),
    )
}
