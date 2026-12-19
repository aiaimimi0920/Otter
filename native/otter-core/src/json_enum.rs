//! Compact JSON string-enum deserialization helper and `impl_json_enum!` macro.
//! Eliminates `serde_derive`'s per-enum `__Field` / `visit_u64` / `visit_bytes` / `EnumAccess` /
//! `UnitVariantAccess` machinery (~800 B per unit enum) by routing all unit string enums through
//! one shared non-generic `deserialize_str_enum` visitor.
use serde::{de::Visitor, Deserializer};
use std::fmt;

/// Shared non-generic `Deserializer::deserialize_str` helper for JSON string unit enums.
#[inline(never)]
pub fn deserialize_str_enum<'de, D: Deserializer<'de>>(
    deserializer: D,
    lookup: fn(&str) -> Option<usize>,
    variants: &'static [&'static str],
) -> Result<usize, D::Error> {
    struct StrEnumVisitor {
        lookup: fn(&str) -> Option<usize>,
        variants: &'static [&'static str],
    }

    impl<'de> Visitor<'de> for StrEnumVisitor {
        type Value = usize;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("variant string")
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<usize, E> {
            (self.lookup)(v).ok_or_else(|| crate::json_obj::unknown_variant(v, self.variants))
        }
    }

    deserializer.deserialize_str(StrEnumVisitor { lookup, variants })
}

/// Shared non-generic `Deserializer::deserialize_str` helper for canonical non-aliased string enums,
/// matching directly against `VARIANTS` without emitting a per-enum `fn lookup` or `.pdata`/`.xdata` entry.
#[inline(never)]
pub fn deserialize_str_enum_slice<'de, D: Deserializer<'de>>(
    deserializer: D,
    variants: &'static [&'static str],
) -> Result<usize, D::Error> {
    struct SliceEnumVisitor {
        variants: &'static [&'static str],
    }

    impl<'de> Visitor<'de> for SliceEnumVisitor {
        type Value = usize;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("variant string")
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<usize, E> {
            crate::json_obj::find_key(self.variants, v, 0)
                .ok_or_else(|| crate::json_obj::unknown_variant(v, self.variants))
        }
    }

    deserializer.deserialize_str(SliceEnumVisitor { variants })
}

/// Generates a compact string-only `serde::Deserialize` implementation for a unit-only JSON enum.
/// Supports multiple wire aliases per variant via `"canonical" | "alias" => Variant`.
#[macro_export]
macro_rules! impl_json_enum {
    (
        for $name:ident {
            $( $first:literal => $variant:ident ),* $(,)?
        }
    ) => {
        impl<'de> $crate::json_obj::__serde::Deserialize<'de> for $name {
            fn deserialize<D: $crate::json_obj::__serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                #[allow(non_upper_case_globals, non_camel_case_types)]
                mod __var {
                    #[repr(usize)]
                    pub(super) enum E { $( $variant, )* }
                    $( pub(super) const $variant: usize = E::$variant as usize; )*
                }
                const VARIANTS: &[&str] = &[ $( $first ),* ];
                match $crate::json_enum::deserialize_str_enum_slice(deserializer, VARIANTS)? {
                    $( __var::$variant => ::core::result::Result::Ok(Self::$variant), )*
                    _ => ::core::unreachable!(),
                }
            }
        }
    };
    (
        for $name:ident {
            $( $first:literal $( | $alias:literal )* => $variant:ident ),* $(,)?
        }
    ) => {
        impl<'de> $crate::json_obj::__serde::Deserialize<'de> for $name {
            fn deserialize<D: $crate::json_obj::__serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                #[allow(non_upper_case_globals, non_camel_case_types)]
                mod __var {
                    #[repr(usize)]
                    pub(super) enum E { $( $variant, )* }
                    $( pub(super) const $variant: usize = E::$variant as usize; )*
                }
                const VARIANTS: &[&str] = &[ $( $first ),* ];
                fn lookup(s: &str) -> ::core::option::Option<usize> {
                    match s {
                        $( $first $( | $alias )* => ::core::option::Option::Some(__var::$variant), )*
                        _ => ::core::option::Option::None,
                    }
                }
                match $crate::json_enum::deserialize_str_enum(deserializer, lookup, VARIANTS)? {
                    $( __var::$variant => ::core::result::Result::Ok(Self::$variant), )*
                    _ => ::core::unreachable!(),
                }
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SampleMode {
        Fast,
        Slow,
    }

    crate::impl_json_enum! {
        for SampleMode {
            "fast" | "quick" => Fast,
            "slow" => Slow,
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum PlainKind {
        Alpha,
        Beta,
        Gamma,
    }

    crate::impl_json_enum! {
        for PlainKind {
            "alpha" => Alpha,
            "beta" => Beta,
            "gamma" => Gamma,
        }
    }

    #[test]
    fn json_enum_handles_escaped_strings_aliases_values_and_errors() {
        assert_eq!(
            serde_json::from_str::<PlainKind>(r#""\u0062eta""#).unwrap(),
            PlainKind::Beta
        );
        assert_eq!(
            serde_json::from_value::<PlainKind>(json!("gamma")).unwrap(),
            PlainKind::Gamma
        );
        let plain_err = serde_json::from_str::<PlainKind>(r#""nope""#).unwrap_err();
        assert!(plain_err.to_string().contains("unknown variant `nope`"));
        assert_eq!(
            serde_json::from_str::<SampleMode>(r#""\u0066ast""#).unwrap(),
            SampleMode::Fast
        );
        assert_eq!(
            serde_json::from_str::<SampleMode>(r#""quick""#).unwrap(),
            SampleMode::Fast
        );
        assert_eq!(
            serde_json::from_value::<SampleMode>(json!("slow")).unwrap(),
            SampleMode::Slow
        );
        let err = serde_json::from_str::<SampleMode>(r#""bad""#).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("unknown variant `bad`"));
        assert!(msg.contains("fast"));
        assert!(msg.contains("slow"));
        assert!(serde_json::from_str::<SampleMode>("0").is_err());
    }
}
