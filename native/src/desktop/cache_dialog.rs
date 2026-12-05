//! Dark-glass two-field cache preferences modal; preserves exact integer byte quotas without MiB rounding.
use crate::cache_policy::Policy;
use crate::desktop::modal_shell::{self, controls::Style};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::*,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
    },
};

#[path = "cache_dialog_template.rs"]
mod layout;

const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;

struct Input {
    initial: Policy,
    result: Option<Policy>,
}

pub(super) unsafe fn show(owner: HWND, initial: Policy) -> Option<Policy> {
    let template = layout::template();
    let mut input = Input {
        initial,
        result: None,
    };
    if DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&mut input as *mut _ as isize),
    ) == -1
    {
        eprintln!(
            "Cache dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    input.result
}

fn parse(bytes: &str, days: &str) -> Option<Policy> {
    if bytes.len() > 11 || days.len() > 4 {
        return None;
    }
    Policy {
        temp_cache_max_bytes: bytes.trim().parse().ok()?,
        temp_cache_retention_days: days.trim().parse().ok()?,
    }
    .validate()
    .ok()
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = modal_shell::handle_chrome(
        hwnd,
        message,
        wp,
        lp,
        &layout::CARDS,
        Some(layout::FOOTER_Y),
    ) {
        return r;
    }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lp.0);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let btns: Vec<i32> = [IDOK.0, IDCANCEL.0]
            .into_iter()
            .chain(layout::CHIP_BASE..layout::CHIP_BASE + 4)
            .collect();
        let _ = modal_shell::install(hwnd, &[101, 102], &[], &btns);
        let input = &*(lp.0 as *const Input);
        for (id, limit, value) in [
            (101, 11, input.initial.temp_cache_max_bytes.to_string()),
            (102, 4, input.initial.temp_cache_retention_days.to_string()),
        ] {
            let _ = SetDlgItemTextW(hwnd, id, &HSTRING::from(value));
            if let Ok(edit) = GetDlgItem(Some(hwnd), id) {
                SendMessageW(edit, 0x00C5, Some(WPARAM(limit)), Some(LPARAM(0)));
            }
        }
        return 1;
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), 0);
        return 0;
    }
    if message == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let (style, bg) = match item.CtlID as i32 {
            x if x == IDOK.0 => (Style::Primary, modal_shell::BG_FOOTER),
            x if x == IDCANCEL.0 => (Style::Ghost, modal_shell::BG_FOOTER),
            x if (layout::CHIP_BASE..layout::CHIP_BASE + 4).contains(&x) => {
                (Style::Chip, modal_shell::BG_CARD)
            }
            _ => return 0,
        };
        modal_shell::controls::draw(item, style, bg);
        return 1;
    }
    if message == WM_CLOSE || (message == WM_COMMAND && wp.0 & 0xffff == IDCANCEL.0 as usize) {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if message != WM_COMMAND {
        return 0;
    }
    let id = (wp.0 & 0xffff) as i32;
    if (layout::CHIP_BASE..layout::CHIP_BASE + 4).contains(&id) {
        let val = layout::PRESETS[(id - layout::CHIP_BASE) as usize].1;
        let _ = SetDlgItemTextW(hwnd, 101, &HSTRING::from(val));
        return 1;
    }
    if id != IDOK.0 {
        return 0;
    }
    let input = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input;
    if input.is_null() {
        return 0;
    }
    let mut buffer = [0u16; 14];
    let count = GetDlgItemTextW(hwnd, 101, &mut buffer) as usize;
    let bytes = String::from_utf16_lossy(&buffer[..count]);
    let count = GetDlgItemTextW(hwnd, 102, &mut buffer) as usize;
    let days = String::from_utf16_lossy(&buffer[..count]);
    if let Some(policy) = parse(&bytes, &days) {
        (*input).result = Some(policy);
        let _ = EndDialog(hwnd, 1);
    } else {
        let _ = SetDlgItemTextW(
            hwnd,
            103,
            &HSTRING::from(crate::ui_text::text("cache-dialog-validation")),
        );
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_integer_ranges_zero_and_non_mebibyte_values_are_preserved() {
        assert_eq!(
            parse("33554433", "30").unwrap().temp_cache_max_bytes,
            33554433
        );
        assert_eq!(parse("0", "0").unwrap().temp_cache_retention_days, 0);
        assert!(parse("17179869184", "3650").is_some());
        for (bytes, days) in [
            ("", "7"),
            ("1", "7"),
            ("33554432.5", "7"),
            ("-1", "7"),
            ("17179869185", "7"),
            ("0", "3651"),
            ("0", "1.5"),
            ("0", "-1"),
        ] {
            assert!(parse(bytes, days).is_none());
        }
        assert!(!layout::template().is_empty());
    }
}
