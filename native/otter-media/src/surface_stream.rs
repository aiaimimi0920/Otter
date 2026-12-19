//! Device-filtered Surface message batches; bounded parsing does not mean the current attachment permits applying the messages.
use serde::{
    de::{Error as _, SeqAccess, Visitor},
    Deserializer,
};
use serde_json::value::RawValue;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const MAX_MESSAGES: usize = 512;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    Json,
    Protocol,
    Cursor,
}
#[derive(Debug)]
pub struct Batch {
    after: u64,
    next: u64,
    reset: bool,
    messages: Vec<Box<RawValue>>,
}
struct Wire {
    protocol_version: String,
    next: Option<u64>,
    reset: bool,
    messages: Vec<Box<RawValue>>,
}
otter_core::impl_json_object! {
    for Wire (allow_unknown) {
        req "protocolVersion" => protocol_version: String,
        def "next" => next: Option<u64>,
        req "reset" => reset: bool,
        def "messages" => messages: Vec<Box<RawValue>> [with messages],
    }
}
fn messages<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Box<RawValue>>, D::Error> {
    struct Bounded;
    impl<'de> Visitor<'de> for Bounded {
        type Value = Vec<Box<RawValue>>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("bounded Surface messages")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
            let mut result = Vec::new();
            while let Some(message) = sequence.next_element::<Box<RawValue>>()? {
                if result.len() >= MAX_MESSAGES || message.get().len() > MAX_MESSAGE_BYTES {
                    return Err(A::Error::custom("Surface message limit exceeded"));
                }
                result.push(message);
            }
            Ok(result)
        }
    }
    deserializer.deserialize_seq(Bounded)
}
impl Batch {
    pub fn parse(bytes: &[u8], after: u64) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(Error::Limit);
        }
        let wire: Wire = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Json)?;
        if wire.protocol_version != "loom.surface-stream.v1" {
            return Err(Error::Protocol);
        }
        let next = wire.next.unwrap_or(after);
        if next < after {
            return Err(Error::Cursor);
        }
        Ok(Self {
            after,
            next,
            reset: wire.reset,
            messages: wire.messages,
        })
    }
    pub fn next(&self) -> u64 {
        self.next
    }
    pub fn after(&self) -> u64 {
        self.after
    }
    pub fn reset(&self) -> bool {
        self.reset
    }
    pub fn messages(&self) -> &[Box<RawValue>] {
        &self.messages
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loom_surface_stream_v1_delivery_and_restart_contract() {
        use serde_json::{json, Value};
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../protocol/fixtures/surface-stream.v1.json"
        ))
        .unwrap();
        let after = fixture["after"].as_u64().unwrap();
        let delivery = &fixture["delivery"];
        let parse =
            |value: &Value, cursor| Batch::parse(&serde_json::to_vec(value).unwrap(), cursor);
        let verify = |batch: Batch| {
            assert_eq!((batch.after(), batch.next(), batch.reset()), (1, 3, false));
            assert_eq!(batch.messages().len(), 1);
            let event: Value = serde_json::from_str(batch.messages()[0].get()).unwrap();
            assert_eq!(
                event,
                json!({"method":"loom.surface.patch","params":{"deviceId":"device-a","revision":7}})
            );
        };
        verify(parse(delivery, after).unwrap());
        if let Ok(actual) = std::env::var("OTTER_JOINT_SURFACE_STREAM_V1") {
            verify(Batch::parse(actual.as_bytes(), after).unwrap());
            assert_eq!(serde_json::from_str::<Value>(&actual).unwrap(), *delivery);
        }
        for field in ["protocolVersion", "reset", "next", "messages"] {
            let mut changed = delivery.clone();
            changed.as_object_mut().unwrap().remove(field);
            let result = parse(&changed, after);
            match field {
                "next" => assert_eq!(result.unwrap().next(), after),
                "messages" => assert!(result.unwrap().messages().is_empty()),
                _ => assert_eq!(
                    result.unwrap_err(),
                    Error::Json,
                    "surface-stream.v1 missing {field}"
                ),
            }
        }
        let restart = &fixture["restart"];
        assert_eq!(parse(restart, 100).unwrap_err(), Error::Cursor);
        let fresh = parse(restart, 0).unwrap();
        assert!(fresh.reset() && fresh.messages().is_empty() && fresh.next() == 1);
        let mut full = delivery.clone();
        full["messages"] = Value::Array(vec![delivery["messages"][0].clone(); 512]);
        assert_eq!(parse(&full, after).unwrap().messages().len(), 512);
        full["messages"].as_array_mut().unwrap().push(json!({}));
        assert_eq!(parse(&full, after).unwrap_err(), Error::Json);
    }
    #[test]
    fn cursor_defaults_and_reset_are_preserved_without_applying_messages() {
        let batch = Batch::parse(br#"{"protocolVersion":"loom.surface-stream.v1","reset":true,"messages":[{"method":"future","params":{}}]}"#, 7).unwrap();
        assert_eq!(batch.next(), 7);
        assert!(batch.reset());
        assert_eq!(batch.messages().len(), 1);
        assert!(Batch::parse(
            br#"{"protocolVersion":"loom.surface-stream.v1","reset":false}"#,
            0
        )
        .unwrap()
        .messages()
        .is_empty());
    }
    #[test]
    fn protocol_cursor_and_required_reset_are_checked() {
        assert!(matches!(
            Batch::parse(br#"{"protocolVersion":"other","reset":false}"#, 0),
            Err(Error::Protocol)
        ));
        assert!(matches!(
            Batch::parse(
                br#"{"protocolVersion":"loom.surface-stream.v1","next":2,"reset":false}"#,
                3
            ),
            Err(Error::Cursor)
        ));
        for raw in [
            br#"{"protocolVersion":"loom.surface-stream.v1"}"#.as_slice(),
            br#"{"protocolVersion":"loom.surface-stream.v1","reset":"false"}"#,
            br#"{"protocolVersion":"loom.surface-stream.v1","reset":false,"messages":{}}"#,
        ] {
            assert!(matches!(Batch::parse(raw, 0), Err(Error::Json)));
        }
    }
    #[test]
    fn response_count_and_individual_message_budgets_are_enforced() {
        assert!(matches!(
            Batch::parse(&vec![b' '; MAX_BYTES + 1], 0),
            Err(Error::Limit)
        ));
        for messages in [
            vec![serde_json::json!({}); MAX_MESSAGES + 1],
            vec![serde_json::json!({"payload":"x".repeat(MAX_MESSAGE_BYTES)})],
        ] {
            let bytes = serde_json::to_vec(&serde_json::json!({"protocolVersion":"loom.surface-stream.v1","reset":false,"messages":messages})).unwrap();
            assert!(Batch::parse(&bytes, 0).is_err());
        }
    }
}
