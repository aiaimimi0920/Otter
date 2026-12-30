//! The capture owner commits first. A mirror borrows the same pixel storage and
//! cannot publish a second history record, recycle the original or fail the pin.
use super::*;
use crate::desktop::capture_window_meta::Meta;

pub(in crate::desktop) enum Payload {
    Image(Image),
    Text(std::sync::Arc<str>),
}

impl From<Image> for Payload {
    fn from(value: Image) -> Self {
        Self::Image(value)
    }
}

impl Payload {
    pub(in crate::desktop) fn image(&self) -> Option<&Image> {
        match self {
            Self::Image(image) => Some(image),
            Self::Text(_) => None,
        }
    }
}

pub(super) fn clipboard(state: &State, payload: Payload, origin: POINT) {
    if !state.quick_access_prefs.get().collect_clipboard || state.force_redaction() {
        return;
    }
    if let Payload::Text(text) = &payload {
        if DOCK.with_borrow(|d| matches!(d.items.first().map(|i| &i.payload), Some(Payload::Text(last)) if text == last)) {
            return;
        }
    }
    match crate::desktop::document_state::new_unit_id() {
        Ok(unit) => insert(state, unit, payload, origin, None, None, true),
        Err(error) => eprintln!("native-qa-clipboard-identity: {error}"),
    }
}

pub(in crate::desktop) fn mirror_pin(state: &State) {
    if !state.quick_access_prefs.get().mirror_captures || state.force_redaction() {
        return;
    }
    let Some(origin) = state.capture_origin else {
        return;
    };
    let (image, meta, session) = {
        let Ok(canvas) = state.canvas.try_borrow() else {
            return;
        };
        let (Some(image), Some(source)) = (&canvas.image, canvas.capture_source()) else {
            return;
        };
        if source.is_long_capture() {
            return;
        }
        (
            image.clone(),
            source.naming.clone(),
            source.session_meta.clone(),
        )
    };
    insert(
        state,
        state.unit_id.clone(),
        image,
        origin,
        meta,
        session,
        true,
    );
}

pub(in crate::desktop) fn mirror_copy(state: &State, image: Image, origin: POINT) {
    if !state.quick_access_prefs.get().mirror_captures || state.force_redaction() {
        return;
    }
    // Copy-only doesn't create a pin or a history unit. Its shelf identity is ephemeral.
    match crate::desktop::document_state::new_unit_id() {
        Ok(unit) => insert(state, unit, image, origin, None, None, true),
        Err(error) => eprintln!("native-qa-mirror-identity: {error}"),
    }
}

pub(super) fn insert(
    state: &State,
    unit: UnitId,
    payload: impl Into<Payload>,
    origin: POINT,
    meta: Option<Meta>,
    session_meta: Option<serde_json::Value>,
    mirrored: bool,
) {
    let payload = payload.into();
    let admitted = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        let id = d.next_id;
        if mirrored {
            if let Some(old) = d.model.push_folded(id, now) {
                if old == id {
                    return false;
                }
                d.recycle_id(old);
            }
            d.pulse_until = Some(Instant::now() + std::time::Duration::from_millis(360));
        } else {
            for old in d.model.push(id, now) {
                d.recycle_id(old);
            }
        }
        d.policy = std::rc::Rc::downgrade(&state.shortcut_policy);
        d.protected = state.force_redaction();
        d.next_id = d.next_id.saturating_add(1);
        d.clear_card_hover();
        d.anchor = origin;
        // Folded mirrors have no thumbnail or QR work until first presentation.
        let thumb = payload.image().filter(|_| !mirrored).and_then(|image| {
            d.qr.enqueue(id, image.clone());
            build_thumbnail(image)
        });
        d.items.insert(
            0,
            QuickAccessItem {
                mirrored,
                preview_pending: mirrored && payload.image().is_some(),
                id,
                unit,
                payload,
                thumb,
                origin,
                meta,
                session_meta,
                qr_text: None,
                promoting: false,
                delivery: None,
                notice: None,
            },
        );
        true
    });
    if admitted {
        sync_windows();
        unsafe { wake_app() };
    }
}
