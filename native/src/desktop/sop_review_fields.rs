//! Synchronize selected step fields without re-entering the review model during WM_COMMAND.
use super::*;
pub(super) unsafe fn get_edit_text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub(super) unsafe fn sync_edits() {
    let data = REVIEW.with(|r| {
        r.borrow().as_ref().map(|st| {
            let (title, note) = st
                .doc
                .steps
                .get(st.selected)
                .map_or(("", ""), |s| (s.title.as_str(), s.note.as_str()));
            (
                st.step_edit,
                st.note_edit,
                title.to_owned(),
                note.to_owned(),
            )
        })
    });
    if let Some((step_edit, note_edit, title, note)) = data {
        SYNCING.with(|s| s.set(true));
        let _ = SetWindowTextW(step_edit, &HSTRING::from(title.as_str()));
        let _ = SetWindowTextW(note_edit, &HSTRING::from(note.as_str()));
        SYNCING.with(|s| s.set(false));
    }
}

pub(super) unsafe fn refresh_preview() {
    let hwnd = REVIEW.with(|r| {
        r.borrow_mut().as_mut().map(|st| {
            st.preview = st
                .doc
                .steps
                .get(st.selected)
                .and_then(|s| export::render_step_image(&st.temp_dir, s, st.selected + 1));
            st.hwnd
        })
    });
    if let Some(hwnd) = hwnd {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
