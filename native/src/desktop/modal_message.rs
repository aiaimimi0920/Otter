//! Unified borderless dark right-angle modal message box (`#12161D` + `#D9FF38`) replacing raw `MessageBoxW`.
//! Preserves exact `MESSAGEBOX_STYLE` button/default-focus/escape contracts and scales cleanly to scrollable confirmations.
use crate::desktop::modal_shell::{self, controls::Style};
use crate::ui_text;
use otter_core::wave3_prefs::{AiMaxLongEdge, AiVisionPrefs};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::{DeleteObject, HDC, HFONT, HGDIOBJ},
        UI::{Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
};

#[path = "modal_message_layout.rs"]
mod layout;

pub(in crate::desktop) const BODY_EDIT_ID: i32 = 351;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);

pub(in crate::desktop) trait Text {
    fn into_text(self) -> String;
}

impl Text for &HSTRING {
    fn into_text(self) -> String {
        self.to_string_lossy()
    }
}

impl Text for HSTRING {
    fn into_text(self) -> String {
        self.to_string_lossy()
    }
}

impl Text for PCWSTR {
    fn into_text(self) -> String {
        if self.is_null() {
            return String::new();
        }
        unsafe { String::from_utf16_lossy(self.as_wide()) }
    }
}

impl Text for &str {
    fn into_text(self) -> String {
        self.to_owned()
    }
}

impl Text for String {
    fn into_text(self) -> String {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Info,
    Warning,
    Error,
}

impl Tone {
    pub(super) fn from_style(style: MESSAGEBOX_STYLE) -> Self {
        match style.0 & 0x0000_00F0 {
            0x10 => Self::Error,   // MB_ICONERROR / MB_ICONHAND
            0x30 => Self::Warning, // MB_ICONWARNING / MB_ICONEXCLAMATION
            _ => Self::Info,
        }
    }

    pub(super) fn rgb(self) -> u32 {
        match self {
            Self::Error => 0xF87171,
            Self::Warning => 0xF5C451,
            Self::Info => modal_shell::accent(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ButtonSpec {
    pub id: i32,
    pub label: &'static str,
}

pub(super) struct Spec {
    vision: Option<std::cell::Cell<AiVisionPrefs>>,
    pub owner: Option<HWND>,
    pub caption: String,
    pub body: String,
    pub tone: Tone,
    pub buttons: Vec<ButtonSpec>,
    pub default_id: i32,
    pub cancel_id: i32,
}

pub(super) struct State {
    pub spec: Spec,
    pub font: std::cell::Cell<HFONT>,
    pub card_rc: std::cell::Cell<RECT>,
    pub text_rc: std::cell::Cell<RECT>,
    pub footer_top: std::cell::Cell<i32>,
    pub scrollable: std::cell::Cell<bool>,
}

pub(super) fn normalize_newlines(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    let mut prev_cr = false;
    for ch in raw.chars() {
        if ch == '\0' {
            continue;
        }
        if ch == '\n' && !prev_cr {
            out.push('\r');
        }
        prev_cr = ch == '\r';
        out.push(ch);
    }
    out
}

pub(super) fn build_spec(
    owner: Option<HWND>,
    text: String,
    caption: String,
    style: MESSAGEBOX_STYLE,
) -> Spec {
    let valid_owner = owner.and_then(|hwnd| unsafe {
        if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        if !root.is_invalid() && IsWindow(Some(root)).as_bool() {
            Some(root)
        } else {
            Some(hwnd)
        }
    });
    let ok = ButtonSpec {
        id: IDOK.0,
        label: ui_text::text("common-ok"),
    };
    let cancel = ButtonSpec {
        id: IDCANCEL.0,
        label: ui_text::text("common-cancel"),
    };
    let yes = ButtonSpec {
        id: IDYES.0,
        label: ui_text::text("common-yes"),
    };
    let no = ButtonSpec {
        id: IDNO.0,
        label: ui_text::text("common-no"),
    };
    let (buttons, cancel_id) = match style.0 & 0x0000_000F {
        1 => (vec![ok, cancel], IDCANCEL.0),      // MB_OKCANCEL
        3 => (vec![yes, no, cancel], IDCANCEL.0), // MB_YESNOCANCEL
        4 => (vec![yes, no], IDNO.0),             // MB_YESNO
        _ => (vec![ok], IDOK.0),                  // MB_OK
    };
    let default_slot = match style.0 & 0x0000_0F00 {
        0x0100 => 1, // MB_DEFBUTTON2
        0x0200 => 2, // MB_DEFBUTTON3
        0x0300 => 3, // MB_DEFBUTTON4
        _ => 0,      // MB_DEFBUTTON1
    };
    let default_id = buttons.get(default_slot).unwrap_or(&buttons[0]).id;
    let caption = if caption.trim().is_empty() {
        "Otter".to_owned()
    } else {
        caption
    };
    Spec {
        vision: None,
        owner: valid_owner,
        caption,
        body: normalize_newlines(&text),
        tone: Tone::from_style(style),
        buttons,
        default_id,
        cancel_id,
    }
}

/// Drop-in dark right-angle modal replacement for `MessageBoxW`.
pub(in crate::desktop) unsafe fn show<T: Text, C: Text>(
    owner: Option<HWND>,
    text: T,
    caption: C,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    show_owned(owner, text.into_text(), caption.into_text(), style)
}

#[inline(never)]
unsafe fn show_owned(
    owner: Option<HWND>,
    text: String,
    caption: String,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    run(&message_state(build_spec(owner, text, caption, style)))
}

const VISION_BASE: i32 = 352;
const EDGES: [AiMaxLongEdge; 3] = [
    AiMaxLongEdge::Original,
    AiMaxLongEdge::Optimal1568,
    AiMaxLongEdge::Compact1092,
];
fn vision_state(owner: HWND, prefs: AiVisionPrefs, private: bool) -> State {
    let mut spec = build_spec(
        Some(owner),
        ui_text::text(if private {
            "ai-bundle-private-details"
        } else {
            "ai-bundle-details"
        })
        .into(),
        ui_text::text("ai-bundle-copy").into(),
        MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONINFORMATION,
    );
    spec.vision = Some(std::cell::Cell::new(prefs));
    message_state(spec)
}

/// The dialog owns a temporary copy. Neither accepting nor cancelling changes defaults.
pub(super) unsafe fn confirm_ai_bundle(
    owner: HWND,
    prefs: AiVisionPrefs,
    private: bool,
) -> Option<AiVisionPrefs> {
    let state = vision_state(owner, prefs, private);
    if run(&state) != IDOK {
        return None;
    }
    state.spec.vision.map(std::cell::Cell::into_inner)
}

fn message_state(spec: Spec) -> State {
    State {
        spec,
        font: std::cell::Cell::new(HFONT::default()),
        card_rc: std::cell::Cell::new(RECT::default()),
        text_rc: std::cell::Cell::new(RECT::default()),
        footer_top: std::cell::Cell::new(0),
        scrollable: std::cell::Cell::new(false),
    }
}

unsafe fn run(state: &State) -> MESSAGEBOX_RESULT {
    let cancel_id = state.spec.cancel_id;
    let template = layout::zero_child_template();
    let code = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        state.spec.owner,
        Some(proc),
        LPARAM(state as *const State as isize),
    );
    if code <= 0 {
        MESSAGEBOX_RESULT(if code == -1 { 0 } else { cancel_id })
    } else {
        MESSAGEBOX_RESULT(code as i32)
    }
}

pub(super) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
        let state = &*(lp.0 as *const State);
        if layout::populate(hwnd, state).is_err() {
            let _ = EndDialog(hwnd, state.spec.cancel_id as isize);
            return 1;
        }
        SendMessageW(
            hwnd,
            DM_SETDEFID,
            Some(WPARAM(state.spec.default_id as usize)),
            None,
        );
        if let Ok(target) = GetDlgItem(Some(hwnd), state.spec.default_id) {
            let _ = SetFocus(Some(target));
            return 0;
        }
        return 1;
    }
    let Some(state) = (GetWindowLongPtrW(hwnd, USER) as *const State).as_ref() else {
        return 0;
    };
    if msg == WM_NCDESTROY {
        let font = state.font.replace(HFONT::default());
        if !font.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
        SetWindowLongPtrW(hwnd, USER, 0);
        return 0;
    }
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        layout::paint(hwnd, HDC(wp.0 as *mut _), state);
        return 1;
    }
    if let Some(handled) = modal_shell::handle_chrome(hwnd, msg, wp, lp, &[], None) {
        return handled;
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let id = item.CtlID as i32;
        let style = if let Some(v) = state
            .spec
            .vision
            .as_ref()
            .filter(|_| (VISION_BASE..=VISION_BASE + 3).contains(&id))
        {
            match EDGES.get((id - VISION_BASE) as usize) {
                Some(edge) => Style::Segment {
                    active: *edge == v.get().max_long_edge,
                },
                None => Style::InlineSwitch {
                    on: v.get().trim_solid_margins,
                },
            }
        } else if id == state.spec.default_id {
            Style::Primary
        } else if state.spec.tone == Tone::Error && (id == IDYES.0 || id == IDOK.0) {
            Style::Danger
        } else {
            Style::Ghost
        };
        modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
        return 1;
    }
    if msg == WM_CLOSE {
        let _ = EndDialog(hwnd, state.spec.cancel_id as isize);
        return 1;
    }
    if msg == WM_COMMAND {
        let id = (wp.0 & 0xffff) as i32;
        let notify = (wp.0 >> 16) as u32;
        if notify == BN_CLICKED {
            if let Some(v) = state
                .spec
                .vision
                .as_ref()
                .filter(|_| (VISION_BASE..=VISION_BASE + 3).contains(&id))
            {
                let mut next = v.get();
                if let Some(edge) = EDGES.get((id - VISION_BASE) as usize) {
                    next.max_long_edge = *edge;
                } else {
                    next.trim_solid_margins = !next.trim_solid_margins;
                }
                v.set(next);
                for id in VISION_BASE..=VISION_BASE + 3 {
                    if let Ok(button) = GetDlgItem(Some(hwnd), id) {
                        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                            Some(button),
                            None,
                            false,
                        );
                    }
                }
                return 1;
            }
            if state.spec.buttons.iter().any(|b| b.id == id) {
                let _ = EndDialog(hwnd, id as isize);
                return 1;
            }
            if id == IDCANCEL.0 {
                let _ = EndDialog(hwnd, state.spec.cancel_id as isize);
                return 1;
            }
        }
    }
    0
}

#[cfg(test)]
#[path = "modal_message_tests.rs"]
mod tests;
