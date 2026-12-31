//! Routine feedback must not enter a nested message loop. Only decisions and
//! explicitly opened details use the keyboard-accessible, scrollable modal shell.
use crate::desktop::modal_shell::{self, controls::Style};
use crate::ui_text;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_ABORT, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HDC, HFONT, HGDIOBJ};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;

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
        use neuro_mini_ui::theme::{Feedback, Graphite};
        let theme = crate::desktop::strip_theme::current();
        match self {
            Self::Error => Feedback::Danger.ink(theme),
            Self::Warning if theme == Graphite::Light => 0x945700,
            Self::Warning => 0xF5C451,
            Self::Info => theme.colors().accent,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ButtonSpec {
    pub id: i32,
    pub label: &'static str,
}

pub(super) struct Spec {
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
        owner: valid_owner,
        caption,
        body: normalize_newlines(&text),
        tone: Tone::from_style(style),
        buttons,
        default_id,
        cancel_id,
    }
}

/// MB_OK reports status only; it never supplies an affirmative answer.
pub(in crate::desktop) unsafe fn show<T: Text, C: Text>(
    owner: Option<HWND>,
    text: T,
    caption: C,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    let spec = build_spec(owner, text.into_text(), caption.into_text(), style);
    if style.0 & 0xf == MB_OK.0 {
        if let Err(error) = notify(&spec) {
            eprintln!("native-message-notice: {}", error.code());
        }
        return MESSAGEBOX_RESULT(0);
    }
    run(&message_state(spec))
}

#[inline(never)]
pub(in crate::desktop) unsafe fn show_details<T: Text, C: Text>(
    owner: Option<HWND>,
    text: T,
    caption: C,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    let (text, caption) = (text.into_text(), caption.into_text());
    run(&message_state(build_spec(owner, text, caption, style)))
}

// One bounded stack per UI thread. The owner destroys its child notices; never
// hold a RefCell borrow while creating or dropping HWNDs (reentrant messages).
struct Feedback {
    owner: HWND,
    entries: Vec<neuro_mini_ui::Notice>,
    stack: std::rc::Rc<neuro_mini_ui::NoticeStack>,
}
thread_local! {
    static FEEDBACK: std::cell::RefCell<Option<Feedback>> = const { std::cell::RefCell::new(None) };
}
unsafe fn notify(spec: &Spec) -> windows::core::Result<()> {
    use super::silent_capture_toast as toast;
    let Some(owner) = spec
        .owner
        .filter(|&h| IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool())
    else {
        // Tray and background actions have no visible parent. Never displace a
        // staged capture or its actionable recovery button.
        if toast::TOAST
            .with_borrow(|t| t.staged.is_some() || !matches!(t.action, toast::Action::None))
        {
            return Err(E_ABORT.into());
        }
        return toast::show(
            spec.owner.unwrap_or_default(),
            Some(toast::cursor()),
            if spec.tone == Tone::Info {
                toast::Tone::Success
            } else {
                toast::Tone::Warning
            },
            spec.caption.clone(),
            spec.body.clone(),
            toast::Action::None,
            Some(5000),
        );
    };
    let mut feedback = match FEEDBACK.take() {
        Some(f) if f.owner == owner && f.stack.window().is_some() => f,
        _ => Feedback {
            owner,
            entries: Vec::new(),
            stack: crate::desktop::chrome_skin::notices(owner)?,
        },
    };
    feedback.entries.retain(|n| n.window().is_some());
    if feedback.entries.len() >= 4 {
        feedback.entries.remove(0);
    }
    let bounded = |s: &str, limit: usize| -> String {
        s.chars()
            .filter(|&c| c != '\0')
            .scan(0, |n, c| {
                *n += c.len_utf16();
                (*n <= limit).then_some(c)
            })
            .collect()
    };
    let notice = feedback.stack.push_feedback(
        match spec.tone {
            Tone::Info => neuro_mini_ui::NoticeKind::Info,
            Tone::Error => neuro_mini_ui::NoticeKind::Error,
            Tone::Warning => neuro_mini_ui::NoticeKind::Warning,
        },
        &bounded(&spec.caption, 128),
        &bounded(&spec.body, 2048),
    )?;
    feedback.entries.push(notice);
    drop(FEEDBACK.replace(Some(feedback)));
    Ok(())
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
        let style = if id == state.spec.default_id {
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

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "modal_message_tests.rs"]
mod tests;
