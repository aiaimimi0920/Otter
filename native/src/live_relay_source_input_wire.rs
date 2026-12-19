//! Source accepts only existing window-message capability; precheck the entire batch before delivery, without remote text/focus/global input.
use super::input::Action;
use crate::{
    live_input::{Button, Event, MAX_SEQUENCE},
    live_relay_viewer_identity::{identifier, ControlEvent},
};
use serde::Deserialize;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Protocol,
    Authority,
    Input,
    Closed,
}
#[derive(Clone)]
pub(crate) struct State {
    revision: u64,
    initialized: bool,
    controller: Option<String>,
    input: u64,
    enabled: bool,
    closed: bool,
    suspended: bool,
}
struct Session {
    revision: u64,
    visibility: super::super::live_relay_control_owner::Visibility,
    viewers: Vec<String>,
    controller_device_id: Option<String>,
    reason: Option<String>,
}
otter_core::impl_json_object! {
    for Session (deny_unknown) {
        req "revision" => revision: u64,
        req "visibility" => visibility: super::super::live_relay_control_owner::Visibility,
        req "viewers" => viewers: Vec<String>,
        def "controllerDeviceId" => controller_device_id: Option<String>,
        def "reason" => reason: Option<String>,
    }
}
struct Input {
    input_sequence: u64,
    issued_at_ms: u64,
    source_device_id: String,
    kind: Kind,
}
otter_core::impl_json_object! {
    for Input (deny_unknown) {
        req "inputSequence" => input_sequence: u64,
        req "issuedAtMs" => issued_at_ms: u64,
        req "sourceDeviceId" => source_device_id: String,
        req "kind" => kind: Kind,
    }
}
enum Kind {
    MouseMove(Point),
    MouseButton(Mouse),
    Wheel(Wheel),
    Key(Key),
    Cancel,
}
impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        use std::borrow::Cow;
        struct RawKind<'a> {
            kind: Cow<'a, str>,
            data: Option<&'a serde_json::value::RawValue>,
        }
        otter_core::impl_json_object! {
            for RawKind<'a> (deny_unknown) {
                req "kind" => kind: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
                def "data" => data: Option<&'a serde_json::value::RawValue>,
            }
        }
        let rk = RawKind::deserialize(deserializer)?;
        let need_data = || {
            rk.data
                .ok_or_else(|| otter_core::json_obj::miss("data"))
                .map(|r| r.get())
        };
        match rk.kind.as_ref() {
            "mouse_move" => serde_json::from_str::<Point>(need_data()?)
                .map(Self::MouseMove)
                .map_err(D::Error::custom),
            "mouse_button" => serde_json::from_str::<Mouse>(need_data()?)
                .map(Self::MouseButton)
                .map_err(D::Error::custom),
            "wheel" => serde_json::from_str::<Wheel>(need_data()?)
                .map(Self::Wheel)
                .map_err(D::Error::custom),
            "key" => serde_json::from_str::<Key>(need_data()?)
                .map(Self::Key)
                .map_err(D::Error::custom),
            "cancel" if rk.data.is_none() => Ok(Self::Cancel),
            "cancel" => Err(otter_core::json_obj::unknown("data", &["kind"])),
            other => Err(otter_core::json_obj::unknown_variant(
                other,
                &["mouse_move", "mouse_button", "wheel", "key", "cancel"],
            )),
        }
    }
}
struct Point {
    x: f64,
    y: f64,
}
otter_core::impl_json_object! {
    for Point (deny_unknown) {
        req "x" => x: f64,
        req "y" => y: f64,
    }
}
struct Mouse {
    button: String,
    state: String,
    x: f64,
    y: f64,
    click_count: u8,
}
otter_core::impl_json_object! {
    for Mouse (deny_unknown) {
        req "button" => button: String,
        req "state" => state: String,
        req "x" => x: f64,
        req "y" => y: f64,
        req "clickCount" => click_count: u8,
    }
}
struct Wheel {
    delta_x: i32,
    delta_y: i32,
    x: f64,
    y: f64,
}
otter_core::impl_json_object! {
    for Wheel (deny_unknown) {
        req "deltaX" => delta_x: i32,
        req "deltaY" => delta_y: i32,
        req "x" => x: f64,
        req "y" => y: f64,
    }
}
struct Key {
    code: String,
    state: String,
    modifiers: u8,
}
otter_core::impl_json_object! {
    for Key (deny_unknown) {
        req "code" => code: String,
        req "state" => state: String,
        req "modifiers" => modifiers: u8,
    }
}
fn pressed(value: &str) -> Result<bool, Error> {
    match value {
        "pressed" => Ok(true),
        "released" => Ok(false),
        _ => Err(Error::Input),
    }
}
impl Kind {
    fn event(self) -> Result<Option<Event>, Error> {
        let event = match self {
            Self::Cancel => return Ok(None),
            Self::MouseMove(p) => Event::Move { point: [p.x, p.y] },
            Self::MouseButton(m) => {
                let button = match m.button.as_str() {
                    "left" => Button::Left,
                    "right" => Button::Right,
                    "middle" => Button::Middle,
                    _ => return Err(Error::Input),
                };
                if !(1..=2).contains(&m.click_count) {
                    return Err(Error::Input);
                }
                let down = pressed(&m.state)?;
                Event::Button {
                    point: [m.x, m.y],
                    button,
                    down,
                    double: down && m.click_count == 2,
                }
            }
            Self::Wheel(w) => {
                let (delta, horizontal) = match (w.delta_x, w.delta_y) {
                    (0, d) if d != 0 => (d, false),
                    (d, 0) if d != 0 => (d, true),
                    _ => return Err(Error::Input),
                };
                Event::Wheel {
                    point: [w.x, w.y],
                    delta,
                    horizontal,
                }
            }
            Self::Key(k) => {
                if k.modifiers != 0 {
                    return Err(Error::Input);
                }
                let code = k
                    .code
                    .strip_prefix("vk:")
                    .and_then(|n| n.parse().ok())
                    .ok_or(Error::Input)?;
                Event::Key {
                    code,
                    down: pressed(&k.state)?,
                }
            }
        };
        if !event.valid() {
            return Err(Error::Input);
        }
        Ok(Some(event))
    }
}
impl State {
    pub fn new(revision: u64) -> Self {
        Self {
            revision,
            initialized: false,
            controller: None,
            input: 0,
            enabled: false,
            closed: false,
            suspended: false,
        }
    }
    pub fn closed(&self) -> bool {
        self.closed
    }
    pub(super) fn discard_delivery(&mut self) {
        // This batch's actions were not delivered, so subsequent input must re-enable the bridge; preserve validated control history.
        self.enabled = false;
    }
    pub fn suspend(&mut self) {
        self.discard_delivery();
        self.suspended = true;
    }
    pub fn prepare(&self, events: &[ControlEvent]) -> Result<(Self, Vec<Action>), Error> {
        if events.len() > 256 {
            return Err(Error::Protocol);
        }
        let mut next = self.clone();
        let mut actions = Vec::new();
        for event in events {
            if next.closed {
                return Err(Error::Closed);
            }
            match event.kind() {
                "session_state" => {
                    let s: Session =
                        serde_json::from_str(event.payload()).map_err(|_| Error::Protocol)?;
                    if s.revision == 0
                        || s.revision < next.revision
                        || s.viewers.len() > 512
                        || s.viewers.iter().any(|v| !identifier(v))
                        || s.controller_device_id
                            .as_ref()
                            .is_some_and(|v| !identifier(v))
                        || s.reason.as_ref().is_some_and(|r| r.len() > 1024)
                    {
                        return Err(Error::Protocol);
                    }
                    if next.controller != s.controller_device_id {
                        if next.enabled {
                            actions.push(Action::Release);
                        }
                        next.enabled = false;
                        next.input = 0;
                        next.controller = s.controller_device_id;
                    }
                    next.closed =
                        s.visibility == crate::live_relay_control_owner::Visibility::Closed;
                    if next.controller.is_none() {
                        next.suspended = false;
                    }
                    if next.closed && next.enabled {
                        actions.push(Action::Release);
                        next.enabled = false;
                    }
                    next.revision = s.revision;
                    next.initialized = true;
                }
                "input_event" => {
                    if !next.initialized {
                        return Err(Error::Protocol);
                    }
                    let i: Input =
                        serde_json::from_str(event.payload()).map_err(|_| Error::Input)?;
                    if next.controller.as_deref() != Some(&i.source_device_id) {
                        return Err(Error::Authority);
                    }
                    if i.input_sequence <= next.input
                        || i.input_sequence > MAX_SEQUENCE
                        || i.issued_at_ms == 0
                        || i.issued_at_ms > MAX_SEQUENCE
                    {
                        return Err(Error::Input);
                    }
                    next.input = i.input_sequence;
                    let event = i.kind.event()?;
                    if next.suspended {
                        continue;
                    }
                    if let Some(event) = event {
                        if !next.enabled {
                            actions.push(Action::Enable);
                            next.enabled = true;
                        }
                        actions.push(Action::Input(event));
                    } else if next.enabled {
                        actions.push(Action::Release);
                        next.enabled = false;
                    }
                }
                _ => return Err(Error::Protocol),
            }
        }
        Ok((next, actions))
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "live_relay_source_input_wire_tests.rs"]
mod tests;
