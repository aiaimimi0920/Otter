use super::*;
use serde::Deserializer;
use serde_json::{json, value::RawValue};
use std::borrow::Cow;

#[derive(Debug)]
struct Sample<'a> {
    id: String,
    nullable_req: Option<u64>,
    opt_flag: Option<bool>,
    tag: Cow<'a, str>,
    opt_tag: Option<Cow<'a, str>>,
    raw: Option<&'a RawValue>,
    count: u32,
    skipped: usize,
}

fn default_count() -> u32 {
    42
}

crate::impl_json_object! {
    for Sample<'a> (deny_unknown) {
        req "id" => id: String,
        req "nullableReq" => nullable_req: Option<u64>,
        def "optFlag" => opt_flag: Option<bool>,
        req "tag" => tag: Cow<'a, str> [seed BorrowCow::new()],
        def "optTag" => opt_tag: Option<Cow<'a, str>> [seed BorrowOptCow::new()],
        def "raw" => raw: Option<&'a RawValue>,
        def "count" => count: u32 [default default_count()],
    }
    skip { skipped }
}

#[derive(Debug, PartialEq)]
struct Loose {
    name: String,
    val: u32,
}

crate::impl_json_object! {
    for Loose (allow_unknown) {
        req "name" => name: String,
        def "val" => val: u32,
    }
}

#[test]
fn json_object_preserves_required_nullable_escaped_borrowed_and_duplicates() {
    let src =
        r#"{"\u0069d":"ok","nullableReq":null,"tag":"borrowed","optTag":"opt","raw":{"a":1}}"#;
    let v: Sample<'_> = serde_json::from_str(src).unwrap();
    assert_eq!(v.id, "ok");
    assert_eq!(v.nullable_req, None);
    assert_eq!(v.opt_flag, None);
    assert!(matches!(v.tag, Cow::Borrowed("borrowed")));
    assert!(matches!(v.opt_tag, Some(Cow::Borrowed("opt"))));
    assert_eq!(v.raw.unwrap().get(), r#"{"a":1}"#);
    assert_eq!(v.count, 42);
    assert_eq!(v.skipped, 0);

    let rev = r#"{"count":7,"raw":{"k":2},"optTag":"r","tag":"b2","optFlag":true,"nullableReq":9,"id":"rev"}"#;
    let vr: Sample<'_> = serde_json::from_str(rev).unwrap();
    assert_eq!(vr.id, "rev");
    assert_eq!(vr.nullable_req, Some(9));
    assert_eq!(vr.opt_flag, Some(true));
    assert_eq!(vr.count, 7);

    let err = serde_json::from_str::<Sample<'_>>(r#"{"id":"a","tag":"b"}"#).unwrap_err();
    assert!(err.to_string().contains("nullableReq"));

    let dup_err = serde_json::from_str::<Sample<'_>>(
        r#"{"id":"a","nullableReq":null,"tag":"b","optFlag":null,"optFlag":null}"#,
    )
    .unwrap_err();
    assert!(dup_err.to_string().contains("duplicate field `optFlag`"));

    assert!(serde_json::from_str::<Sample<'_>>(
        r#"{"id":"a","nullableReq":1,"tag":"b","extra":true}"#
    )
    .is_err());
    let loose: Loose = serde_json::from_str(r#"{"name":"x","unknown":[1,{"k":"v"}]}"#).unwrap();
    assert_eq!(
        loose,
        Loose {
            name: "x".into(),
            val: 0
        }
    );

    let from_val: Loose = serde_json::from_value(json!({"name": "y", "val": 9})).unwrap();
    assert_eq!(
        from_val,
        Loose {
            name: "y".into(),
            val: 9
        }
    );
    assert!(serde_json::from_str::<Loose>(r#"["y",9]"#).is_err());
}

#[test]
fn variant_mask_checks_missing_and_extra_fields() {
    const KEYS: &[&str] = &["type", "a", "b", "c"];
    const ALLOW_AB: &[&str] = &["type", "a", "b"];
    // present has type(0) + a(1) + b(2) -> allowed mask = 0b0111, req mask = 0b0011
    assert!(
        check_variant_mask::<serde_json::Error>(0b0111, 0b0111, 0b0011, KEYS, ALLOW_AB).is_ok()
    );
    // missing required a(1)
    let miss_err = check_variant_mask::<serde_json::Error>(0b0001, 0b0111, 0b0011, KEYS, ALLOW_AB)
        .unwrap_err();
    assert!(miss_err.to_string().contains("missing field `a`"));
    // extra forbidden c(3)
    let extra_err = check_variant_mask::<serde_json::Error>(0b1011, 0b0111, 0b0011, KEYS, ALLOW_AB)
        .unwrap_err();
    assert!(extra_err.to_string().contains("unknown field `c`"));
}

#[test]
fn json_object_uninit_guard_drops_exact_initialized_fields_on_errors_and_unwind() {
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static PANIC_DEFAULT: AtomicBool = AtomicBool::new(false);

    #[derive(Debug)]
    struct Tracked(String);
    impl Drop for Tracked {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }
    impl<'de> Deserialize<'de> for Tracked {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            let s = String::deserialize(d)?;
            LIVE.fetch_add(1, Ordering::SeqCst);
            Ok(Self(s))
        }
    }

    struct SkipGuard(Arc<AtomicUsize>);
    impl Default for SkipGuard {
        fn default() -> Self {
            let c = Arc::new(AtomicUsize::new(1));
            LIVE.fetch_add(1, Ordering::SeqCst);
            Self(c)
        }
    }
    impl Drop for SkipGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn default_tracked() -> Tracked {
        assert!(!PANIC_DEFAULT.load(Ordering::SeqCst), "boom in default");
        LIVE.fetch_add(1, Ordering::SeqCst);
        Tracked("def".into())
    }

    struct Guarded {
        first: Tracked,
        second: Tracked,
        optional: Tracked,
        skipped: SkipGuard,
    }
    crate::impl_json_object! {
        for Guarded (deny_unknown) {
            req "first" => first: Tracked,
            req "second" => second: Tracked,
            def "optional" => optional: Tracked [default default_tracked()],
        }
        skip { skipped }
    }

    LIVE.store(0, Ordering::SeqCst);
    {
        let ok: Guarded = serde_json::from_str(r#"{"first":"a","second":"b"}"#).unwrap();
        assert_eq!(
            (
                ok.first.0.as_str(),
                ok.second.0.as_str(),
                ok.optional.0.as_str()
            ),
            ("a", "b", "def")
        );
        assert_eq!(ok.skipped.0.load(Ordering::SeqCst), 1);
        assert_eq!(LIVE.load(Ordering::SeqCst), 4);
    }
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);

    // Partial decode + duplicate field error
    assert!(
        serde_json::from_str::<Guarded>(r#"{"first":"a","first":"dup","second":"b"}"#).is_err()
    );
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);

    // Partial decode + missing required field error
    assert!(serde_json::from_str::<Guarded>(r#"{"first":"a"}"#).is_err());
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);

    // Partial decode + mid-object value type error
    assert!(serde_json::from_str::<Guarded>(r#"{"first":"a","second":123}"#).is_err());
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);

    // Partial decode + panic unwind inside default initializer
    PANIC_DEFAULT.store(true, Ordering::SeqCst);
    let unwound = std::panic::catch_unwind(|| {
        let _ = serde_json::from_str::<Guarded>(r#"{"first":"a","second":"b"}"#);
    });
    PANIC_DEFAULT.store(false, Ordering::SeqCst);
    assert!(unwound.is_err());
    assert_eq!(LIVE.load(Ordering::SeqCst), 0);
}
