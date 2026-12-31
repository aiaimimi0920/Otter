//! Borderless dark-glass input modal for one public Art parameter; owns independent values without document borrows.
use super::parameter_value::{Spec, MAX_TEXT};
use crate::desktop::modal_shell::{self, controls::Style};
use crate::win_prelude::windowsandmessaging::*;
use serde_json::Value;
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

const INPUT: i32 = 101;
const ERROR: i32 = 102;
const DOWN: usize = 103;
const UP: usize = 104;
const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;

struct Input {
    slider: Option<super::parameter_slider::Control>,
    spec: Spec,
    text: String,
    result: Option<Value>,
}

pub(super) unsafe fn show(owner: HWND, spec: Spec, text: String) -> Option<Value> {
    let template = template(&spec);
    let mut input = Input {
        slider: None,
        spec,
        text,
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
            "Parameter dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    input.result
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    let ptr_peek = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *const Input;
    let (extra, sl_extra) = if !ptr_peek.is_null() {
        (
            if (*ptr_peek).spec.multiline { 80 } else { 0 },
            if (*ptr_peek).spec.number { 24 } else { 0 },
        )
    } else {
        (0, 0)
    };
    let card = [[10, 28, 250, 62 + extra + sl_extra]];
    let footer_y = 96 + extra + sl_extra;
    if let Some(r) =
        modal_shell::handle_chrome(hwnd, message, wparam, lparam, &card, Some(footer_y))
    {
        return r;
    }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lparam.0);
        let _ = modal_shell::install_live(
            hwnd,
            &[INPUT],
            &[],
            &[IDOK.0, IDCANCEL.0, DOWN as i32, UP as i32],
        );
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
        let input = &*(lparam.0 as *const Input);
        let _ = SetDlgItemTextW(hwnd, INPUT, &HSTRING::from(&input.text));
        let _ = SetDlgItemTextW(hwnd, ERROR, &HSTRING::from(input.spec.hint()));
        if let Ok(edit) = GetDlgItem(Some(hwnd), INPUT) {
            SendMessageW(edit, 0x00C5, Some(WPARAM(MAX_TEXT)), Some(LPARAM(0)));
            SendMessageW(edit, 0x00B1, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        let range = input.spec.slider(&input.text);
        let ex = if input.spec.multiline { 80 } else { 0 };
        if let Some(range) = range {
            let mut rect = RECT {
                left: 16,
                top: 56 + ex,
                right: 254,
                bottom: 74 + ex,
            };
            if MapDialogRect(hwnd, &mut rect).is_ok() {
                match super::parameter_slider::Control::create(hwnd, rect, range) {
                    Ok(slider) => (*(lparam.0 as *mut Input)).slider = Some(slider),
                    Err(error) => eprintln!("Parameter slider unavailable: {error}"),
                }
            }
        }
        return 1;
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), 0);
        return 0;
    }
    if message == WM_DRAWITEM && lparam.0 != 0 {
        let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
        let (style, bg) = match item.CtlID as usize {
            x if x == IDOK.0 as usize => (Style::Primary, modal_shell::BG_FOOTER),
            x if x == IDCANCEL.0 as usize => (Style::Ghost, modal_shell::BG_FOOTER),
            DOWN | UP => (Style::Ghost, modal_shell::BG_CARD),
            _ => return 0,
        };
        modal_shell::controls::draw(item, style, bg);
        return 1;
    }
    if message == WM_HSCROLL
        || message == WM_COMMAND
            && (wparam.0 & 0xffff) == INPUT as usize
            && (wparam.0 >> 16) == EN_CHANGE as usize
    {
        let pointer = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input;
        if pointer.is_null() {
            return 0;
        }
        if message == WM_HSCROLL {
            let text = (*pointer)
                .slider
                .as_ref()
                .and_then(|slider| slider.changed(lparam));
            if let Some(text) = text {
                let _ = SetDlgItemTextW(hwnd, INPUT, &HSTRING::from(text));
            }
        } else if (*pointer).slider.is_some() {
            let mut buffer = vec![0; MAX_TEXT + 1];
            let count = GetDlgItemTextW(hwnd, INPUT, &mut buffer) as usize;
            let range = String::from_utf16(&buffer[..count])
                .ok()
                .and_then(|text| (*pointer).spec.slider(&text));
            if let (Some(slider), Some(range)) = ((*pointer).slider.as_mut(), range) {
                slider.sync(range);
            }
        }
        return 1;
    }
    if message == WM_CLOSE || message == WM_COMMAND && wparam.0 & 0xffff == IDCANCEL.0 as usize {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    let command = wparam.0 & 0xffff;
    if message != WM_COMMAND || ![IDOK.0 as usize, DOWN, UP].contains(&command) {
        return 0;
    }
    let pointer = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input;
    if pointer.is_null() {
        return 0;
    }
    let input = &mut *pointer;
    let mut buffer = vec![0; MAX_TEXT + 1];
    let count = GetDlgItemTextW(hwnd, INPUT, &mut buffer) as usize;
    if command == DOWN || command == UP {
        if let Some(text) = String::from_utf16(&buffer[..count])
            .ok()
            .and_then(|text| input.spec.stepped(&text, command == UP))
        {
            let _ = SetDlgItemTextW(hwnd, INPUT, &HSTRING::from(text));
        }
        return 1;
    }
    let value = String::from_utf16(&buffer[..count])
        .ok()
        .and_then(|text| input.spec.parse(&text));
    if let Some(value) = value {
        input.result = Some(value);
        let _ = EndDialog(hwnd, 1);
    } else {
        let _ = SetDlgItemTextW(
            hwnd,
            ERROR,
            &HSTRING::from(crate::ui_text::format1(
                "dialog-input-invalid",
                "hint",
                input.spec.hint(),
            )),
        );
    }
    1
}

fn template(spec: &Spec) -> Vec<u32> {
    let extra = if spec.multiline { 80u16 } else { 0u16 };
    let slider_extra = if spec.number { 24u16 } else { 0u16 };
    let fy = 96 + extra + slider_extra;
    let mut data = Vec::<u16>::new();
    let string = |d: &mut Vec<u16>, t: &str| d.extend(t.encode_utf16().chain([0]));
    let dword = |d: &mut Vec<u16>, v: u32| d.extend([v as u16, (v >> 16) as u16]);
    dword(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32,
    );
    dword(&mut data, 0);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let mut controls = vec![
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            270,
            24,
            spec.title.as_str(),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 244, 4, 20, 16, ""),
        (
            INPUT as u16,
            0x81,
            WS_BORDER.0
                | WS_TABSTOP.0
                | if spec.multiline {
                    WS_VSCROLL.0
                        | ES_MULTILINE as u32
                        | ES_WANTRETURN as u32
                        | ES_AUTOVSCROLL as u32
                } else {
                    ES_AUTOHSCROLL as u32
                },
            16,
            35,
            if spec.number { 182 } else { 238 },
            16 + extra,
            "",
        ),
        (
            ERROR as u16,
            0x82,
            0,
            16,
            56 + extra + slider_extra,
            238,
            28,
            "",
        ),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            122,
            fy + 5,
            64,
            18,
            crate::ui_text::text("common-cancel"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            btn,
            192,
            fy + 5,
            68,
            18,
            crate::ui_text::text("common-ok"),
        ),
    ];
    if spec.number {
        controls.extend([
            (DOWN as u16, 0x80, btn, 202, 35, 24, 16, "−"),
            (UP as u16, 0x80, btn, 230, 35, 24, 16, "+"),
        ]);
    }
    data.extend([controls.len() as u16, 0, 0, 270, fy + 28, 0, 0]);
    string(&mut data, &spec.title);
    data.push(9);
    string(&mut data, "Microsoft YaHei UI");
    for (id, class, style, x, y, width, height, text) in controls {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        dword(&mut data, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut data, 0);
        data.extend([x, y, width, height, id, 0xffff, class]);
        string(&mut data, text);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|v| v[0] as u32 | ((v[1] as u32) << 16))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_dialog_controls_share_draft_without_committing() {
        let raw = serde_json::json!({"id":"art","parameters":[{"id":"value","type":"number","min":0,"max":1,"step":0.1}]});
        let capability = crate::loom_capability::Capability::new(&raw).unwrap();
        let spec = Spec::from_parameter(&capability.parameters().next().unwrap()).unwrap();
        let template = template(&spec);
        let mut input = Input {
            slider: None,
            spec,
            text: "0.2".into(),
            result: None,
        };
        unsafe {
            let hwnd = CreateDialogIndirectParamW(
                None,
                template.as_ptr().cast(),
                None,
                Some(procedure),
                LPARAM(&mut input as *mut _ as isize),
            )
            .unwrap();
            assert!(!IsWindowVisible(hwnd).as_bool());
            crate::desktop::modal_bitmap_fixture::dialog_pair(hwnd, "parameter-input");
            let slider = GetDlgItem(Some(hwnd), super::super::parameter_slider::ID).unwrap();
            SendMessageW(
                slider,
                windows::Win32::UI::Controls::TBM_SETPOS,
                Some(WPARAM(0)),
                Some(LPARAM(3000)),
            );
            SendMessageW(hwnd, WM_HSCROLL, None, Some(LPARAM(slider.0 as isize)));
            let mut buffer = [0; 64];
            let count = GetDlgItemTextW(hwnd, INPUT, &mut buffer) as usize;
            assert_eq!(String::from_utf16(&buffer[..count]).unwrap(), "0.3");
            SendMessageW(hwnd, WM_COMMAND, Some(WPARAM(UP)), None);
            let count = GetDlgItemTextW(hwnd, INPUT, &mut buffer) as usize;
            assert_eq!(String::from_utf16(&buffer[..count]).unwrap(), "0.4");
            assert_eq!(SendMessageW(slider, WM_USER, None, None).0, 4000);
            assert!(input.result.is_none());
            DestroyWindow(hwnd).unwrap();
            assert!(!crate::desktop::strip_theme::modeless::tracks(hwnd));
            assert!(!IsWindow(Some(slider)).as_bool());
        }
    }
}
