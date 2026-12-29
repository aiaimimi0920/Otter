//! A status row, a mode switch and the same two-row grid for either direction.
use super::*;
#[path = "pin_settings_projection_icons.rs"]
mod icons;
use icons::icon;

type Control = (Field, bool);
const SQUARE: u16 = 28;
const GAP: u16 = 1;
const PITCH: u16 = SQUARE + GAP;
const ROW: u16 = 5 * PITCH - GAP;

// Translated captions and display-only policy values do not retire geometry drafts.
// Command identity, structure, active state, eligibility, and owner snapshots still do.
pub(super) fn same_commands(a: &[Vec<(Field, bool)>], b: &[Vec<(Field, bool)>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.len() == b.len()
                && a.iter().zip(b).all(|((a, a_enabled), (b, b_enabled))| {
                    a.id == b.id
                        && a_enabled == b_enabled
                        && match (&a.kind, &b.kind) {
                            (Kind::Action { active: a, .. }, Kind::Action { active: b, .. }) => {
                                a == b
                            }
                            (Kind::Label { .. }, Kind::Label { .. })
                            | (Kind::Dropdown { .. }, Kind::Dropdown { .. }) => true,
                            _ => a.kind == b.kind,
                        }
                })
        })
}
fn field(id: u16, label: &'static str, name: &str, kind: Kind, enabled: bool) -> Control {
    (
        Field {
            id,
            label: crate::ui_text::text(label),
            icon: Some(icon(name)),
            kind,
        },
        enabled,
    )
}
fn action(
    id: u16,
    label: &'static str,
    name: &str,
    value: &str,
    width: u16,
    active: bool,
    enabled: bool,
) -> Control {
    field(
        id,
        label,
        name,
        Kind::Action {
            value: value.into(),
            width,
            active,
        },
        enabled,
    )
}
fn square(id: u16, label: &'static str, name: &str, enabled: bool) -> Control {
    action(id, label, name, "", SQUARE, false, enabled)
}
fn label(
    id: u16,
    label: &'static str,
    name: &str,
    value: impl Into<String>,
    width: u16,
) -> Control {
    field(
        id,
        label,
        name,
        Kind::Label {
            value: value.into(),
            width,
        },
        true,
    )
}
unsafe fn status_row(state: &State, receive: bool) -> Result<(Vec<Control>, usize)> {
    let view = state.authorization.borrow();
    let (name, mut status) = loom_status(&view);
    let mut row = vec![square(
        LOOM,
        if view.connected {
            "pin-disconnect"
        } else {
            "pin-connect"
        },
        if view.connected { "Unlink" } else { "Link" },
        view.request.is_none(),
    )];
    let retry = view.sender.retry.as_ref() == Some(&state.unit_id);
    let conflict = state
        .projection_edit
        .borrow()
        .as_ref()
        .is_some_and(|o| o.authoritative().conflict().is_some());
    // Only three spare controls remain after the 17 common and 12 fixed
    // projection controls. A concurrent retry keeps both conflict choices in
    // the original, revalidated menu instead of truncating either share action.
    if conflict || view.editing.recovery {
        let flow = settings::items(Section::Flow, state)?;
        let available = |id| item(&flow, id).is_some_and(|i| i.enabled);
        if conflict {
            let keep = available(auth::editing::KEEP_LOCAL);
            let remote = available(auth::editing::USE_REMOTE);
            if retry {
                row.push(square(CONFLICT, "pin-conflict", "Conflict", keep || remote));
            } else {
                row.push(square(225, "pin-keep-local", "KeepLocal", keep));
                row.push(square(226, "pin-use-remote", "UseRemote", remote));
            }
        } else {
            let command = if state.projection_edit.borrow().is_some() {
                auth::editing::SUBMIT
            } else {
                auth::editing::INITIALIZE
            };
            row.push(square(224, "common-retry", "RetryEdit", available(command)));
        }
    }
    if retry {
        row.push(square(
            227,
            "pin-retry-projection",
            "Retry",
            view.request.is_none(),
        ));
        row.push(square(
            228,
            "pin-cancel-projection",
            "Cancel",
            view.sender.cancelable && view.request.is_none(),
        ));
    }
    let mut value = name.to_owned();
    if !receive {
        let (count, pending) = auth::sender::stops(&view, &state.unit_id)
            .filter(|b| !b.stopped() && Some(b.envelope().origin()) == view.origin.as_deref())
            .fold((0, 0), |(count, pending), b| {
                (count + 1, pending + usize::from(!b.linked()))
            });
        if pending > 0 {
            status |= frame::RECEIPT_PENDING;
        }
        if count > 0 {
            value = format!("{}/{count} · {name}", count - pending);
        }
    }
    let width = 148 - row.len() as u16 * PITCH;
    row.insert(0, label(217, "pin-loom", "Loom", value, width));
    Ok((row, status))
}

unsafe fn policy(state: &State) -> Result<Control> {
    use crate::projection_receive_policy::Policy;
    let menu = settings::items(Section::Policy, state)?;
    let view = state.authorization.borrow();
    let (label, name) = if view.consent.paused() {
        ("pin-paused", "PolicyPaused")
    } else {
        match view.consent.policy() {
            Policy::Auto => ("pin-policy-auto", "PolicyAuto"),
            Policy::Confirm => ("pin-policy-confirm", "PolicyConfirm"),
            Policy::Reject => ("pin-policy-reject", "PolicyReject"),
        }
    };
    Ok(square(
        POLICY,
        label,
        name,
        item(&menu, auth::policy::AUTO).is_some_and(|i| i.enabled),
    ))
}

#[cfg(test)]
pub(super) unsafe fn fields(state: &State, receive: bool) -> Result<Vec<Vec<Control>>> {
    Ok(fields_mode(state, &state.pin_settings.borrow().connections, receive)?.sections)
}
pub(super) unsafe fn fields_mode(
    state: &State,
    session: &Session,
    receive: bool,
) -> Result<Projection> {
    let (status_row, mut status) = status_row(state, receive)?;
    let switch = vec![
        action(SEND, "pin-send", "Send", "", 73, !receive, true),
        action(RECEIVE, "pin-receive", "Receive", "", 73, receive, true),
    ];
    let mut grid = Vec::with_capacity(8);
    let snapshot = !receive && session.snapshot_mode;
    let (mode, enabled) = if receive {
        (
            session.receive_mode(state),
            !state.authorization.borrow().closed,
        )
    } else {
        let enabled = auth::editing::can_choose_mode(state);
        grid.push(action(
            SNAPSHOT,
            "pin-flow-snapshot",
            "Snapshot",
            "",
            SQUARE,
            snapshot,
            enabled && state.projection_edit.borrow().is_none(),
        ));
        (auth::editing::mode(state), enabled)
    };
    grid.extend([
        action(
            ONE_WAY,
            if receive {
                "pin-receive-one-way"
            } else {
                "pin-one-way"
            },
            if receive { "OneWayReceive" } else { "OneWay" },
            "",
            SQUARE,
            !snapshot && mode == Mode::OneWay,
            enabled,
        ),
        action(
            TWO_WAY,
            if receive {
                "pin-receive-two-way"
            } else {
                "pin-two-way"
            },
            "TwoWay",
            "",
            SQUARE,
            !snapshot && mode == Mode::TwoWay,
            enabled,
        ),
    ]);
    let share = !snapshot && auth::share::available(state, receive);
    if receive {
        grid.extend([
            policy(state)?,
            square(222, "pin-qr-in", "QrIn", share),
            square(223, "pin-link-in", "LinkIn", share),
        ]);
        let ticket = source(state);
        status |= frame::RECEIVE_MODE;
        if ticket.is_some() {
            status |= frame::HAS_RECEIVE_SOURCE;
        }
        let id = ticket.as_ref().map_or("-", ReceiveSource::id);
        let menu = settings::items(Section::Receive, state)?;
        grid.extend([
            label(219, "pin-source-id", "Source", id, ROW - 2 * PITCH),
            square(COPY, "pin-copy-source-id", "Copy", ticket.is_some()),
            square(
                UNLINK,
                "pin-leave-projection",
                "Unlink",
                match ticket.as_ref() {
                    Some(ReceiveSource::Account(_)) => account_unlink_ready(state),
                    _ => unlink(state).is_some_and(|id| item(&menu, id).is_some_and(|i| i.enabled)),
                },
            ),
        ]);
    } else {
        let view = state.authorization.borrow();
        let directory = view
            .targets
            .directory
            .as_ref()
            .filter(|d| Some(d.origin()) == view.origin.as_deref());
        let target = |id, label, icon, count: usize| {
            action(
                id,
                label,
                icon,
                &count.to_string(),
                (ROW - 2 * GAP) / 3,
                false,
                true,
            )
        };
        let (qr, link) = if snapshot {
            ("pin-snapshot-direct-only", "pin-snapshot-direct-only")
        } else {
            ("pin-qr-out", "pin-link-out")
        };
        grid.extend([
            square(222, qr, "QrOut", share),
            square(223, link, "LinkOut", share),
            target(
                DEVICES,
                "pin-devices",
                "Devices",
                directory.map_or(0, |d| d.targets().len()),
            ),
            target(
                GROUPS,
                "pin-device-groups",
                "Groups",
                directory.and_then(|d| d.groups()).map_or(0, |g| g.len()),
            ),
            target(
                218,
                "pin-users",
                "Friends",
                directory.map_or(0, |d| d.users().len()),
            ),
        ]);
    }
    Ok(Projection {
        sections: vec![status_row, switch, grid],
        status,
    })
}
