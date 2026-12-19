//! Shared UTF-8 JSON byte-slice decoding and static bounded byte counting/encoding.
//! Eliminates duplicate `serde_json::read::SliceRead` and per-module `Write` monomorphizations
//! while keeping zero-copy `'a` borrows and static dispatch.
use serde::{de::Error as _, Deserialize, Serialize};
use std::{
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};

#[cold]
#[inline(never)]
fn utf8_error(err: std::str::Utf8Error) -> serde_json::Error {
    serde_json::Error::custom(err)
}

#[inline(never)]
pub fn validate_utf8(bytes: &[u8]) -> serde_json::Result<&str> {
    std::str::from_utf8(bytes).map_err(utf8_error)
}

/// Validate UTF-8 once over the contiguous slice and delegate to `serde_json::from_str`.
#[inline]
pub fn from_slice<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> serde_json::Result<T> {
    serde_json::from_str(validate_utf8(bytes)?)
}

/// Serialize JSON into a type-erased `io::Write` sink (e.g. streaming SHA-256 hashers)
/// without instantiating a separate `serde_json::Serializer<W>` tree per hasher type.
#[inline]
pub fn to_dyn_writer(mut writer: &mut dyn Write, value: &impl Serialize) -> serde_json::Result<()> {
    serde_json::to_writer(&mut writer, value)
}

/// Type-erased compact UTF-8 JSON value writer into a shared `Vec<u8>` buffer.
/// Avoids intermediate `serde_json::Value` / `BTreeMap` allocations and per-call-site
/// struct `Serialize` monomorphizations or `Drop` unwind pads when encoding JSON objects.
/// Custom field values use `Serialize`; raw byte writers are internal.
/// ```compile_fail
/// use otter_core::json_utf8::JsonField;
/// struct Direct;
/// impl JsonField for Direct {
///     fn write_json_field(&self, out: &mut Vec<u8>) -> serde_json::Result<()> {
///         out.extend_from_slice(b"42"); Ok(())
///     }
/// }
/// ```
pub trait JsonField: sealed::JsonField {
    fn write_json_field(&self, out: &mut Vec<u8>) -> serde_json::Result<()>;
}

// encode_obj_string relies on *every* writer emitting UTF-8, including nested objects.
mod sealed {
    pub trait JsonField {}
    impl<T: serde::Serialize + ?Sized> JsonField for T {}
    impl JsonField for super::NestedObj<'_> {}
}

impl<T: Serialize + ?Sized> JsonField for T {
    fn write_json_field(&self, out: &mut Vec<u8>) -> serde_json::Result<()> {
        serde_json::to_writer(&mut *out, self)
    }
}

pub struct NestedObj<'a>(pub &'a [(&'a str, &'a dyn JsonField)]);

impl JsonField for NestedObj<'_> {
    fn write_json_field(&self, out: &mut Vec<u8>) -> serde_json::Result<()> {
        write_obj_fields(out, self.0)
    }
}

#[macro_export]
macro_rules! json_nested_obj {
    ( $( $key:expr => $val:expr ),* $(,)? ) => {
        $crate::json_utf8::NestedObj(&[ $( ($key, &($val) as &dyn $crate::json_utf8::JsonField) ),* ])
    };
}

#[inline(never)]
pub fn encode_obj(fields: &[(&str, &dyn JsonField)]) -> serde_json::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    write_obj_fields(&mut out, fields)?;
    Ok(out)
}

#[inline(never)]
pub fn write_obj_fields(
    out: &mut Vec<u8>,
    fields: &[(&str, &dyn JsonField)],
) -> serde_json::Result<()> {
    out.push(b'{');
    for (i, (key, value)) in fields.iter().enumerate() {
        if i != 0 {
            out.push(b',');
        }
        serde_json::to_writer(&mut *out, key)?;
        out.push(b':');
        value.write_json_field(out)?;
    }
    out.push(b'}');
    Ok(())
}

#[inline(never)]
pub fn encode_obj_string(fields: &[(&str, &dyn JsonField)]) -> serde_json::Result<String> {
    let bytes = encode_obj(fields)?;
    // SAFETY: `write_obj_fields` and `serde_json::to_writer` emit only valid UTF-8 JSON bytes.
    Ok(unsafe { String::from_utf8_unchecked(bytes) })
}

#[inline(never)]
pub fn encode_obj_raw(
    fields: &[(&str, &dyn JsonField)],
) -> serde_json::Result<Box<serde_json::value::RawValue>> {
    serde_json::value::RawValue::from_string(encode_obj_string(fields)?)
}

#[macro_export]
macro_rules! json_vec_obj {
    ( $( $key:expr => $val:expr ),* $(,)? ) => {
        $crate::json_utf8::encode_obj(&[ $( ($key, &($val) as &dyn $crate::json_utf8::JsonField) ),* ])
    };
}

#[macro_export]
macro_rules! json_str_obj {
    ( $( $key:expr => $val:expr ),* $(,)? ) => {
        $crate::json_utf8::encode_obj_string(&[ $( ($key, &($val) as &dyn $crate::json_utf8::JsonField) ),* ])
    };
}

#[macro_export]
macro_rules! json_raw_obj {
    ( $( $key:expr => $val:expr ),* $(,)? ) => {
        $crate::json_utf8::encode_obj_raw(&[ $( ($key, &($val) as &dyn $crate::json_utf8::JsonField) ),* ])
    };
}

/// Shared `-O3` compact JSON byte-vector serializer; avoids inlining `Vec::with_capacity(128)`
/// and its `Vec<u8>` unwind pad at every `-Oz` host call site while deduplicating repeated `T`s.
#[inline(never)]
pub fn to_vec<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    serde_json::to_writer(&mut out, value)?;
    Ok(out)
}

/// Shared `-O3` compact JSON string serializer; delegates to `to_vec` without per-caller UTF-8/unwind glue.
#[inline(never)]
pub fn to_string<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<String> {
    let bytes = to_vec(value)?;
    // SAFETY: `serde_json::to_writer` emits only valid UTF-8 JSON bytes.
    Ok(unsafe { String::from_utf8_unchecked(bytes) })
}

/// Shared `-O3` pretty JSON byte-vector serializer.
#[inline(never)]
pub fn to_vec_pretty<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    serde_json::to_writer_pretty(&mut out, value)?;
    Ok(out)
}

/// Shared `-O3` pretty JSON string serializer.
#[inline(never)]
pub fn to_string_pretty<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<String> {
    let bytes = to_vec_pretty(value)?;
    // SAFETY: `serde_json::to_writer_pretty` emits only valid UTF-8 JSON bytes.
    Ok(unsafe { String::from_utf8_unchecked(bytes) })
}

/// Shared `-O3` boxed `RawValue` serializer.
#[inline(never)]
pub fn to_raw_value<T: Serialize + ?Sized>(
    value: &T,
) -> serde_json::Result<Box<serde_json::value::RawValue>> {
    serde_json::value::RawValue::from_string(to_string(value)?)
}

/// Extract `"kind"` from an internally-tagged JSON object without buffering into `serde::__private::de::Content`.
pub fn peek_kind_tag<'a>(
    raw: &'a serde_json::value::RawValue,
) -> serde_json::Result<std::borrow::Cow<'a, str>> {
    struct KindTag<'a> {
        kind: std::borrow::Cow<'a, str>,
    }
    crate::impl_json_object! {
        for KindTag<'a> (allow_unknown) {
            req "kind" => kind: std::borrow::Cow<'a, str> [seed crate::json_obj::BorrowCow::new()],
        }
    }
    Ok(serde_json::from_str::<KindTag<'a>>(raw.get())?.kind)
}

/// Shared static bounded (and optionally cancellable) JSON byte counter and `Vec<u8>` encoder.
pub struct JsonByteLimit<'a> {
    used: usize,
    limit: usize,
    out: Option<&'a mut Vec<u8>>,
    cancel: Option<&'a AtomicBool>,
}

impl<'a> JsonByteLimit<'a> {
    #[inline]
    pub fn count(limit: usize) -> Self {
        Self {
            used: 0,
            limit,
            out: None,
            cancel: None,
        }
    }

    #[inline]
    pub fn count_cancellable(limit: usize, cancel: &'a AtomicBool) -> Self {
        Self {
            used: 0,
            limit,
            out: None,
            cancel: Some(cancel),
        }
    }

    #[inline]
    pub fn vec(limit: usize, out: &'a mut Vec<u8>) -> Self {
        Self {
            used: out.len(),
            limit,
            out: Some(out),
            cancel: None,
        }
    }

    #[inline]
    pub fn vec_cancellable(limit: usize, out: &'a mut Vec<u8>, cancel: &'a AtomicBool) -> Self {
        Self {
            used: out.len(),
            limit,
            out: Some(out),
            cancel: Some(cancel),
        }
    }

    #[inline]
    pub fn used(&self) -> usize {
        self.used
    }

    #[inline]
    fn check_cancel(&self) -> io::Result<()> {
        if self.cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "json cancelled",
            ));
        }
        Ok(())
    }

    #[inline]
    pub fn charge_raw(&mut self, count: usize) -> io::Result<()> {
        self.check_cancel()?;
        self.used = self
            .used
            .checked_add(count)
            .filter(|&n| n <= self.limit)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "json byte limit exceeded")
            })?;
        Ok(())
    }

    #[inline]
    pub fn write_json(&mut self, value: &impl Serialize) -> serde_json::Result<()> {
        serde_json::to_writer(self, value)
    }
}

impl Write for JsonByteLimit<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.check_cancel()?;
        let next = self
            .used
            .checked_add(bytes.len())
            .filter(|&n| n <= self.limit)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "json byte limit exceeded")
            })?;
        if let Some(out) = self.out.as_deref_mut() {
            let needed = out.len() + bytes.len();
            if needed > out.capacity() {
                let target = needed
                    .max(out.capacity().saturating_mul(2))
                    .clamp(512.min(self.limit), self.limit);
                if target > out.len() {
                    out.try_reserve_exact(target - out.len())
                        .map_err(io::Error::other)?;
                }
            }
            out.extend_from_slice(bytes);
        }
        self.used = next;
        Ok(bytes.len())
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_json_borrows_slices_and_rejects_invalid_utf8() {
        let raw = br#"{"name":"otter","n":7}"#;
        #[derive(Debug, Deserialize, PartialEq)]
        struct Borrowed<'a> {
            name: &'a str,
            n: u32,
        }
        assert_eq!(
            from_slice::<Borrowed<'_>>(raw).unwrap(),
            Borrowed {
                name: "otter",
                n: 7
            }
        );
        assert!(from_slice::<serde_json::Value>(b"{\"a\":\"\xff\"}").is_err());
    }

    #[test]
    fn byte_limit_enforces_cap_cancellation_and_dyn_writer() {
        let val = serde_json::json!({"items": [1, 2, 3], "ok": true});
        let mut out = Vec::new();
        let mut enc = JsonByteLimit::vec(64, &mut out);
        enc.write_json(&val).unwrap();
        let mut cnt = JsonByteLimit::count(64);
        cnt.write_json(&val).unwrap();
        assert_eq!(cnt.used(), out.len());

        let mut dyn_out = Vec::new();
        to_dyn_writer(&mut dyn_out, &val).unwrap();
        assert_eq!(dyn_out, out);

        let mut tiny_out = Vec::new();
        let mut fail = JsonByteLimit::vec(8, &mut tiny_out);
        assert!(fail.write_json(&val).is_err());

        let stop = AtomicBool::new(true);
        let mut cancelled = JsonByteLimit::count_cancellable(64, &stop);
        assert!(cancelled.write_json(&val).is_err());

        let raw: &serde_json::value::RawValue =
            from_slice(br#"{"payload":[1,2],"kind":"mo\u0076e"}"#).unwrap();
        assert_eq!(peek_kind_tag(raw).unwrap(), "move");
        let dup: &serde_json::value::RawValue = from_slice(br#"{"kind":"a","kind":"b"}"#).unwrap();
        assert!(peek_kind_tag(dup).is_err());

        assert_eq!(to_vec(&val).unwrap(), serde_json::to_vec(&val).unwrap());
        assert_eq!(
            to_string(&val).unwrap(),
            serde_json::to_string(&val).unwrap()
        );
        assert_eq!(
            to_vec_pretty(&val).unwrap(),
            serde_json::to_vec_pretty(&val).unwrap()
        );
        assert_eq!(
            to_string_pretty(&val).unwrap(),
            serde_json::to_string_pretty(&val).unwrap()
        );
        assert_eq!(
            to_raw_value(&val).unwrap().get(),
            serde_json::value::to_raw_value(&val).unwrap().get()
        );
        let obj_bytes = crate::json_vec_obj! {
            "items" => [1, 2, 3],
            "ok" => true,
        }
        .unwrap();
        assert_eq!(obj_bytes, out);
        assert_eq!(
            crate::json_str_obj! { "items" => [1, 2, 3], "ok" => true }.unwrap(),
            String::from_utf8(out.clone()).unwrap()
        );
        assert_eq!(
            crate::json_raw_obj! { "items" => [1, 2, 3], "ok" => true }
                .unwrap()
                .get(),
            std::str::from_utf8(&out).unwrap()
        );
    }
}
