//! Global settings live with the tray's language/startup preferences, not in export actions.
use super::{archive, State};
use crate::desktop::export_job::ExportPreference;
use windows::{
    core::{Error, Result, HSTRING},
    Win32::{Foundation::E_FAIL, UI::WindowsAndMessaging::*},
};
const OFF: usize = 0x2463;
const ON: usize = 0x2464;
fn fail(s: String) -> Error {
    Error::new(E_FAIL, s)
}
struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}
unsafe fn attach(parent: HMENU, child: Menu, key: &str) -> Result<()> {
    AppendMenuW(
        parent,
        MF_POPUP,
        child.0 .0 as usize,
        &HSTRING::from(crate::ui_text::text(key)),
    )?;
    std::mem::forget(child);
    Ok(())
}
pub(super) unsafe fn append(parent: HMENU, state: &State) -> Result<()> {
    let current = ExportPreference::current().ok().map(|p| p.mark.enabled);
    let section = Menu(CreatePopupMenu()?);
    let options = Menu(CreatePopupMenu()?);
    for (id, key, value) in [
        (OFF, "export-policy-off", false),
        (ON, "export-policy-on", true),
    ] {
        let flag = match current {
            None => MF_GRAYED,
            Some(v) if v == value => MF_CHECKED,
            _ => MF_STRING,
        };
        AppendMenuW(
            options.0,
            MF_STRING | flag,
            id,
            &HSTRING::from(crate::ui_text::text(key)),
        )?;
    }
    attach(section.0, options, "export-policy-watermark")?;
    archive::append(section.0, state)?;
    attach(parent, section, "export-policy-settings")
}
pub(in crate::desktop) fn execute(id: usize) -> Result<bool> {
    if !matches!(id, ON | OFF) {
        return Ok(false);
    }
    ExportPreference::current()
        .and_then(|p| p.set_global(id == ON))
        .map_err(fail)?;
    Ok(true)
}
