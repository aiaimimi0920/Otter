//! One explicit device, one displayed pin. Never subscribe to clipboard changes
//! or copy received data until the user has reviewed its complete plaintext.
use super::{enabled, Selection};
use crate::{
    desktop::{
        canvas::Canvas, clipboard, device_authorization_ui as auth, display_snapshot, file_dialog,
        pin_egress_shortcuts, sensitive_review, State,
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

#[path = "device_projection_card_dialog.rs"]
mod dialog;
pub(in crate::desktop) const COPY: usize = 0x2367;

#[derive(Clone)]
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
#[derive(Clone)]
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
    if has_received_text(state) {
        AppendMenuW(menu, MF_STRING, COPY, &HSTRING::from(tr("app-card-copy")))?;
    }
    Ok(())
}
pub(in crate::desktop) fn has_received_text(state: &State) -> bool {
    text(state, true).is_some()
}
fn stale() -> Error {
    Error::new(E_ABORT, tr("app-card-changed"))
}
unsafe fn receive(hwnd: HWND, state: &State) -> Result<()> {
    let value = text(state, true).ok_or_else(stale)?;
    let sequence = GetClipboardSequenceNumber();
    let accepted = {
        let _guard = file_dialog::Guard::begin(&state.file_dialog).ok_or_else(stale)?;
        dialog::show(hwnd, &value)?
    };
    if !accepted {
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
    _point: POINT,
) -> Result<()> {
    if !state.lifetime.owns(hwnd) || !ready(state) {
        return Err(stale());
    }
    if id == COPY {
        return receive(hwnd, state);
    }
    Err(stale())
}

pub(in crate::desktop) unsafe fn authorize(hwnd: HWND, state: &State) -> Result<Option<Consent>> {
    if !state.lifetime.owns(hwnd) || !ready(state) {
        return Err(stale());
    }
    let consent = Consent {
        frame: Frame::capture(&state.canvas.borrow()).ok_or_else(stale)?,
        private: state.force_redaction(),
        text: text(state, false),
    };
    if consent.private && !sensitive_review::confirm(hwnd, state)? {
        return Ok(None);
    }
    if !state.lifetime.owns(hwnd) || !consent.matches(state) {
        return Err(stale());
    }
    Ok(Some(consent))
}
pub(in crate::desktop) unsafe fn queue_snapshot(
    hwnd: HWND,
    state: &State,
    id: &str,
    consent: &Consent,
) -> Result<()> {
    if !state.lifetime.owns(hwnd) || !consent.matches(state) {
        return Err(stale());
    }
    let directory = state
        .authorization
        .borrow()
        .targets
        .directory
        .clone()
        .ok_or_else(stale)?;
    let index = directory
        .targets()
        .iter()
        .position(|t| t.id() == id)
        .ok_or_else(stale)?;
    if !enabled(&state.authorization.borrow(), &state.unit_id, index) {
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
        auth::Request::SendSnapshot(Box::new(Transfer {
            target,
            consent: consent.clone(),
        })),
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
