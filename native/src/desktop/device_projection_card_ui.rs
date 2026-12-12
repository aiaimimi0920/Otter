//! One explicit device, one displayed pin. Never subscribe to clipboard changes
//! or copy received data until the user has reviewed its complete plaintext.
use super::{enabled, Selection, BASE, CANCEL};
use crate::{
    desktop::{
        canvas::Canvas, clipboard, device_authorization_ui as auth, display_snapshot, file_dialog,
        modal_message, pin_egress_shortcuts, sensitive_review, State,
    },
    projection_delivery::card::allowed,
    ui_text::text as tr,
};
use std::sync::{Arc, Weak};
use windows::{
    core::{Error, Result, HSTRING},
    Win32::{
        Foundation::*, System::DataExchange::GetClipboardSequenceNumber, UI::WindowsAndMessaging::*,
    },
};

pub(in crate::desktop) const SEND: usize = 0x2366;
pub(in crate::desktop) const COPY: usize = 0x2367;

struct Frame {
    stamp: display_snapshot::Stamp,
    base: Weak<crate::pixels::Storage>,
}
impl Frame {
    fn capture(canvas: &Canvas) -> Option<Self> {
        Some(Self {
            stamp: display_snapshot::Stamp::capture(canvas, None),
            base: canvas.image.as_ref()?.pixels.downgrade(),
        })
    }
    fn matches(&self, canvas: &Canvas) -> bool {
        self.stamp.matches(canvas, None)
            && canvas
                .image
                .as_ref()
                .is_some_and(|im| self.base.ptr_eq(&im.pixels.downgrade()))
    }
}

pub(in crate::desktop) struct Evidence {
    frame: Frame,
    received: Option<Arc<str>>,
}

// Local evidence is installed only by text_pin_builder. Restores, editable
// copies and other documents with a single text stroke do not qualify.
pub(in crate::desktop) fn remember(state: &State, canvas: &Canvas, received: Option<Arc<str>>) {
    *state.projection_card.borrow_mut() =
        Frame::capture(canvas).map(|frame| Box::new(Evidence { frame, received }));
}
fn ready(state: &State) -> bool {
    pin_egress_shortcuts::eligible(state)
        && !state.session_end.paused()
        && state.projection_edit.borrow().is_none()
        && state.canvas.borrow().translation.is_none()
        && state.canvas.borrow().editor.draft().is_none()
}
fn text(state: &State, incoming: bool) -> Option<Arc<str>> {
    if state.force_redaction() || !ready(state) {
        return None;
    }
    let evidence = state.projection_card.borrow();
    let evidence = evidence.as_ref()?;
    let canvas = state.canvas.borrow();
    if !evidence.frame.matches(&canvas) || evidence.received.is_some() != incoming {
        return None;
    }
    if incoming {
        return evidence.received.clone();
    }
    let strokes = canvas.editor.elements();
    if strokes.len() != 1 || strokes[0].tool != crate::editor::Tool::Text {
        return None;
    }
    let value = strokes[0].text.as_ref()?.content();
    allowed(value).then(|| Arc::from(value))
}

pub(in crate::desktop) struct Transfer {
    pub target: Selection,
    pub consent: Consent,
}
pub(in crate::desktop) struct Consent {
    frame: Frame,
    private: bool,
    pub text: Option<Arc<str>>,
}
impl Consent {
    pub(in crate::desktop) fn matches(&self, state: &State) -> bool {
        ready(state)
            && state.force_redaction() == self.private
            && self.frame.matches(&state.canvas.borrow())
            && self.text == text(state, false)
    }
}

pub(in crate::desktop) unsafe fn append(menu: HMENU, state: &State) -> Result<()> {
    if ready(state) {
        if text(state, true).is_some() {
            AppendMenuW(menu, MF_STRING, COPY, &HSTRING::from(tr("app-card-copy")))?;
        }
        let view = state.authorization.borrow();
        if !view.closed && view.origin.is_some() {
            AppendMenuW(menu, MF_STRING, SEND, &HSTRING::from(tr("app-card-send")))?;
        }
    }
    Ok(())
}
fn stale() -> Error {
    Error::new(E_ABORT, tr("app-card-changed"))
}
unsafe fn confirm(hwnd: HWND, state: &State, title: &'static str, message: String) -> Result<bool> {
    let _guard = file_dialog::Guard::begin(&state.file_dialog).ok_or_else(stale)?;
    Ok(modal_message::show(
        Some(hwnd),
        message,
        tr(title),
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
    ) == IDYES)
}
unsafe fn receive(hwnd: HWND, state: &State) -> Result<()> {
    let value = text(state, true).ok_or_else(stale)?;
    let sequence = GetClipboardSequenceNumber();
    let message = format!("{}\n\n{}", tr("app-card-copy-confirm"), value);
    if !confirm(hwnd, state, "app-card-copy", message)? {
        return Ok(());
    }
    let current = || {
        state.lifetime.owns(hwnd)
            && text(state, true).is_some_and(|current| Arc::ptr_eq(&value, &current))
    };
    // EmptyClipboard itself changes the sequence; only check it before clear.
    clipboard::copy_extension_text_guarded(
        hwnd,
        &value,
        || sequence == GetClipboardSequenceNumber() && current(),
        &current,
    )
}

pub(in crate::desktop) unsafe fn execute(
    hwnd: HWND,
    state: &State,
    id: usize,
    point: POINT,
) -> Result<()> {
    if !state.lifetime.owns(hwnd) || !ready(state) {
        return Err(stale());
    }
    if id == COPY {
        return receive(hwnd, state);
    }
    if id != SEND {
        return Err(stale());
    }
    let menu = auth::settings::Snapshot::capture(state);
    let consent = Consent {
        frame: Frame::capture(&state.canvas.borrow()).ok_or_else(stale)?,
        private: state.force_redaction(),
        text: text(state, false),
    };
    let mut items = auth::settings::items(auth::settings::Section::Devices, state)?;
    items.retain(|i| {
        i.command == auth::targets::REFRESH || (BASE..CANCEL).contains(&i.command) || i.command == 0
    });
    let chosen = {
        let _guard = file_dialog::Guard::begin(&state.file_dialog).ok_or_else(stale)?;
        crate::native_menu::cascade::track(hwnd, items, point)?
    };
    let Some(command) = chosen else { return Ok(()) };
    let current = || state.lifetime.owns(hwnd) && menu.same_inputs(state) && consent.matches(state);
    if !current() {
        return Err(stale());
    }
    if command == auth::targets::REFRESH {
        return auth::execute(hwnd, state, command);
    }
    let index = command
        .checked_sub(BASE)
        .filter(|_| command < CANCEL)
        .ok_or_else(stale)?;
    let directory = {
        let view = state.authorization.borrow();
        if !enabled(&view, &state.unit_id, index) {
            return Err(stale());
        }
        view.targets.directory.clone().ok_or_else(stale)?
    };
    if consent.private && !sensitive_review::confirm(hwnd, state)? {
        return Ok(());
    }
    if !current() {
        return Err(stale());
    }
    let target = &directory.targets()[index];
    let mut message = format!(
        "{}\n{}\n{}\n{}",
        tr("app-card-send-confirm"),
        directory.origin(),
        target.id(),
        target.name()
    );
    if let Some(value) = &consent.text {
        message.push_str(&format!("\n\n{}\n\n{}", tr("app-card-plaintext"), value));
    }
    if !confirm(hwnd, state, "app-card-send", message)? {
        return Ok(());
    }
    if !current() || !enabled(&state.authorization.borrow(), &state.unit_id, index) {
        return Err(stale());
    }
    let target = Selection {
        unit: state.unit_id.clone(),
        directory,
        index,
    };
    auth::queue(
        hwnd,
        state,
        auth::Request::SendSnapshot(Box::new(Transfer { target, consent })),
    )
}

// Inspect the same paste and copy evidence as the modal commands, without
// opening a dialog or touching the operator's clipboard in a joint fixture.
#[cfg(test)]
pub(in crate::desktop) fn joint_consent(state: &State) -> Consent {
    Consent {
        frame: Frame::capture(&state.canvas.borrow()).unwrap(),
        private: state.force_redaction(),
        text: text(state, false),
    }
}
#[cfg(test)]
pub(in crate::desktop) fn joint_copy_text(state: &State) -> Option<Arc<str>> {
    text(state, true)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "device_projection_card_tests.rs"]
mod tests;
