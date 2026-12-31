//! Bounded menu data and explicit requests for legacy delivery; no credentials, networking, or claims of saving/presentation.
use super::{Request as AuthorizationRequest, View as AuthorizationView};
use crate::projection_delivery::{Invitation, MAX_INVITATIONS};
use std::sync::Arc;
use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, GetWindowLongPtrW, IsWindow, GWLP_USERDATA, HMENU, IDYES, MB_DEFBUTTON2,
    MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO, MF_ENABLED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
};
pub(in crate::desktop) const REFRESH: usize = 0x1300;
pub(in crate::desktop) const REJECT_BASE: usize = 0x1340;
pub(in crate::desktop) const ACCEPT_BASE: usize = 0x1400;
pub(in crate::desktop) const REATTACH_BASE: usize = 0x1500;
#[path = "device_projection_accept_ui.rs"]
pub(in crate::desktop) mod accept;
#[path = "device_projection_recovery_ui.rs"]
pub(in crate::desktop) mod recovery;
pub(in crate::desktop) enum Request {
    Refresh,
    Import(Arc<crate::projection_delivery::share::Import>),
    Reject(Arc<Invitation>),
    Accept(Arc<Invitation>),
    Reattach(Arc<Invitation>),
    Compensate(Arc<crate::projection_delivery::journal::Ticket>),
    Display(Arc<crate::projection_delivery::journal::Ticket>),
}
#[derive(Default)]
pub(in crate::desktop) struct View {
    pub entries: Vec<Arc<Invitation>>,
    pub busy: bool,
    pub status: String,
    pub recovery: recovery::View,
    pub participation: Option<super::policy::Participation>,
}
pub(super) fn handles(command: usize) -> bool {
    command == REFRESH
        || (REJECT_BASE..REJECT_BASE + MAX_INVITATIONS).contains(&command)
        || (ACCEPT_BASE..ACCEPT_BASE + MAX_INVITATIONS).contains(&command)
        || (REATTACH_BASE..REATTACH_BASE + MAX_INVITATIONS).contains(&command)
        || recovery::handles(command)
        || recovery::handles_display(command)
}
fn available(view: &AuthorizationView) -> bool {
    !view.closed
        && !view.busy
        && !view.account.busy
        && !view.projection.busy
        && !view.targets.busy
        && view.request.is_none()
        && view.origin.is_some()
        && view.consent.participation().is_some()
}
pub(super) fn request(view: &AuthorizationView, command: usize) -> Result<Request> {
    if recovery::handles_display(command) {
        return recovery::display_request(view, command).map(Request::Display);
    }
    if recovery::handles(command) {
        return recovery::request(view, command).map(Request::Compensate);
    }
    if !available(view) {
        return Err(Error::new(E_ABORT, "Projection inbox unavailable"));
    }
    if command == REFRESH {
        return Ok(Request::Refresh);
    }
    let accepting = (ACCEPT_BASE..ACCEPT_BASE + MAX_INVITATIONS).contains(&command);
    let reattaching = (REATTACH_BASE..REATTACH_BASE + MAX_INVITATIONS).contains(&command);
    if accepting && view.consent.stamp().is_none() {
        return Err(Error::new(E_ABORT, "Receive policy disallows new pushes"));
    }
    let entry = command
        .checked_sub(if reattaching {
            REATTACH_BASE
        } else if accepting {
            ACCEPT_BASE
        } else {
            REJECT_BASE
        })
        .filter(|index| *index < MAX_INVITATIONS)
        .and_then(|index| view.projection.entries.get(index))
        .filter(|entry| {
            entry.accepted() == reattaching && view.origin.as_deref() == Some(entry.origin())
        })
        .cloned()
        .ok_or_else(|| Error::new(E_ABORT, "Projection selection expired"))?;
    Ok(if reattaching {
        Request::Reattach(entry)
    } else if accepting {
        Request::Accept(entry)
    } else {
        Request::Reject(entry)
    })
}
pub(in crate::desktop) fn reset(view: &mut AuthorizationView) {
    view.projection = View::default();
    if matches!(view.request, Some(AuthorizationRequest::Projection(_))) {
        view.request = None;
    }
}
pub(super) unsafe fn append_menu(menu: HMENU, view: &AuthorizationView) -> Result<()> {
    let enabled = available(view);
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    AppendMenuW(
        menu,
        MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED },
        REFRESH,
        &windows::core::HSTRING::from(crate::ui_text::text("integration-refresh-inbox")),
    )?;
    if !view.projection.status.is_empty() {
        AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            &HSTRING::from(view.projection.status.replace('&', "&&")),
        )?;
    }
    for (index, entry) in view
        .projection
        .entries
        .iter()
        .enumerate()
        .take(MAX_INVITATIONS)
    {
        let active = enabled && view.origin.as_deref() == Some(entry.origin());
        let name: String = entry.source_name().chars().take(64).collect();
        let suffix = if entry.source_name().chars().count() > 64 {
            "…"
        } else {
            ""
        };
        let label = format!(
            "{}{}：{name}{suffix} · {}",
            if entry.peer_id().is_some() {
                crate::ui_text::text("integration-offline-prefix")
            } else {
                ""
            },
            if entry.accepted() {
                crate::ui_text::text("integration-restore-accepted")
            } else {
                crate::ui_text::text("integration-reject-delivery")
            },
            &entry.envelope().projection_id()[11..19]
        )
        .replace('&', "&&");
        if !entry.accepted() {
            AppendMenuW(
                menu,
                MF_STRING
                    | if active && view.consent.stamp().is_some() {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
                ACCEPT_BASE + index,
                &HSTRING::from(
                    crate::ui_text::format4(
                        "integration-accept-delivery-label",
                        "offline",
                        if entry.peer_id().is_some() {
                            "yes"
                        } else {
                            "no"
                        },
                        "name",
                        name.as_str(),
                        "suffix",
                        suffix,
                        "id",
                        &entry.envelope().projection_id()[11..19],
                    )
                    .replace('&', "&&"),
                ),
            )?;
        }
        AppendMenuW(
            menu,
            MF_STRING | if active { MF_ENABLED } else { MF_GRAYED },
            if entry.accepted() {
                REATTACH_BASE
            } else {
                REJECT_BASE
            } + index,
            &HSTRING::from(label),
        )?;
    }
    recovery::append_menu(menu, view)
}
pub(in crate::desktop) unsafe fn execute(
    hwnd: windows::Win32::Foundation::HWND,
    state: &super::State,
    command: usize,
) -> Result<()> {
    if recovery::handles(command) {
        recovery::confirm(hwnd, state, command)
    } else if (ACCEPT_BASE..ACCEPT_BASE + MAX_INVITATIONS).contains(&command)
        || (REATTACH_BASE..REATTACH_BASE + MAX_INVITATIONS).contains(&command)
    {
        accept::confirm(hwnd, state, command)
    } else {
        let request = request(&state.authorization.borrow(), command)?;
        super::queue(hwnd, state, AuthorizationRequest::Projection(request))
    }
}
