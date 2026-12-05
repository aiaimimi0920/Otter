//! Bounded four-field dark-glass naming editor; dialogs hold drafts only, and cancellation changes neither shared settings nor files.
use crate::desktop::modal_shell::{self, controls::Style};
use crate::file_naming_settings::Settings;
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::*,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
    },
};

#[path = "naming_dialog_template.rs"]
mod layout;

const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;
const LIMIT: usize = 4096;

struct Input {
    initial: Settings,
    active_edit: i32,
    result: Option<Settings>,
}

pub(super) unsafe fn show(owner: HWND, initial: Settings) -> Option<Settings> {
    let mut input = Input {
        initial,
        active_edit: 101,
        result: None,
    };
    let template = layout::template();
    if DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&mut input as *mut _ as isize),
    ) == -1
    {
        eprintln!(
            "Naming dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    input.result
}

fn parse(initial: &Settings, fields: &[String; 4]) -> Option<Settings> {
    if fields.iter().any(|value| value.len() > LIMIT) {
        return None;
    }
    let mut next = initial.clone();
    next.sticker_save_pattern.clone_from(&fields[0]);
    next.drag_export_pattern.clone_from(&fields[1]);
    next.clipboard_file_pattern.clone_from(&fields[2]);
    next.title_max_length = fields[3].trim().parse().ok()?;
    next.validate().ok()?;
    Some(next)
}

unsafe fn append_chip(hwnd: HWND, edit_id: i32, token: &str) {
    let mut buf = [0u16; LIMIT + 2];
    let n = GetDlgItemTextW(hwnd, edit_id, &mut buf) as usize;
    let cur = String::from_utf16_lossy(&buf[..n]);
    if cur.len() + token.len() + 1 > LIMIT {
        return;
    }
    let sep = if cur.is_empty() || cur.ends_with('_') || cur.ends_with('-') {
        ""
    } else {
        "_"
    };
    let next = format!("{cur}{sep}{token}");
    let _ = SetDlgItemTextW(hwnd, edit_id, &HSTRING::from(&next));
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
            .chain(layout::CHIP_BASE..layout::CHIP_BASE + 6)
            .collect();
        let _ = modal_shell::install(hwnd, &[101, 102, 103, 104], &[], &btns);
        let input = &*(lp.0 as *const Input);
        let values = [
            &input.initial.sticker_save_pattern,
            &input.initial.drag_export_pattern,
            &input.initial.clipboard_file_pattern,
            &input.initial.title_max_length.to_string(),
        ];
        for (index, value) in values.into_iter().enumerate() {
            let id = 101 + index as i32;
            let _ = SetDlgItemTextW(hwnd, id, &HSTRING::from(value));
            if let Ok(edit) = GetDlgItem(Some(hwnd), id) {
                SendMessageW(
                    edit,
                    0x00C5,
                    Some(WPARAM(if index == 3 { 3 } else { LIMIT })),
                    Some(LPARAM(0)),
                );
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
            x if (layout::CHIP_BASE..layout::CHIP_BASE + 6).contains(&x) => {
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
    let input = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input;
    if input.is_null() {
        return 0;
    }
    let id = (wp.0 & 0xffff) as i32;
    let notify = ((wp.0 >> 16) & 0xffff) as u32;
    if (101..=103).contains(&id) && notify == EN_SETFOCUS {
        (*input).active_edit = id;
        return 1;
    }
    if (layout::CHIP_BASE..layout::CHIP_BASE + 6).contains(&id) {
        let token = layout::CHIPS[(id - layout::CHIP_BASE) as usize];
        append_chip(hwnd, (*input).active_edit, token);
        return 1;
    }
    if id != IDOK.0 {
        return 0;
    }
    // Read one extra character to reject oversized input rather than accepting truncated prefixes as valid drafts.
    let fields = std::array::from_fn(|index| {
        let mut buffer = [0u16; LIMIT + 2];
        let count = GetDlgItemTextW(hwnd, 101 + index as i32, &mut buffer) as usize;
        String::from_utf16_lossy(&buffer[..count])
    });
    if let Some(next) = parse(&(*input).initial, &fields) {
        (*input).result = Some(next);
        let _ = EndDialog(hwnd, 1);
    } else {
        let _ = SetDlgItemTextW(
            hwnd,
            105,
            &HSTRING::from(crate::ui_text::text("naming-validation")),
        );
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fields() -> [String; 4] {
        ["保存_{title}", "拖出_{shortId}", "剪贴板_{kind}", "12"].map(str::to_owned)
    }
    #[test]
    fn all_fields_are_validated_together_and_policy_is_retained() {
        let original = Settings::default();
        let next = parse(&original, &fields()).unwrap();
        assert_eq!(next.sticker_save_pattern, "保存_{title}");
        assert_eq!(next.drag_export_pattern, "拖出_{shortId}");
        assert_eq!(next.clipboard_file_pattern, "剪贴板_{kind}");
        assert_eq!(next.title_max_length, 12);
        assert_eq!(next.collision_policy, original.collision_policy);
        assert_eq!(original, Settings::default());
        assert!(!layout::template().is_empty());
    }
    #[test]
    fn invalid_fields_never_produce_partial_settings() {
        for index in 0..3 {
            for invalid in [
                "{unknown}".into(),
                "x".repeat(LIMIT + 1),
                "中".repeat(LIMIT / 3 + 1),
            ] {
                let mut values = fields();
                values[index] = invalid;
                assert!(parse(&Settings::default(), &values).is_none());
            }
        }
        for invalid in ["", "0", "241", "1.5", "-1", "NaN", "18446744073709551616"] {
            let mut values = fields();
            values[3] = invalid.into();
            assert!(parse(&Settings::default(), &values).is_none());
        }
    }
}
