//! Save a formal Art result's exact bytes only after a user chooses a new destination.
use super::*;
use crate::desktop::{
    configuration_stamp::Stamp, loom_output_file::File, loom_result_state::OutputStamp,
};
use std::{os::windows::ffi::OsStringExt, sync::atomic::AtomicBool};
use windows::core::PWSTR;

pub(in crate::desktop) const COMMAND: usize = 0x106e;

pub(in crate::desktop) struct Selection {
    configuration: Stamp,
    output: OutputStamp,
}

pub(in crate::desktop) fn available(state: &State) -> bool {
    state.is_art() && state.execution_results.borrow().encoded_file().is_some()
}

impl Selection {
    pub(in crate::desktop) fn capture(state: &State) -> Option<Self> {
        available(state).then(|| Self {
            configuration: Stamp::capture(state),
            output: state.execution_results.borrow().output_stamp(),
        })
    }

    fn file(&self, state: &State) -> Option<File> {
        let results = state.execution_results.borrow();
        if self.output.matches(&results) && self.configuration.matches(state) {
            results.encoded_file().cloned()
        } else {
            None
        }
    }

    pub(in crate::desktop) unsafe fn start(self, hwnd: HWND, state: &State) {
        if state.export.borrow().is_some() || state.modals.blocked() || state.group_locked.get() {
            return;
        }
        let Some(file) = self.file(state) else {
            report(hwnd, crate::ui_text::text("export-document-changed"));
            return;
        };
        let Some(_dialog) = Dialog::begin(&state.file_dialog) else {
            return;
        };
        let (suggestion, filter, extension) = file.dialog_format();
        let mut name = vec![0u16; 32768];
        for (out, unit) in name.iter_mut().zip(suggestion.encode_utf16()) {
            *out = unit;
        }
        let title = HSTRING::from(crate::ui_text::text("export-art-file"));
        let mut options = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: hwnd,
            lpstrFile: PWSTR(name.as_mut_ptr()),
            nMaxFile: name.len() as u32,
            lpstrFilter: filter,
            lpstrDefExt: extension,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if !GetSaveFileNameW(&mut options).as_bool() {
            if CommDlgExtendedError() != COMMON_DLG_ERRORS(0) && IsWindow(Some(hwnd)).as_bool() {
                report(hwnd, crate::ui_text::text("export-dialog-failed"));
            }
            return;
        }
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        if self.file(state).is_none() {
            report(hwnd, crate::ui_text::text("export-document-changed"));
            return;
        }
        let end = name
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(name.len());
        let path = PathBuf::from(std::ffi::OsString::from_wide(&name[..end]));
        spawn(hwnd, state, move || {
            file.save(&path, &AtomicBool::new(false)).map_err(|error| {
                crate::ui_text::format(
                    "export-art-file-failed",
                    &[("error", error.to_string().into())],
                )
            })
        });
    }
}
