//! Tray autostart options update only after user selection, rejecting operations whose state changed since the menu snapshot.
use super::*;
use crate::autostart::{self, Status};
pub(super) const COMMAND: usize = 0x106a;
fn presentation(status: Option<Status>) -> (MENU_ITEM_FLAGS, &'static str) {
    match status {
        Some(Status::Enabled) => (
            MF_STRING | MF_CHECKED,
            crate::ui_text::text("tray-autostart"),
        ),
        Some(Status::Disabled) => (MF_STRING, crate::ui_text::text("tray-autostart")),
        Some(Status::OtherInstallation) => {
            (MF_STRING, crate::ui_text::text("tray-autostart-other"))
        }
        None => (
            MF_STRING | MF_GRAYED,
            crate::ui_text::text("tray-autostart-unavailable"),
        ),
    }
}
pub(super) unsafe fn append(menu: HMENU) -> Result<Option<Status>> {
    let status = match autostart::query() {
        Ok(status) => Some(status),
        Err(error) => {
            eprintln!("native-autostart-read: {error}");
            None
        }
    };
    let (flags, label) = presentation(status);
    AppendMenuW(menu, flags, COMMAND, &windows::core::HSTRING::from(label))?;
    Ok(status)
}
fn update(
    snapshot: Option<Status>,
    query: impl FnOnce() -> std::io::Result<Status>,
    set: impl FnOnce(bool) -> std::io::Result<Status>,
) -> std::io::Result<()> {
    let Some(expected @ (Status::Enabled | Status::Disabled | Status::OtherInstallation)) =
        snapshot
    else {
        return Err(std::io::Error::other("Startup state is unavailable"));
    };
    if query()? != expected {
        return Err(std::io::Error::other(
            "Startup state changed while menu was open",
        ));
    }
    set(expected != Status::Enabled)?;
    Ok(())
}
pub(super) unsafe fn execute(hwnd: HWND, state: &State, snapshot: Option<Status>) {
    if state.file_dialog.get() || state.modals.blocked() {
        return;
    }
    if let Err(error) = update(snapshot, autostart::query, autostart::set_enabled) {
        eprintln!("native-autostart-update: {error}");
        let Some(_guard) = crate::desktop::file_dialog::Guard::begin(&state.file_dialog) else {
            return;
        };
        crate::desktop::modal_message::show(
            Some(hwnd),
            &windows::core::HSTRING::from(crate::ui_text::text("tray-autostart-failed")),
            w!("Otter"),
            MB_OK | MB_ICONERROR,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_state_is_actual_unknown_is_disabled_and_foreign_entry_can_be_overwritten() {
        assert_eq!(
            presentation(Some(Status::Enabled)).0 & MF_CHECKED,
            MF_CHECKED
        );
        assert_eq!(presentation(None).0 & MF_GRAYED, MF_GRAYED);
        assert!(update(None, || panic!("unknown read"), |_| panic!("unknown write")).is_err());
        assert_eq!(
            presentation(Some(Status::OtherInstallation)).0 & (MF_GRAYED | MF_CHECKED),
            MENU_ITEM_FLAGS(0)
        );
        update(
            Some(Status::OtherInstallation),
            || Ok(Status::OtherInstallation),
            |enabled| {
                assert!(enabled);
                Ok(Status::Enabled)
            },
        )
        .unwrap();
        assert!(update(
            Some(Status::Disabled),
            || Ok(Status::Enabled),
            |_| panic!("stale write")
        )
        .is_err());
        update(
            Some(Status::Enabled),
            || Ok(Status::Enabled),
            |enabled| {
                assert!(!enabled);
                Ok(Status::Disabled)
            },
        )
        .unwrap();
        update(
            Some(Status::Disabled),
            || Ok(Status::Disabled),
            |enabled| {
                assert!(enabled);
                Ok(Status::Enabled)
            },
        )
        .unwrap();
    }
}
