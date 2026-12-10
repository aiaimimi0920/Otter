//! One draft for all three settings pages. Invalid input never publishes a partial draft.
use super::modal_shell::{self, controls::Style, field::Unit};
use crate::{cache_policy, file_naming, file_naming_settings, session_library::recycle::policy};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
    },
};

#[path = "preferences_layout.rs"]
mod layout;

const USER: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX((2 * size_of::<isize>()) as i32);
const MB: u64 = 1_000_000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Page {
    Naming,
    Cache,
    #[default]
    Recycle,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Draft {
    pub naming: file_naming_settings::Settings,
    pub cache: cache_policy::Policy,
    pub recycle: policy::Policy,
}

struct Dialog {
    initial: Draft,
    page: Page,
    active_pattern: i32,
    result: Option<Draft>,
}

pub(super) unsafe fn show(owner: HWND, page: Page, initial: Draft) -> Option<Draft> {
    let mut dialog = Dialog {
        initial,
        page,
        active_pattern: 101,
        result: None,
    };
    if DialogBoxIndirectParamW(
        None,
        layout::template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&mut dialog as *mut _ as isize),
    ) == -1
    {
        eprintln!(
            "Preferences dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    dialog.result
}

fn display_mb(bytes: u64) -> String {
    let fraction = bytes % MB;
    if fraction == 0 {
        return (bytes / MB).to_string();
    }
    let digits = format!("{fraction:06}");
    format!("{}.{}", bytes / MB, digits.trim_end_matches('0'))
}

fn parse_mb(value: &str) -> Option<u64> {
    let (whole, fraction) = value.trim().split_once('.').unwrap_or((value.trim(), ""));
    if whole.is_empty()
        || fraction.len() > 6
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let bytes = whole.parse::<u64>().ok()?.checked_mul(MB)?;
    if fraction.is_empty() {
        return Some(bytes);
    }
    bytes.checked_add(fraction.parse::<u64>().ok()? * 10u64.pow(6 - fraction.len() as u32))
}

unsafe fn read(hwnd: HWND, id: i32) -> String {
    let mut buf = [0; 4098];
    let n = GetDlgItemTextW(hwnd, id, &mut buf) as usize;
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn label(hwnd: HWND, id: i32, value: &str) {
    let _ = SetDlgItemTextW(hwnd, id, &HSTRING::from(value));
}

unsafe fn parse(hwnd: HWND, old: &Draft) -> Result<Draft, Page> {
    let naming = file_naming_settings::Settings {
        sticker_save_pattern: read(hwnd, 101),
        drag_export_pattern: read(hwnd, 102),
        clipboard_file_pattern: read(hwnd, 103),
        title_max_length: read(hwnd, 104).trim().parse().map_err(|_| Page::Naming)?,
        ..old.naming.clone()
    };
    naming.validate().map_err(|_| Page::Naming)?;
    let cache = cache_policy::Policy {
        temp_cache_max_bytes: parse_mb(&read(hwnd, 111)).ok_or(Page::Cache)?,
        temp_cache_retention_days: read(hwnd, 112).trim().parse().map_err(|_| Page::Cache)?,
    }
    .validate()
    .map_err(|_| Page::Cache)?;
    let recycle = policy::Policy {
        recycle_bin_max_entries: read(hwnd, 121).trim().parse().map_err(|_| Page::Recycle)?,
        recycle_bin_retention_days: read(hwnd, 122).trim().parse().map_err(|_| Page::Recycle)?,
    }
    .validate()
    .map_err(|_| Page::Recycle)?;
    Ok(Draft {
        naming,
        cache,
        recycle,
    })
}

unsafe fn preview(hwnd: HWND, pattern: i32) {
    let example = read(hwnd, 104).trim().parse().ok().and_then(|limit| {
        file_naming::render(
            &read(hwnd, pattern),
            &file_naming::Context {
                app: "Otter",
                title: "Screenshot",
                width: Some(1920),
                height: Some(1080),
                ..Default::default()
            },
            &file_naming::Moment {
                date: "2026-12-04",
                time: "145230",
                timestamp: "20261204_145230",
            },
            limit,
        )
        .ok()
    });
    label(hwnd, 206, &example.unwrap_or_else(|| "—".into()));
}

unsafe fn place(hwnd: HWND, id: i32, x: i32, y: i32) {
    if let Ok(child) = GetDlgItem(Some(hwnd), id) {
        let mut r = RECT {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        };
        let _ = MapDialogRect(hwnd, &mut r);
        let _ = SetWindowPos(
            child,
            None,
            r.left,
            r.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS,
        );
    }
}

unsafe fn switch(hwnd: HWND, page: Page) {
    for (index, ids) in layout::PAGES.iter().enumerate() {
        for id in *ids {
            if let Ok(control) = GetDlgItem(Some(hwnd), *id) {
                modal_shell::set_child_visible_quiet(control, index == page as usize);
            }
        }
    }
    let y = layout::FOOTER[page as usize];
    place(hwnd, 207, 10, y - 22);
    place(hwnd, 2, 168, y + 6);
    place(hwnd, 1, 236, y + 6);
    let mut r = RECT {
        right: 342,
        bottom: y + 30,
        ..Default::default()
    };
    let _ = MapDialogRect(hwnd, &mut r);
    let _ = SetWindowPos(
        hwnd,
        None,
        0,
        0,
        r.right,
        r.bottom,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
    );
    modal_shell::present_atomic(hwnd);
}

unsafe fn initialize(hwnd: HWND, dialog: *mut Dialog) {
    let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    let buttons: Vec<_> = [1, 2]
        .into_iter()
        .chain(layout::TABS)
        .chain(310..314)
        .collect();
    let _ = modal_shell::install(hwnd, &layout::EDITS, &[], &buttons);
    SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(1)), None);
    let _ = modal_shell::segments::register(hwnd, &[&layout::TABS]);
    for (id, unit) in [
        (111, Unit::Mb),
        (112, Unit::Days),
        (121, Unit::Entries),
        (122, Unit::Days),
    ] {
        let _ = modal_shell::field::set_unit(hwnd, id, unit);
    }
    let old = &(*dialog).initial;
    let values = [
        old.naming.sticker_save_pattern.clone(),
        old.naming.drag_export_pattern.clone(),
        old.naming.clipboard_file_pattern.clone(),
        old.naming.title_max_length.to_string(),
        display_mb(old.cache.temp_cache_max_bytes),
        old.cache.temp_cache_retention_days.to_string(),
        old.recycle.recycle_bin_max_entries.to_string(),
        old.recycle.recycle_bin_retention_days.to_string(),
    ];
    for ((id, value), limit) in layout::EDITS
        .into_iter()
        .zip(values)
        .zip([4096, 4096, 4096, 3, 14, 4, 3, 4])
    {
        label(hwnd, id, &value);
        let _ = SendDlgItemMessageW(hwnd, id, 0x00c5, WPARAM(limit), LPARAM(0));
    }
    preview(hwnd, 101);
    switch(hwnd, (*dialog).page);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
        initialize(hwnd, lp.0 as *mut Dialog);
        return 1;
    }
    let dialog = GetWindowLongPtrW(hwnd, USER) as *mut Dialog;
    if dialog.is_null() {
        return 0;
    }
    let page = (*dialog).page as usize;
    if msg == WM_ERASEBKGND && wp.0 != 0 && page != 0 {
        modal_shell::paint_surface_with_dividers(
            hwnd,
            HDC(wp.0 as _),
            &layout::CARDS[page],
            &[[18, 62, 306]],
            Some(layout::FOOTER[page]),
        );
        return 1;
    }
    if let Some(result) = modal_shell::handle_chrome(
        hwnd,
        msg,
        wp,
        lp,
        &layout::CARDS[page],
        Some(layout::FOOTER[page]),
    ) {
        return result;
    }
    match msg {
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, USER, 0);
        }
        WM_CLOSE => {
            let _ = EndDialog(hwnd, 0);
            return 1;
        }
        WM_DRAWITEM if lp.0 != 0 => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            if item.CtlID == 206 {
                let mut rc = item.rcItem;
                let mut utf16: Vec<_> = read(hwnd, 206).encode_utf16().collect();
                SetBkMode(item.hDC, TRANSPARENT);
                SetTextColor(item.hDC, modal_shell::bgr(modal_shell::accent()));
                let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
                let previous = SelectObject(item.hDC, HGDIOBJ(font.0 as _));
                DrawTextW(
                    item.hDC,
                    &mut utf16,
                    &mut rc,
                    DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                SelectObject(item.hDC, previous);
                return 1;
            }
            let (style, bg) = match item.CtlID {
                1 => (Style::Primary, modal_shell::BG_FOOTER),
                2 => (Style::Ghost, modal_shell::BG_FOOTER),
                id @ 301..=303 => (
                    Style::Segment {
                        active: id == layout::TABS[page] as u32,
                    },
                    modal_shell::BG_HEADER,
                ),
                310..=313 => (Style::Chip, modal_shell::bg_modal()),
                _ => return 0,
            };
            modal_shell::controls::draw(item, style, bg);
            return 1;
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let notify = ((wp.0 >> 16) & 0xffff) as u32;
            match id {
                2 => {
                    let _ = EndDialog(hwnd, 0);
                }
                1 => match parse(hwnd, &(*dialog).initial) {
                    Ok(next) => {
                        (*dialog).result = Some(next);
                        let _ = EndDialog(hwnd, 1);
                    }
                    Err(page) => {
                        (*dialog).page = page;
                        switch(hwnd, page);
                        label(hwnd, 207, crate::ui_text::text("preferences-invalid"));
                    }
                },
                301..=303 if notify == BN_CLICKED => {
                    let page = [Page::Naming, Page::Cache, Page::Recycle][(id - 301) as usize];
                    (*dialog).page = page;
                    label(hwnd, 207, "");
                    switch(hwnd, page);
                }
                310..=313 if notify == BN_CLICKED => {
                    let edit = (*dialog).active_pattern;
                    let _ = SendDlgItemMessageW(
                        hwnd,
                        edit,
                        0x00c2,
                        WPARAM(1),
                        LPARAM(HSTRING::from(layout::CHIPS[(id - 310) as usize]).as_ptr() as isize),
                    );
                }
                101..=103 if notify == EN_SETFOCUS => {
                    (*dialog).active_pattern = id;
                    preview(hwnd, id);
                }
                101..=104 if notify == EN_CHANGE => preview(hwnd, (*dialog).active_pattern),
                _ => return 0,
            }
            return 1;
        }
        _ => {}
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_cache_megabytes_round_trip_every_byte_without_rounding() {
        for bytes in [0, 1, 33_554_433, 256_000_000, 17_179_869_184] {
            assert_eq!(parse_mb(&display_mb(bytes)), Some(bytes));
        }
        for invalid in ["NaN", "-1", "1.0000001", "0e8", "18446744073709551615"] {
            assert_eq!(parse_mb(invalid), None);
        }
    }

    #[test]
    fn preferences_window_switching_preserves_drafts_and_hides_other_page_controls() {
        unsafe {
            let mut dialog = Dialog {
                initial: Draft {
                    naming: Default::default(),
                    cache: Default::default(),
                    recycle: Default::default(),
                },
                page: Page::Cache,
                active_pattern: 101,
                result: None,
            };
            let template = layout::template();
            let hwnd = CreateDialogIndirectParamW(
                None,
                template.as_ptr().cast(),
                None,
                Some(proc),
                LPARAM(&mut dialog as *mut _ as isize),
            )
            .unwrap();
            let _window = crate::desktop::Window(hwnd);
            let mut ids = Vec::new();
            let mut child = GetWindow(hwnd, GW_CHILD);
            while let Ok(control) = child {
                ids.push(GetDlgCtrlID(control));
                child = GetWindow(control, GW_HWNDNEXT);
            }
            ids.sort_unstable();
            let mut expected = vec![
                1,
                2,
                207,
                modal_shell::TITLE_ID as i32,
                modal_shell::CLOSE_ID as i32,
            ];
            expected.extend(layout::TABS);
            expected.extend(layout::PAGES.iter().flat_map(|ids| ids.iter().copied()));
            expected.sort_unstable();
            assert_eq!(
                ids, expected,
                "Loom-managed pin interaction is not a local preference"
            );
            assert_eq!(
                read(hwnd, 1),
                format!("{} ↵", crate::ui_text::text("common-apply"))
            );
            let style = |id| GetWindowLongPtrW(GetDlgItem(Some(hwnd), id).unwrap(), GWL_STYLE);
            assert_ne!(style(111) & WS_VISIBLE.0 as isize, 0);
            assert_eq!(style(101) & WS_VISIBLE.0 as isize, 0);
            assert_eq!(style(111) & WS_BORDER.0 as isize, 0);
            crate::desktop::modal_bitmap_fixture::print(hwnd, "preferences-cache");
            label(hwnd, 111, "33.554433");
            SendMessageW(hwnd, WM_COMMAND, Some(WPARAM(303)), None);
            assert_ne!(style(121) & WS_VISIBLE.0 as isize, 0);
            assert_eq!(style(111) & WS_VISIBLE.0 as isize, 0);
            crate::desktop::modal_bitmap_fixture::print(hwnd, "preferences-recycle");
            SendMessageW(hwnd, WM_COMMAND, Some(WPARAM(301)), None);
            assert_ne!(style(101) & WS_VISIBLE.0 as isize, 0);
            assert_eq!(style(121) & WS_VISIBLE.0 as isize, 0);
            crate::desktop::modal_bitmap_fixture::print(hwnd, "preferences-naming");
            assert_eq!(
                parse(hwnd, &dialog.initial)
                    .ok()
                    .unwrap()
                    .cache
                    .temp_cache_max_bytes,
                33_554_433
            );
            assert!(dialog.result.is_none());
        }
    }
}
