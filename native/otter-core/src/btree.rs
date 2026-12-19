//! Small bounded `BTreeMap`, `BTreeSet`, and `serde_json::Map` builders and shared `-O3` inserters.
//! Avoids pulling per-`(K, V)` `driftsort` + `DedupSortedIter` + `bulk_build_from_sorted_iter` trees,
//! duplicate `-Oz` `BTreeMap::insert` / `BalancingContext` copies, and per-call-site key `to_owned()` unwind pads.
pub use serde_json as __serde_json;
use serde_json::{value::RawValue, Value};
use std::collections::{BTreeMap, BTreeSet};

#[inline]
pub fn map<K: Ord, V>(iter: impl IntoIterator<Item = (K, V)>) -> BTreeMap<K, V> {
    let mut out = BTreeMap::new();
    for (k, v) in iter {
        out.insert(k, v);
    }
    out
}

#[inline]
pub fn try_map<K: Ord, V, E>(
    iter: impl IntoIterator<Item = Result<(K, V), E>>,
) -> Result<BTreeMap<K, V>, E> {
    let mut out = BTreeMap::new();
    for item in iter {
        let (k, v) = item?;
        out.insert(k, v);
    }
    Ok(out)
}

#[inline]
pub fn set<T: Ord>(iter: impl IntoIterator<Item = T>) -> BTreeSet<T> {
    let mut out = BTreeSet::new();
    for v in iter {
        out.insert(v);
    }
    out
}

#[inline(never)]
pub fn json_insert(
    map: &mut serde_json::Map<String, Value>,
    key: String,
    value: Value,
) -> Option<Value> {
    map.insert(key, value)
}

#[inline(never)]
pub fn json_put(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    value: Value,
) -> Option<Value> {
    map.insert(key.to_owned(), value)
}

#[inline(never)]
pub fn raw_insert(
    map: &mut BTreeMap<String, Box<RawValue>>,
    key: String,
    value: Box<RawValue>,
) -> Option<Box<RawValue>> {
    map.insert(key, value)
}

#[inline(never)]
pub fn raw_put(
    map: &mut BTreeMap<String, Box<RawValue>>,
    key: &str,
    value: Box<RawValue>,
) -> Option<Box<RawValue>> {
    map.insert(key.to_owned(), value)
}

#[inline(never)]
pub fn put_json(map: &mut serde_json::Map<String, Value>, key: &str, value: Value) {
    map.insert(key.to_owned(), value);
}

#[inline(never)]
pub fn str_insert(
    map: &mut BTreeMap<String, String>,
    key: String,
    value: String,
) -> Option<String> {
    map.insert(key, value)
}

#[inline(never)]
pub fn put_str(map: &mut BTreeMap<String, String>, key: &str, value: String) {
    map.insert(key.to_owned(), value);
}

#[inline]
pub fn json_map(iter: impl IntoIterator<Item = (String, Value)>) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for (k, v) in iter {
        json_insert(&mut out, k, v);
    }
    out
}

/// Build a `serde_json::Map<String, Value>` via sequential `&str` key insertions without
/// constructing a stack `[(String, Value); N]` array or per-key `String`/`Option<Value>` unwind pads.
#[macro_export]
macro_rules! json_map_lit {
    () => { $crate::btree::__serde_json::Map::new() };
    ( $( $key:expr => $val:expr ),+ $(,)? ) => {{
        let mut __m = $crate::btree::__serde_json::Map::new();
        $(
            $crate::btree::put_json(
                &mut __m,
                $key,
                $crate::btree::__serde_json::Value::from($val),
            );
        )+
        __m
    }};
}

/// Build a `serde_json::Value::Object` via `json_map_lit!` without `serde_json::json!`'s
/// per-key `String` stack temporaries or `value::ser::Serializer` overhead.
#[macro_export]
macro_rules! json_obj_lit {
    () => { $crate::btree::__serde_json::Value::Object($crate::btree::__serde_json::Map::new()) };
    ( $( $key:expr => $val:expr ),+ $(,)? ) => {
        $crate::btree::__serde_json::Value::Object($crate::json_map_lit!( $( $key => $val ),+ ))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builders_match_from_iter_order_last_wins_and_short_circuit() {
        let pairs = vec![
            ("b".to_owned(), 1),
            ("a".to_owned(), 2),
            ("b".to_owned(), 3),
        ];
        let expected: BTreeMap<_, _> = pairs.clone().into_iter().collect();
        assert_eq!(map(pairs), expected);

        let items = ["z", "a", "m", "a"];
        let expected_set: BTreeSet<_> = items.into_iter().collect();
        assert_eq!(set(items), expected_set);

        let jpairs = vec![
            ("x".to_owned(), Value::from(1)),
            ("a".to_owned(), Value::from(2)),
            ("x".to_owned(), Value::from(9)),
        ];
        let expected_json: serde_json::Map<String, Value> = jpairs.clone().into_iter().collect();
        let mut built_json = json_map(jpairs);
        assert_eq!(built_json, expected_json);
        assert_eq!(
            json_insert(&mut built_json, "x".to_owned(), Value::from(11)),
            Some(Value::from(9))
        );
        assert_eq!(
            json_put(&mut built_json, "x", Value::from(13)),
            Some(Value::from(11))
        );

        let mut rmap = BTreeMap::new();
        assert!(raw_put(&mut rmap, "k", RawValue::from_string("1".into()).unwrap()).is_none());
        assert_eq!(
            raw_insert(
                &mut rmap,
                "k".into(),
                RawValue::from_string("2".into()).unwrap()
            )
            .unwrap()
            .get(),
            "1"
        );
        assert_eq!(rmap["k"].get(), "2");

        let mut smap = BTreeMap::new();
        assert!(str_insert(&mut smap, "a".into(), "1".into()).is_none());
        assert_eq!(
            str_insert(&mut smap, "a".into(), "2".into()).as_deref(),
            Some("1")
        );
        put_str(&mut smap, "b", "3".into());
        assert_eq!(smap["b"], "3");

        let obj = crate::json_obj_lit! {
            "id" => "node-1",
            "w" => 320,
            "ok" => true,
            "nested" => crate::json_obj_lit! { "x" => 10, "y" => 20 },
        };
        assert_eq!(
            obj,
            serde_json::json!({
                "id": "node-1",
                "w": 320,
                "ok": true,
                "nested": { "x": 10, "y": 20 }
            })
        );

        let mut visited = 0usize;
        let res: Result<BTreeMap<u32, u32>, &'static str> = try_map((0..4).map(|i| {
            visited += 1;
            if i == 2 {
                Err("boom")
            } else {
                Ok((i, i * 10))
            }
        }));
        assert_eq!(res, Err("boom"));
        assert_eq!(visited, 3);
    }
}
