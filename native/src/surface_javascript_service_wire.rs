//! Private child service exchange: scripts provide only service/JSON, never execution permission or host identity.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;

pub const MAX_CALLS: usize = 32;
pub const MAX_JSON: usize = 64 * 1024;
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    pub id: u32,
    pub service: String,
    pub input: Value,
    pub timeout_ms: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub image_output: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub confirmation: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) canvases: Vec<super::canvas::CanvasFrame>,
}
otter_core::impl_json_object! {
    for Call (deny_unknown) {
        req "id" => id: u32,
        req "service" => service: String,
        req "input" => input: Value,
        req "timeoutMs" => timeout_ms: u32,
        def "imageOutput" => image_output: bool,
        def "confirmation" => confirmation: bool,
        def "images" => images: Vec<String>,
        def "canvases" => canvases: Vec<super::canvas::CanvasFrame>,
    }
}
impl Call {
    pub fn validate(&self) -> io::Result<()> {
        if self.id == 0
            || self.id > MAX_CALLS as u32
            || self.service.is_empty()
            || self.service.len() > 256
            || !self
                .service
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
            || self.timeout_ms == 0
            || self.timeout_ms > 60_000
            || self.images.len() > 4
            || self.images.iter().enumerate().any(|(i, id)| {
                !crate::surface_javascript_event::safe(id) || self.images[..i].contains(id)
            })
            || !self.images.is_empty() && !self.canvases.is_empty()
            || self.canvases.len() > 4
            || self.canvases.iter().enumerate().any(|(i, frame)| {
                !crate::surface_javascript_event::safe(&frame.id)
                    || self.canvases[..i].iter().any(|v| v.id == frame.id)
                    || !matches!(super::canvas::bytes([frame.width, frame.height]), Ok(v) if v > 0)
                    || frame.png.len() > super::canvas::MAX_PNG * 4 / 3 + 4
            })
            || self.canvases.iter().map(|v| v.png.len()).sum::<usize>() > super::canvas::MAX_ENCODED
            || crate::json_utf8::to_vec(&self.input)
                .map_err(|_| super::invalid())?
                .len()
                > MAX_JSON
        {
            return Err(super::invalid());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResultValue {
    Succeeded {
        output: Value,
    },
    Image {
        output: Value,
        image: super::images::Header,
        #[serde(skip)]
        png: Option<crate::pixels::Pixels>,
    },
    Failed {
        error: String,
    },
}
impl<'de> Deserialize<'de> for ResultValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ResultVisitor;
        impl<'de> serde::de::Visitor<'de> for ResultVisitor {
            type Value = ResultValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("tagged ResultValue")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use serde::de::Error as _;
                let mut status: Option<std::borrow::Cow<'de, str>> = None;
                let mut output: Option<Value> = None;
                let mut image: Option<super::images::Header> = None;
                let mut error: Option<String> = None;
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "status" => {
                            if status.replace(map.next_value()?).is_some() {
                                return Err(A::Error::duplicate_field("status"));
                            }
                        }
                        "output" => {
                            if output.replace(map.next_value::<Value>()?).is_some() {
                                return Err(A::Error::duplicate_field("output"));
                            }
                        }
                        "image" => {
                            if image.replace(map.next_value()?).is_some() {
                                return Err(A::Error::duplicate_field("image"));
                            }
                        }
                        "error" => {
                            if error.replace(map.next_value()?).is_some() {
                                return Err(A::Error::duplicate_field("error"));
                            }
                        }
                        other => {
                            return Err(A::Error::unknown_field(
                                other,
                                &["status", "output", "image", "error"],
                            ))
                        }
                    }
                }
                let status = status.ok_or_else(|| A::Error::missing_field("status"))?;
                match status.as_ref() {
                    "succeeded" => {
                        if image.is_some() {
                            return Err(A::Error::unknown_field("image", &["status", "output"]));
                        }
                        if error.is_some() {
                            return Err(A::Error::unknown_field("error", &["status", "output"]));
                        }
                        Ok(ResultValue::Succeeded {
                            output: output.ok_or_else(|| A::Error::missing_field("output"))?,
                        })
                    }
                    "image" => {
                        if error.is_some() {
                            return Err(A::Error::unknown_field(
                                "error",
                                &["status", "output", "image"],
                            ));
                        }
                        Ok(ResultValue::Image {
                            output: output.ok_or_else(|| A::Error::missing_field("output"))?,
                            image: image.ok_or_else(|| A::Error::missing_field("image"))?,
                            png: None,
                        })
                    }
                    "failed" => {
                        if output.is_some() {
                            return Err(A::Error::unknown_field("output", &["status", "error"]));
                        }
                        if image.is_some() {
                            return Err(A::Error::unknown_field("image", &["status", "error"]));
                        }
                        Ok(ResultValue::Failed {
                            error: error.ok_or_else(|| A::Error::missing_field("error"))?,
                        })
                    }
                    other => Err(A::Error::unknown_variant(
                        other,
                        &["succeeded", "image", "failed"],
                    )),
                }
            }
        }
        deserializer.deserialize_map(ResultVisitor)
    }
}
impl ResultValue {
    pub fn validate(&self) -> io::Result<()> {
        match self {
            Self::Succeeded { output } | Self::Image { output, .. } => {
                if crate::json_utf8::to_vec(output)
                    .map_err(|_| super::invalid())?
                    .len()
                    > MAX_JSON
                {
                    return Err(super::invalid());
                }
            }
            Self::Failed { error } => {
                if error.is_empty()
                    || error.len() > 128
                    || !error
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
                {
                    return Err(super::invalid());
                }
            }
        }
        if let Self::Image { image, png, .. } = self {
            super::images::validate(std::slice::from_ref(image))?;
            if image.bytes > super::canvas::MAX_PNG {
                return Err(super::invalid());
            }
            if png.as_ref().is_some_and(|p| p.len() != image.bytes) {
                return Err(super::invalid());
            }
        }
        Ok(())
    }
}
#[derive(Serialize)]
pub(crate) struct Reply {
    pub sequence: u64,
    pub id: u32,
    pub result: ResultValue,
}
otter_core::impl_json_object! {
    for Reply (deny_unknown) {
        req "sequence" => sequence: u64,
        req "id" => id: u32,
        req "result" => result: ResultValue,
    }
}
