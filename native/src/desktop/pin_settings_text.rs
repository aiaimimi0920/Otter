//! Pin text actions prefer current cached results. Only explicit clicks on empty slots may start work.
use super::*;
use crate::desktop::{
    display_snapshot, extension_command_route::TRANSLATE, extension_commands, extension_document,
    local_ocr_job, pin_palette_source::Source,
};
use crate::sticker_extra_text::{self, Kind as TextKind};
use std::time::{Duration, Instant};
pub(in crate::desktop) const OCR: u16 = 109;
pub(in crate::desktop) const TRANSLATION: u16 = 110;
pub(in crate::desktop) const TIMER: usize = 0x6e12;
pub(super) struct Feedback {
    id: u16,
    copied: bool,
    until: Instant,
}

// Offline recognition publishes outside the attachment store. Include its generation in queued
// button credentials so a click on «copy» cannot turn into «recognize» or copy a newer result.
pub(super) struct Stamp {
    attachments: extension_document::Stamp,
    local: Option<u64>,
}
impl Stamp {
    pub(super) fn capture(state: &State) -> Self {
        Self {
            attachments: state.extension_document.borrow().stamp(),
            local: local_ocr_job::copy_generation(state),
        }
    }
    pub(super) fn matches(&self, state: &State) -> bool {
        self.attachments.matches(&state.extension_document.borrow())
            && self.local == local_ocr_job::copy_generation(state)
    }
}

fn attached(d: &extension_document::Owner, id: u16) -> Option<&str> {
    let kind = if id == TRANSLATION {
        TextKind::Translation
    } else {
        TextKind::Ocr
    };
    sticker_extra_text::text(kind, &d.store, d.revision(), &d.legacy_text)
}
fn has_text(state: &State, id: u16) -> bool {
    (id == OCR && local_ocr_job::copy_generation(state).is_some())
        || attached(&state.extension_document.borrow(), id).is_some()
}
fn can_start(state: &State, id: u16, availability: Option<Availability>) -> bool {
    !extension_commands::busy(state)
        && availability.is_some_and(Availability::extension_allowed)
        && match id {
            OCR => display_snapshot::static_pin_ready(state) && Source::display_available(state),
            TRANSLATION => extension_commands::command_available(state, TRANSLATE),
            _ => false,
        }
}
pub(super) fn available(state: &State, id: u16) -> bool {
    has_text(state, id)
        || can_start(
            state,
            id,
            Availability::capture(state).map(Availability::presentation),
        )
}
const COPIED: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 12l5 5L20 6"/></svg>"#;
const FAILED: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3 2 20h20L12 3ZM12 9v5m0 3v.1"/></svg>"#;
pub(super) fn fields(state: &State, feedback: Option<&Feedback>) -> Vec<Field> {
    [
        (
            OCR,
            "pin-copy-ocr",
            "pin-recognize-copy",
            include_str!("../../assets/edit-strip/SettingsCopyOcr.svg"),
        ),
        (
            TRANSLATION,
            "pin-copy-translation",
            "pin-run-translation",
            include_str!("../../assets/edit-strip/SettingsCopyTranslation.svg"),
        ),
    ]
    .into_iter()
    .map(|(id, copy, run, icon)| {
        let (label, svg) = match feedback.filter(|f| f.id == id) {
            Some(f) if f.copied => ("pin-text-copied", COPIED),
            Some(_) => ("pin-text-copy-failed", FAILED),
            None if has_text(state, id) => (copy, icon),
            None => (run, icon),
        };
        Field {
            id,
            label: crate::ui_text::text(label),
            icon: Some(neuro_mini_ui::Icon::svg(svg)),
            kind: Kind::Action {
                value: String::new(),
                active: false,
                width: 72,
            },
        }
    })
    .collect()
}
pub(super) unsafe fn clear(owner: HWND, session: &mut Session) {
    if session.text_feedback.take().is_some() {
        let _ = KillTimer(Some(owner), TIMER);
    }
}
pub(in crate::desktop) unsafe fn timer(owner: HWND, state: &State) {
    let mut s = state.pin_settings.borrow_mut();
    if s.text_feedback
        .as_ref()
        .is_some_and(|f| Instant::now() < f.until)
    {
        return; // An old WM_TIMER must not prematurely clear feedback from a new copy.
    }
    clear(owner, &mut s);
    let _ = KillTimer(Some(owner), TIMER);
    drop(s);
    refresh(state);
}
#[cfg(test)]
pub(in crate::desktop) fn set_feedback_deadline(state: &State, until: Instant) {
    state
        .pin_settings
        .borrow_mut()
        .text_feedback
        .as_mut()
        .unwrap()
        .until = until;
}
pub(super) unsafe fn copy(owner: HWND, state: &State, id: u16) -> Result<()> {
    if !has_text(state, id) {
        if can_start(state, id, Availability::capture(state)) {
            if id == OCR {
                if !local_ocr_job::start_copy(owner, state) {
                    return Err(Error::new(E_FAIL, crate::ui_text::text("toast-ocr-failed")));
                }
            } else {
                extension_commands::request_command(owner, state, TRANSLATE)?;
            }
        }
        return Ok(());
    }
    copy_with(owner, state, id, |text, current| {
        super::super::clipboard::copy_full_text_checked(owner, text, current)
    })
}
pub(in crate::desktop) unsafe fn copy_with(
    owner: HWND,
    state: &State,
    id: u16,
    publish: impl FnOnce(&str, &dyn Fn() -> bool) -> Result<()>,
) -> Result<()> {
    let stamp = Stamp::capture(state);
    let text = if id == OCR && stamp.local.is_some() {
        local_ocr_job::cached_full_text(state)
    } else {
        attached(&state.extension_document.borrow(), id).map(str::to_owned)
    };
    let Some(text) = text else { return Ok(()) };
    let context = state.pin_settings.borrow().context;
    let current = || {
        extension_document::observe(state);
        state.lifetime.owns(owner)
            && ready(state)
            && IsWindowVisible(state.tool_panel.get()).as_bool()
            && state.pin_settings.borrow().open
            && state.pin_settings.borrow().context == context
            && stamp.matches(state)
    };
    if !current() {
        return Ok(());
    }
    let result = publish(&text, &current);
    if !current() {
        return Ok(());
    }
    if let Err(e) = &result {
        eprintln!("native-pin-copy-text: {e}");
    }
    if SetTimer(Some(owner), TIMER, 1600, None) == 0 {
        return Err(Error::from_win32());
    }
    state.pin_settings.borrow_mut().text_feedback = Some(Feedback {
        id,
        copied: result.is_ok(),
        until: Instant::now() + Duration::from_millis(1600),
    });
    Ok(())
}
