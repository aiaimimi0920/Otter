//! The filter stores only indices. Even an 8 MiB history doesn't clone
//! thumbnails or replace entry identities as the user types.
use super::*;
use otter_core::library_search_filter::Query;
pub(super) const ID: usize = 401;
#[derive(Default)]
pub(super) struct Filter {
    pub colors: Vec<usize>,
    pub shots: Vec<usize>,
    pub filtered: bool,
}
#[cfg(test)]
impl Filter {
    pub fn contains(&self, id: usize) -> bool {
        match id {
            100..=123 => self.colors.contains(&(id - 100)),
            200..=223 => self.shots.contains(&(id - 200)),
            300..=323 => self.shots.contains(&(id - 300)),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filtered_commands_cannot_alias_another_entry_or_action() {
        let view = Filter {
            colors: vec![0, 23],
            shots: vec![1, 22],
            filtered: true,
        };
        for (id, visible) in [
            (99, false),
            (100, true),
            (101, false),
            (123, true),
            (124, false),
            (200, false),
            (201, true),
            (222, true),
            (223, false),
            (300, false),
            (301, true),
            (322, true),
            (323, false),
            (ID, false),
            (usize::MAX, false),
        ] {
            assert_eq!(view.contains(id), visible, "control {id}");
        }
    }
}
pub(super) unsafe fn create(hwnd: HWND, page: Page) -> Result<()> {
    let edit = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        w!("EDIT"),
        None,
        WS_VISIBLE | WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        0,
        0,
        1,
        1,
        Some(hwnd),
        Some(HMENU(ID as *mut _)),
        None,
        None,
    )?;
    SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(256)), None);
    crate::native_menu::cascade::side_edit::attach(edit)?;
    cue(edit, crate::ui_text::current_language(), page);
    position(hwnd);
    Ok(())
}
pub(super) unsafe fn cue(edit: HWND, lang: crate::ui_text::DisplayLanguage, page: Page) {
    let hint = HSTRING::from(crate::ui_text::text_for(lang, page.search()));
    SendMessageW(
        edit,
        EM_SETCUEBANNER,
        Some(WPARAM(1)),
        Some(LPARAM(hint.as_ptr() as isize)),
    );
}
pub(super) unsafe fn position(hwnd: HWND) {
    if let Ok(edit) = GetDlgItem(Some(hwnd), ID as i32) {
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_ok() {
            let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as i32;
            let _ = MoveWindow(
                edit,
                36 * dpi / 96,
                13 * dpi / 96,
                (client.right - 52 * dpi / 96).max(1),
                19 * dpi / 96,
                true,
            );
        }
    }
}
pub(super) unsafe fn refresh(hwnd: HWND, state: &State) {
    let mut buf = [0u16; 257];
    let len = GetDlgItemTextW(hwnd, ID as i32, &mut buf) as usize;
    let query = String::from_utf16_lossy(&buf[..len]);
    let q = Query::new(&query);
    let data = state.data.borrow();
    let mut f = state.filter.borrow_mut();
    f.filtered = !query.trim().is_empty();
    let Filter { colors, shots, .. } = &mut *f;
    if let Some(library) = &state.library {
        let rows = library.rows.borrow();
        shots.clear();
        shots.extend(
            rows.entries
                .iter()
                .enumerate()
                .filter_map(|(i, row)| row.keywords.matches(&q).then_some(i)),
        );
    } else {
        data.filter(&q, colors, shots);
    }
}
