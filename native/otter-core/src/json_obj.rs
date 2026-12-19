//! Map-only JSON object deserialization helpers and `impl_json_object!` macro.
//! Eliminates serde-derive's unused `visit_seq`/`invalid_length`/per-struct `__Field` machinery and
//! writes decoded fields directly in place into `MaybeUninit<Self>` with `noalias` `&mut MaybeUninit<T>`
//! slot projections and a single cold bitmask-driven drop guard.
pub use serde as __serde;

use serde::{
    de::{DeserializeSeed, IgnoredAny, MapAccess},
    Deserialize,
};
use std::{fmt, mem::MaybeUninit};

#[path = "json_obj_seeds.rs"]
mod seeds;
pub use seeds::*;

#[inline(never)]
pub fn expect_object(f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("JSON object")
}

#[cold]
#[inline(never)]
pub unsafe fn drop_ptr<T>(p: *mut T) {
    core::ptr::drop_in_place(p);
}

#[cold]
#[inline(never)]
pub fn dup<E: serde::de::Error>(name: &'static str) -> E {
    E::duplicate_field(name)
}

#[cold]
#[inline(never)]
pub fn miss<E: serde::de::Error>(name: &'static str) -> E {
    E::missing_field(name)
}

#[cold]
#[inline(never)]
pub fn unknown<E: serde::de::Error>(field: &str, expected: &'static [&'static str]) -> E {
    E::unknown_field(field, expected)
}

#[cold]
#[inline(never)]
pub fn unknown_variant<E: serde::de::Error>(variant: &str, expected: &'static [&'static str]) -> E {
    E::unknown_variant(variant, expected)
}

#[cold]
#[inline(never)]
pub fn missing_from_mask<E: serde::de::Error>(
    present: u64,
    required: u64,
    names: &'static [&'static str],
) -> E {
    let idx = (required & !present).trailing_zeros() as usize;
    E::missing_field(names.get(idx).copied().unwrap_or(""))
}

#[inline(never)]
pub fn skip_value<'de, A: MapAccess<'de>>(map: &mut A) -> Result<(), A::Error> {
    map.next_value::<IgnoredAny>().map(|_| ())
}

#[inline(never)]
pub fn read_uninit<'de, T: Deserialize<'de>, A: MapAccess<'de>>(
    map: &mut A,
    slot: &mut MaybeUninit<T>,
    present: &mut u64,
    idx: usize,
    name: &'static str,
) -> Result<(), A::Error> {
    let bit = 1u64 << idx;
    if (*present & bit) != 0 {
        return Err(dup(name));
    }
    let val = map.next_value()?;
    *present |= bit;
    slot.write(val);
    Ok(())
}

#[inline(never)]
pub fn read_uninit_seed<'de, S: DeserializeSeed<'de>, A: MapAccess<'de>>(
    map: &mut A,
    slot: &mut MaybeUninit<S::Value>,
    present: &mut u64,
    idx: usize,
    name: &'static str,
    seed: S,
) -> Result<(), A::Error> {
    let bit = 1u64 << idx;
    if (*present & bit) != 0 {
        return Err(dup(name));
    }
    let val = map.next_value_seed(seed)?;
    *present |= bit;
    slot.write(val);
    Ok(())
}

#[inline]
pub fn set_field<'de, T: Deserialize<'de>, A: MapAccess<'de>>(
    map: &mut A,
    slot: &mut Option<T>,
    present: &mut u64,
    idx: usize,
    name: &'static str,
) -> Result<(), A::Error> {
    let bit = 1u64 << idx;
    if (*present & bit) != 0 {
        return Err(dup(name));
    }
    *present |= bit;
    *slot = Some(map.next_value()?);
    Ok(())
}

#[inline]
pub fn set_seed<'de, S: DeserializeSeed<'de>, A: MapAccess<'de>>(
    map: &mut A,
    slot: &mut Option<S::Value>,
    present: &mut u64,
    idx: usize,
    name: &'static str,
    seed: S,
) -> Result<(), A::Error> {
    let bit = 1u64 << idx;
    if (*present & bit) != 0 {
        return Err(dup(name));
    }
    *present |= bit;
    *slot = Some(map.next_value_seed(seed)?);
    Ok(())
}

/// Checks single-pass tagged-enum field bitmask against allowed and required bits.
#[inline]
pub fn check_variant_mask<E: serde::de::Error>(
    seen: u64,
    allowed: u64,
    required: u64,
    all_names: &'static [&'static str],
    expected: &'static [&'static str],
) -> Result<(), E> {
    if (seen & !allowed) != 0 {
        return Err(extra_from_mask(seen, allowed, all_names, expected));
    }
    if (seen & required) != required {
        return Err(missing_from_mask(seen, required, all_names));
    }
    Ok(())
}

#[cold]
#[inline(never)]
fn extra_from_mask<E: serde::de::Error>(
    seen: u64,
    allowed: u64,
    all_names: &'static [&'static str],
    expected: &'static [&'static str],
) -> E {
    let idx = (seen & !allowed).trailing_zeros() as usize;
    let name = all_names.get(idx).copied().unwrap_or("");
    E::unknown_field(name, expected)
}

/// Generates a compact, zero-overhead map-only `serde::Deserialize` implementation for a named JSON object struct.
///
/// Field modes (up to 64 total fields including `skip` fields):
/// - `req "wireKey" => field: Type`: key must be present in JSON (accepts `null` if `Type` is `Option<_>`).
/// - `def "wireKey" => field: Type`: optional key; defaults to `Default::default()` (or `[default expr]`) when omitted.
/// - Optional modifiers inside `[...]`: `with path`, `seed expr`, `default expr`, `with path, default expr`, `seed expr, default expr`.
/// - Optional trailing `skip { f1, f2 }` initializes skipped non-wire fields to `Default::default()`.
///
/// A newly added field must be declared by the decoder (or explicitly skipped).
/// ```compile_fail
/// struct Pair { x: u8, y: u8 }
/// otter_core::impl_json_object! { for Pair (deny_unknown) { req "x" => x: u8 } }
/// ```
/// Field types must match the actual struct rather than just the wire declaration.
/// ```compile_fail
/// struct Count { n: i32 }
/// otter_core::impl_json_object! { for Count (deny_unknown) { req "n" => n: u32 } }
/// ```
#[macro_export]
macro_rules! impl_json_object {
    (
        for $name:ident $(< $lt:lifetime >)? ($mode:ident) {
            $( $kind:ident $key:literal => $field:ident : $ty:ty $( [$($opt:tt)*] )? ),* $(,)?
        }
        $( skip { $( $skip:ident ),* $(,)? } )?
    ) => {
        $crate::impl_json_object!(@impl [$($lt)?] [$($lt)?] $name $(<$lt>)? ($mode) {
            $( $kind $key => $field : $ty $( [$($opt)*] )?, )*
        } $( skip { $( $skip ),* } )?);
    };

    (
        @impl [$($lt:lifetime)?] $lt_tok:tt $name:ident $(< $lt2:lifetime >)? ($mode:ident) {
            $( $kind:ident $key:literal => $field:ident : $ty:ty $( [$($opt:tt)*] )?, )*
        }
        $( skip { $( $skip:ident ),* } )?
    ) => {
        impl<'de $(: $lt, $lt)?> $crate::json_obj::__serde::Deserialize<'de> for $name $(<$lt2>)? {
            fn deserialize<D: $crate::json_obj::__serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                struct __ObjVisitor $(<$lt>)? (::core::marker::PhantomData<fn() -> $name $(<$lt2>)?>);
                impl<'de $(: $lt, $lt)?> $crate::json_obj::__serde::de::Visitor<'de> for __ObjVisitor $(<$lt>)? {
                    type Value = $name $(<$lt2>)?;

                    fn expecting(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        $crate::json_obj::expect_object(f)
                    }

                    #[inline(never)]
                    fn visit_map<A: $crate::json_obj::__serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> ::core::result::Result<Self::Value, A::Error> {
                        #[allow(non_upper_case_globals, non_camel_case_types)]
                        mod __idx {
                            #[repr(usize)]
                            pub(super) enum E { $( $field, )* $( $( $skip, )* )? __End }
                            $( pub(super) const $field: usize = E::$field as usize; )*
                            $( $( pub(super) const $skip: usize = E::$skip as usize; )* )?
                            pub(super) const TOTAL: usize = E::__End as usize;
                        }
                        // Check the full, aligned field layout without ever referencing uninitialized memory.
                        // This closure is only type-checked; it is never invoked.
                        let _ = |value: &mut Self::Value| {
                            let $name { $( $field, )* $( $( $skip, )* )? } = value;
                            let _ = ($( $field, )* $( $( $skip, )* )?);
                        };
                        const ALL_KEYS: &[&str] = &[ $( $key ),* ];
                        const _: () = assert!(__idx::TOTAL <= 64);
                        const REQUIRED_MASK: u64 = 0u64 $( | $crate::impl_json_object!(@req_bit $kind __idx::$field) )*;
                        const DENY_UNKNOWN: bool = $crate::impl_json_object!(@deny_unknown $mode);
                        type __Val $(<$lt>)? = $name $(<$lt2>)?;
                        struct __Guard $(<$lt>)? {
                            present: u64,
                            out: ::core::mem::MaybeUninit<__Val $(<$lt2>)?>,
                        }
                        impl $(<$lt>)? __Guard $(<$lt>)? {
                            #[cold]
                            #[inline(never)]
                            unsafe fn drop_fields(&mut self) {
                                let p = self.present;
                                let base = self.out.as_mut_ptr();
                                $(
                                    if ::core::mem::needs_drop::<$ty>() && (p & (1u64 << __idx::$field)) != 0 {
                                        $crate::json_obj::drop_ptr(&raw mut (*base).$field);
                                    }
                                )*
                                $( $(
                                    if (p & (1u64 << __idx::$skip)) != 0 {
                                        $crate::json_obj::drop_ptr(&raw mut (*base).$skip);
                                    }
                                )* )?
                            }
                        }
                        impl $(<$lt>)? ::core::ops::Drop for __Guard $(<$lt>)? {
                            #[inline(always)]
                            fn drop(&mut self) {
                                if ::core::mem::needs_drop::<__Val $(<$lt2>)?>() && self.present != 0 {
                                    unsafe { self.drop_fields() };
                                }
                            }
                        }
                        let mut g = __Guard {
                            present: 0,
                            out: ::core::mem::MaybeUninit::uninit(),
                        };
                        let mut __hint = 0usize;
                        while let ::core::option::Option::Some(idx) =
                            $crate::json_obj::next_key_slice(&mut map, ALL_KEYS, DENY_UNKNOWN, &mut __hint)?
                        {
                            let base = g.out.as_mut_ptr();
                            match idx {
                                $(
                                    __idx::$field => {
                                        let slot = unsafe {
                                            let field_ptr: *mut $ty = &raw mut (*base).$field;
                                            &mut *field_ptr.cast::<::core::mem::MaybeUninit<$ty>>()
                                        };
                                        $crate::impl_json_object!(
                                            @read $lt_tok map, slot, g.present, __idx::$field, $key, $ty, [$($($opt)*)?]
                                        );
                                    }
                                )*
                                _ => $crate::json_obj::skip_value(&mut map)?,
                            }
                        }
                        if (g.present & REQUIRED_MASK) != REQUIRED_MASK {
                            return ::core::result::Result::Err($crate::json_obj::missing_from_mask(
                                g.present,
                                REQUIRED_MASK,
                                ALL_KEYS,
                            ));
                        }
                        $(
                            $crate::impl_json_object!(@fill $kind g, $field, $ty, __idx::$field, [$($($opt)*)?]);
                        )*
                        $( $(
                            {
                                let sv = ::core::default::Default::default();
                                unsafe { (&raw mut (*g.out.as_mut_ptr()).$skip).write(sv); }
                                g.present |= 1u64 << __idx::$skip;
                            }
                        )* )?
                        let g = ::core::mem::ManuallyDrop::new(g);
                        ::core::result::Result::Ok(unsafe { ::core::ptr::read(&g.out).assume_init() })
                    }
                }
                deserializer.deserialize_map(__ObjVisitor(::core::marker::PhantomData))
            }
        }
    };

    (@read [$($lt:lifetime)?] $map:ident, $slot:ident, $present:expr, $idx:expr, $key:literal, $ty:ty, []) => {
        $crate::json_obj::read_uninit(&mut $map, $slot, &mut $present, $idx, $key)?
    };
    (@read [$($lt:lifetime)?] $map:ident, $slot:ident, $present:expr, $idx:expr, $key:literal, $ty:ty, [default $d:expr]) => {
        $crate::json_obj::read_uninit(&mut $map, $slot, &mut $present, $idx, $key)?
    };
    (@read [$($lt:lifetime)?] $map:ident, $slot:ident, $present:expr, $idx:expr, $key:literal, $ty:ty, [seed $s:expr $(, default $d:expr)?]) => {
        $crate::json_obj::read_uninit_seed(&mut $map, $slot, &mut $present, $idx, $key, $s)?
    };
    (@read [] $map:ident, $slot:ident, $present:expr, $idx:expr, $key:literal, $ty:ty, [with $f:path $(, default $d:expr)?]) => {{
        struct __FnSeed;
        impl<'de> $crate::json_obj::__serde::de::DeserializeSeed<'de> for __FnSeed {
            type Value = $ty;
            fn deserialize<D: $crate::json_obj::__serde::Deserializer<'de>>(
                self,
                d: D,
            ) -> ::core::result::Result<$ty, D::Error> {
                $f(d)
            }
        }
        $crate::json_obj::read_uninit_seed(&mut $map, $slot, &mut $present, $idx, $key, __FnSeed)?
    }};
    (@read [$lt:lifetime] $map:ident, $slot:ident, $present:expr, $idx:expr, $key:literal, $ty:ty, [with $f:path $(, default $d:expr)?]) => {{
        struct __FnSeed<$lt>(::core::marker::PhantomData<&$lt ()>);
        impl<'de: $lt, $lt> $crate::json_obj::__serde::de::DeserializeSeed<'de> for __FnSeed<$lt> {
            type Value = $ty;
            fn deserialize<D: $crate::json_obj::__serde::Deserializer<'de>>(
                self,
                d: D,
            ) -> ::core::result::Result<$ty, D::Error> {
                $f(d)
            }
        }
        $crate::json_obj::read_uninit_seed(
            &mut $map,
            $slot,
            &mut $present,
            $idx,
            $key,
            __FnSeed(::core::marker::PhantomData),
        )?
    }};

    (@deny_unknown deny_unknown) => { true };
    (@deny_unknown allow_unknown) => { false };

    (@req_bit req $idx:expr) => { 1u64 << $idx };
    (@req_bit def $idx:expr) => { 0u64 };

    (@fill req $g:ident, $field:ident, $ty:ty, $idx:expr, [$($opt:tt)*]) => {};
    (@fill def $g:ident, $field:ident, $ty:ty, $idx:expr, []) => {
        if ($g.present & (1u64 << $idx)) == 0 {
            let v: $ty = ::core::default::Default::default();
            unsafe { (&raw mut (*$g.out.as_mut_ptr()).$field).write(v); }
            $g.present |= 1u64 << $idx;
        }
    };
    (@fill def $g:ident, $field:ident, $ty:ty, $idx:expr, [with $f:path]) => {
        if ($g.present & (1u64 << $idx)) == 0 {
            let v: $ty = ::core::default::Default::default();
            unsafe { (&raw mut (*$g.out.as_mut_ptr()).$field).write(v); }
            $g.present |= 1u64 << $idx;
        }
    };
    (@fill def $g:ident, $field:ident, $ty:ty, $idx:expr, [seed $s:expr]) => {
        if ($g.present & (1u64 << $idx)) == 0 {
            let v: $ty = ::core::default::Default::default();
            unsafe { (&raw mut (*$g.out.as_mut_ptr()).$field).write(v); }
            $g.present |= 1u64 << $idx;
        }
    };
    (@fill def $g:ident, $field:ident, $ty:ty, $idx:expr, [default $d:expr]) => {
        if ($g.present & (1u64 << $idx)) == 0 {
            let v: $ty = $d;
            unsafe { (&raw mut (*$g.out.as_mut_ptr()).$field).write(v); }
            $g.present |= 1u64 << $idx;
        }
    };
    (@fill def $g:ident, $field:ident, $ty:ty, $idx:expr, [with $f:path, default $d:expr]) => {
        if ($g.present & (1u64 << $idx)) == 0 {
            let v: $ty = $d;
            unsafe { (&raw mut (*$g.out.as_mut_ptr()).$field).write(v); }
            $g.present |= 1u64 << $idx;
        }
    };
    (@fill def $g:ident, $field:ident, $ty:ty, $idx:expr, [seed $s:expr, default $d:expr]) => {
        if ($g.present & (1u64 << $idx)) == 0 {
            let v: $ty = $d;
            unsafe { (&raw mut (*$g.out.as_mut_ptr()).$field).write(v); }
            $g.present |= 1u64 << $idx;
        }
    };
}

#[cfg(test)]
#[path = "json_obj_tests.rs"]
mod tests;
