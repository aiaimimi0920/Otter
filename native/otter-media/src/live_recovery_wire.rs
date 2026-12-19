//! Bounded protocol for the separate recovery process; structural validation is not transport authentication or window-identity verification.
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
// Private same-EXE parent/child protocol; typed recovery state is incompatible with old mixed snapshots, so reject mixed versions at handshake.
pub const SCHEMA: u8 = 2;
pub const MAX_FRAME_BYTES: usize = 4096;
pub const MAX_RECORDS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub hwnd: u64,
    pub process_id: u32,
    pub thread_id: u32,
    pub process_created: u64,
    pub restoration: Restoration,
}
otter_core::impl_json_object! {
    for Record (deny_unknown) {
        req "hwnd" => hwnd: u64,
        req "processId" => process_id: u32,
        req "threadId" => thread_id: u32,
        req "processCreated" => process_created: u64,
        req "restoration" => restoration: Restoration,
    }
}
/// Mutually exclusive recovery responsibilities: menu hierarchy has no permission or fabricated fallback values for restoring position/visibility/layered attributes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    content = "state",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Restoration {
    Window(WindowState),
    PopupLayer(PopupLayer),
}
impl<'de> Deserialize<'de> for Restoration {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RestorationVisitor;
        impl<'de> serde::de::Visitor<'de> for RestorationVisitor {
            type Value = Restoration;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("adjacently tagged Restoration")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use serde::de::Error as _;
                let mut kind: Option<bool> = None;
                let mut decoded: Option<Restoration> = None;
                let mut raw_state: Option<&'de serde_json::value::RawValue> = None;
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "kind" => {
                            if kind.is_some() {
                                return Err(A::Error::duplicate_field("kind"));
                            }
                            let tag = map.next_value::<std::borrow::Cow<'de, str>>()?;
                            kind = Some(match tag.as_ref() {
                                "window" => true,
                                "popupLayer" => false,
                                other => {
                                    return Err(A::Error::unknown_variant(
                                        other,
                                        &["window", "popupLayer"],
                                    ))
                                }
                            });
                        }
                        "state" => {
                            if decoded.is_some() || raw_state.is_some() {
                                return Err(A::Error::duplicate_field("state"));
                            }
                            match kind {
                                Some(true) => {
                                    decoded = Some(Restoration::Window(map.next_value()?));
                                }
                                Some(false) => {
                                    decoded = Some(Restoration::PopupLayer(map.next_value()?));
                                }
                                None => {
                                    raw_state = Some(map.next_value()?);
                                }
                            }
                        }
                        other => return Err(A::Error::unknown_field(other, &["kind", "state"])),
                    }
                }
                let is_window = kind.ok_or_else(|| A::Error::missing_field("kind"))?;
                if let Some(value) = decoded {
                    return Ok(value);
                }
                let raw = raw_state.ok_or_else(|| A::Error::missing_field("state"))?;
                if is_window {
                    serde_json::from_str(raw.get())
                        .map(Restoration::Window)
                        .map_err(A::Error::custom)
                } else {
                    serde_json::from_str(raw.get())
                        .map(Restoration::PopupLayer)
                        .map_err(A::Error::custom)
                }
            }
        }
        deserializer.deserialize_map(RestorationVisitor)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub rect: [i32; 4],
    pub placement_flags: u32,
    pub show_command: u32,
    pub min_position: [i32; 2],
    pub max_position: [i32; 2],
    pub normal_position: [i32; 4],
    pub extended_style: i64,
    pub layered: Option<Layered>,
    pub iconic: bool,
    pub visible: bool,
}
otter_core::impl_json_object! {
    for WindowState (deny_unknown) {
        req "rect" => rect: [i32; 4],
        req "placementFlags" => placement_flags: u32,
        req "showCommand" => show_command: u32,
        req "minPosition" => min_position: [i32; 2],
        req "maxPosition" => max_position: [i32; 2],
        req "normalPosition" => normal_position: [i32; 4],
        req "extendedStyle" => extended_style: i64,
        def "layered" => layered: Option<Layered>,
        req "iconic" => iconic: bool,
        req "visible" => visible: bool,
    }
}
/// Restore only the borrowed topmost bit; if the display instance differs, do not touch a reused window or restore position/visibility.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupLayer {
    pub owner: u64,
    pub root: u64,
    pub cookie: u64,
    pub epoch: u64,
    pub request: u64,
    pub instance: u64,
}
otter_core::impl_json_object! {
    for PopupLayer (deny_unknown) {
        req "owner" => owner: u64,
        req "root" => root: u64,
        req "cookie" => cookie: u64,
        req "epoch" => epoch: u64,
        req "request" => request: u64,
        req "instance" => instance: u64,
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Layered {
    pub color: u32,
    pub alpha: u8,
    pub flags: u32,
}
otter_core::impl_json_object! {
    for Layered (deny_unknown) {
        req "color" => color: u32,
        req "alpha" => alpha: u8,
        req "flags" => flags: u32,
    }
}

impl Record {
    pub fn validate(&self) -> io::Result<()> {
        if self.hwnd == 0
            || self.process_id == 0
            || self.thread_id == 0
            || self.process_created == 0
        {
            return Err(invalid("Invalid Live recovery identity"));
        }
        match &self.restoration {
            Restoration::Window(state) => state.validate(),
            Restoration::PopupLayer(layer) => {
                if [
                    layer.owner,
                    layer.root,
                    layer.cookie,
                    layer.epoch,
                    layer.request,
                    layer.instance,
                ]
                .contains(&0)
                {
                    return Err(invalid("Invalid Live popup layer identity"));
                }
                Ok(())
            }
        }
    }
}
impl WindowState {
    fn validate(&self) -> io::Result<()> {
        // WS_EX_LAYERED / LWA_* are protocol values; this module neither depends on Windows nor calls any window API.
        let layered = self.extended_style & 0x0008_0000 != 0;
        let rect_valid = |rect: [i32; 4]| {
            let width = i64::from(rect[2]) - i64::from(rect[0]);
            let height = i64::from(rect[3]) - i64::from(rect[1]);
            width > 0 && height > 0 && width <= i64::from(i32::MAX) && height <= i64::from(i32::MAX)
        };
        if !rect_valid(self.rect)
            || !rect_valid(self.normal_position)
            || self.show_command > 11
            || self.placement_flags & !7 != 0
            || layered != self.layered.is_some()
            || self
                .layered
                .as_ref()
                .is_some_and(|value| value.flags == 0 || value.flags & !3 != 0)
        {
            return Err(invalid("Invalid Live recovery record"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Register { id: u64, record: Record },
    Retire { id: u64 },
    Shutdown,
}
impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CmdVisitor;
        impl<'de> serde::de::Visitor<'de> for CmdVisitor {
            type Value = Command;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                otter_core::json_obj::expect_object(f)
            }
            #[inline(never)]
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use otter_core::json_obj as jo;
                const ALL: &[&str] = &["op", "id", "record"];
                fn lookup(k: &str) -> Option<usize> {
                    match k {
                        "op" => Some(0),
                        "id" => Some(1),
                        "record" => Some(2),
                        _ => None,
                    }
                }
                struct Slots {
                    op: Option<String>,
                    id: Option<u64>,
                    record: Option<Record>,
                }
                let mut slots = Slots {
                    op: None,
                    id: None,
                    record: None,
                };
                let mut seen = 0u64;
                while let Some(idx) = jo::next_key_idx(&mut map, lookup, Some(ALL))? {
                    match idx {
                        0 => jo::set_field(&mut map, &mut slots.op, &mut seen, 0, "op")?,
                        1 => jo::set_field(&mut map, &mut slots.id, &mut seen, 1, "id")?,
                        2 => jo::set_field(&mut map, &mut slots.record, &mut seen, 2, "record")?,
                        _ => unreachable!(),
                    }
                }
                let Some(op) = slots.op.as_deref() else {
                    return Err(jo::miss("op"));
                };
                match op {
                    "register" => {
                        jo::check_variant_mask(seen, 0b111, 0b111, ALL, ALL)?;
                        match slots {
                            Slots {
                                id: Some(id),
                                record: Some(record),
                                ..
                            } => Ok(Command::Register { id, record }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "retire" => {
                        jo::check_variant_mask(seen, 0b011, 0b011, ALL, &["op", "id"])?;
                        match slots {
                            Slots { id: Some(id), .. } => Ok(Command::Retire { id }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "shutdown" => {
                        jo::check_variant_mask(seen, 0b001, 0b001, ALL, &["op"])?;
                        Ok(Command::Shutdown)
                    }
                    other => Err(jo::unknown_variant(
                        other,
                        &["register", "retire", "shutdown"],
                    )),
                }
            }
        }
        deserializer.deserialize_map(CmdVisitor)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub schema: u8,
    pub session: [u8; 16],
    pub sequence: u64,
    pub command: Command,
}
otter_core::impl_json_object! {
    for Request (deny_unknown) {
        req "schema" => schema: u8,
        req "session" => session: [u8; 16],
        req "sequence" => sequence: u64,
        req "command" => command: Command,
    }
}
impl Request {
    pub fn validate(&self) -> io::Result<()> {
        if self.schema != SCHEMA || self.session == [0; 16] || self.sequence == 0 {
            return Err(invalid("Invalid Live recovery envelope"));
        }
        match &self.command {
            Command::Register { id, record } => {
                if *id == 0 {
                    return Err(invalid("Invalid Live recovery registration id"));
                }
                record.validate()
            }
            Command::Retire { id: 0 } => Err(invalid("Invalid Live recovery retirement id")),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Accepted,
    Rejected,
}
otter_core::impl_json_enum! {
    for Status { "accepted" => Accepted, "rejected" => Rejected }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ack {
    pub schema: u8,
    pub session: [u8; 16],
    pub sequence: u64,
    pub status: Status,
}
otter_core::impl_json_object! {
    for Ack (deny_unknown) {
        req "schema" => schema: u8,
        req "session" => session: [u8; 16],
        req "sequence" => sequence: u64,
        req "status" => status: Status,
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub fn read_payload(reader: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    // Only EOF before the first byte is normal completion; partial headers/bodies must remain truncation errors.
    match reader.read_exact(&mut header[..1]) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        result => result?,
    }
    reader.read_exact(&mut header[1..])?;
    let length = u32::from_le_bytes(header) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        return Err(invalid("Live recovery frame size exceeded"));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}
pub fn write_payload(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = otter_core::json_utf8::to_vec(value).map_err(io::Error::other)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err(invalid("Live recovery frame size exceeded"));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}
pub fn read_request(reader: &mut impl Read) -> io::Result<Option<Request>> {
    let Some(bytes) = read_payload(reader)? else {
        return Ok(None);
    };
    let value: Request = crate::json_utf8::from_slice(&bytes).map_err(io::Error::other)?;
    value.validate()?;
    Ok(Some(value))
}
pub fn write_request(writer: &mut impl Write, value: &Request) -> io::Result<()> {
    value.validate()?;
    write_payload(writer, value)
}
pub fn read_ack(reader: &mut impl Read, session: [u8; 16], sequence: u64) -> io::Result<Ack> {
    let bytes =
        read_payload(reader)?.ok_or_else(|| invalid("Missing Live recovery acknowledgement"))?;
    let value: Ack = crate::json_utf8::from_slice(&bytes).map_err(io::Error::other)?;
    if sequence == 0
        || session == [0; 16]
        || value.schema != SCHEMA
        || value.session != session
        || value.sequence != sequence
    {
        return Err(invalid("Mismatched Live recovery acknowledgement"));
    }
    Ok(value)
}
pub fn write_ack(writer: &mut impl Write, value: &Ack) -> io::Result<()> {
    if value.schema != SCHEMA || value.session == [0; 16] || value.sequence == 0 {
        return Err(invalid("Invalid Live recovery acknowledgement"));
    }
    write_payload(writer, value)
}

#[cfg(test)]
#[path = "live_recovery_wire_tests.rs"]
mod tests;
