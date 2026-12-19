//! Shared `DeserializeSeed` adapters and rolling-cursor slice key lookup for `json_obj`.
//! Keeps key-matching and borrowed `Cow` visitors out of per-struct macro expansions so all
//! `impl_json_object!` types share one hot L1i loop without indirect `fn(&str)` calls.
use super::unknown;
use serde::{
    de::{DeserializeSeed, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use std::{borrow::Cow, fmt, marker::PhantomData};

/// Shared non-generic `DeserializeSeed` dispatching JSON object keys via `deserialize_identifier`
/// to an explicit lookup function (retained for manual hand-coded `MapAccess` callers).
pub struct KeyIndexSeed {
    pub lookup: fn(&str) -> Option<usize>,
    pub expected: Option<&'static [&'static str]>,
}

impl<'de> Visitor<'de> for KeyIndexSeed {
    type Value = usize;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("field identifier")
    }

    #[inline]
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<usize, E> {
        if let Some(idx) = (self.lookup)(v) {
            Ok(idx)
        } else if let Some(expected) = self.expected {
            Err(unknown(v, expected))
        } else {
            Ok(usize::MAX)
        }
    }
}

impl<'de> DeserializeSeed<'de> for KeyIndexSeed {
    type Value = usize;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<usize, D::Error> {
        deserializer.deserialize_identifier(self)
    }
}

#[inline(always)]
pub fn next_key_idx<'de, A: MapAccess<'de>>(
    map: &mut A,
    lookup: fn(&str) -> Option<usize>,
    expected: Option<&'static [&'static str]>,
) -> Result<Option<usize>, A::Error> {
    map.next_key_seed(KeyIndexSeed { lookup, expected })
}

#[inline(never)]
pub fn find_key(keys: &[&str], v: &str, hint: usize) -> Option<usize> {
    let split = hint.min(keys.len());
    for (off, &k) in keys[split..].iter().enumerate() {
        if k == v {
            return Some(split + off);
        }
    }
    for (i, &k) in keys[..split].iter().enumerate() {
        if k == v {
            return Some(i);
        }
    }
    None
}

/// Shared non-generic `DeserializeSeed` matching JSON object keys directly against `ALL_KEYS`
/// with a rolling cursor hint (`O(1)` single-check hit on canonical field order, zero per-struct
/// `fn lookup` codegen or indirect function-pointer calls).
pub struct SliceKeySeed<'a> {
    pub keys: &'static [&'static str],
    pub hint: &'a mut usize,
    pub deny_unknown: bool,
}

impl<'de> Visitor<'de> for SliceKeySeed<'_> {
    type Value = usize;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("field identifier")
    }

    #[inline]
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<usize, E> {
        if let Some(idx) = find_key(self.keys, v, *self.hint) {
            *self.hint = idx + 1;
            Ok(idx)
        } else if self.deny_unknown {
            Err(unknown(v, self.keys))
        } else {
            Ok(usize::MAX)
        }
    }
}

impl<'de> DeserializeSeed<'de> for SliceKeySeed<'_> {
    type Value = usize;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<usize, D::Error> {
        deserializer.deserialize_identifier(self)
    }
}

#[inline(always)]
pub fn next_key_slice<'de, A: MapAccess<'de>>(
    map: &mut A,
    keys: &'static [&'static str],
    deny_unknown: bool,
    hint: &mut usize,
) -> Result<Option<usize>, A::Error> {
    map.next_key_seed(SliceKeySeed {
        keys,
        hint,
        deny_unknown,
    })
}

/// Shared zero-alloc borrowed `Cow<'a, str>` seed (equivalent to `#[serde(borrow)]` on `Cow<'a, str>`).
pub struct BorrowCow<'a>(PhantomData<&'a ()>);

impl<'a> BorrowCow<'a> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

struct BorrowCowVisitor<'a>(PhantomData<&'a ()>);

impl<'de: 'a, 'a> Visitor<'de> for BorrowCowVisitor<'a> {
    type Value = Cow<'a, str>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string")
    }

    #[inline]
    fn visit_borrowed_str<E: serde::de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(Cow::Borrowed(v))
    }

    #[inline]
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Cow::Owned(v.to_owned()))
    }

    #[inline]
    fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(Cow::Owned(v))
    }
}

impl<'de: 'a, 'a> DeserializeSeed<'de> for BorrowCow<'a> {
    type Value = Cow<'a, str>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_str(BorrowCowVisitor(PhantomData))
    }
}

/// Shared zero-alloc borrowed `Option<Cow<'a, str>>` seed (equivalent to `#[serde(borrow)]` on `Option<Cow<'a, str>>`).
pub struct BorrowOptCow<'a>(PhantomData<&'a ()>);

impl<'a> BorrowOptCow<'a> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<'de: 'a, 'a> DeserializeSeed<'de> for BorrowOptCow<'a> {
    type Value = Option<Cow<'a, str>>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct OptVisitor<'a>(PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for OptVisitor<'a> {
            type Value = Option<Cow<'a, str>>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional string")
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                d.deserialize_str(BorrowCowVisitor(PhantomData)).map(Some)
            }
        }
        deserializer.deserialize_option(OptVisitor(PhantomData))
    }
}

/// Shared seed for `#[serde(default, deserialize_with = "...")]` fields that reject `null` (wraps `T::deserialize` in `Some`).
pub struct SomeValue<T>(PhantomData<fn() -> T>);

impl<T> SomeValue<T> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<'de, T: Deserialize<'de>> DeserializeSeed<'de> for SomeValue<T> {
    type Value = Option<T>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        T::deserialize(deserializer).map(Some)
    }
}
