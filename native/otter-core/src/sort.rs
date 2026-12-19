//! Shared static primitive and key-tuple sorting helpers to eliminate per-callsite `core::slice::sort` bloat.
//! `u64s`, `u128s`, and `by_u64_str` use zero-overhead static comparisons (no indirect `dyn` calls);
//! `indices_by` + `apply_permutation` remain for ICU collator sorts where collation dominates comparison cost.
use std::cmp::Ordering;

/// Order-preserving bijection from IEEE-754 `f64` (`f64::total_cmp`) to unsigned `u64`.
#[inline]
pub fn f64_total_key(v: f64) -> u64 {
    let bits = v.to_bits();
    let mask = ((bits as i64 >> 63) as u64) | (1u64 << 63);
    bits ^ mask
}

/// Order-preserving bijection from signed `i32` to unsigned `u32`.
#[inline]
pub fn i32_key(v: i32) -> u32 {
    (v as u32) ^ 0x8000_0000
}

/// Inverse of [`i32_key`].
#[inline]
pub fn key_i32(key: u32) -> i32 {
    (key ^ 0x8000_0000) as i32
}

/// Packs `[i32; 4]` lexicographically into `u128` for shared integer sorting.
#[inline]
pub fn pack_bounds(rect: [i32; 4]) -> u128 {
    ((i32_key(rect[0]) as u128) << 96)
        | ((i32_key(rect[1]) as u128) << 64)
        | ((i32_key(rect[2]) as u128) << 32)
        | (i32_key(rect[3]) as u128)
}

/// Unpacks a value encoded by [`pack_bounds`].
#[inline]
pub fn unpack_bounds(key: u128) -> [i32; 4] {
    [
        key_i32((key >> 96) as u32),
        key_i32((key >> 64) as u32),
        key_i32((key >> 32) as u32),
        key_i32(key as u32),
    ]
}

#[inline(never)]
pub fn u32s(slice: &mut [u32]) {
    slice.sort_unstable();
}

#[inline(never)]
pub fn i32s(slice: &mut [i32]) {
    slice.sort_unstable();
}

#[inline(never)]
pub fn usizes(slice: &mut [usize]) {
    slice.sort_unstable();
}

#[inline(never)]
pub fn u64s(slice: &mut [u64]) {
    slice.sort_unstable();
}

#[inline(never)]
pub fn u128s(slice: &mut [u128]) {
    slice.sort_unstable();
}

/// Shared static sorter for `(numeric_key, str_key, original_index)` tuples with zero indirect dispatch.
#[inline(never)]
pub fn by_u64_str(keys: &mut [(u64, &str, usize)]) {
    keys.sort_unstable();
}

/// Sorts `[0..len)` by `cmp` using one shared `usize` unstable sort (intended for heavy collator comparators).
#[inline(never)]
pub fn indices_by(len: usize, cmp: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    order.sort_unstable_by(|&a, &b| cmp(a, b));
    order
}

/// Applies an index permutation (`new[i] = old[order[i]]`) in-place in O(N) swaps without cloning `T`.
pub fn apply_permutation<T>(slice: &mut [T], order: &mut [usize]) {
    assert_eq!(slice.len(), order.len());
    for i in 0..order.len() {
        if order[i] == i {
            continue;
        }
        let mut cur = i;
        loop {
            let next = order[cur];
            order[cur] = cur;
            if next == i {
                break;
            }
            assert!(next < order.len() && order[next] != next);
            slice.swap(cur, next);
            cur = next;
        }
    }
}

/// Unstably sorts `slice` via the shared `usize` index sorter (intended for heavy collator comparators).
pub fn by<T>(slice: &mut [T], cmp: &mut dyn FnMut(&T, &T) -> Ordering) {
    if slice.len() <= 1 {
        return;
    }
    let mut order = indices_by(slice.len(), &mut |a, b| cmp(&slice[a], &slice[b]));
    apply_permutation(slice, &mut order);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f64_total_key_matches_total_cmp_across_all_edge_classes() {
        let mut vals = [
            f64::from_bits(0xFFFF_FFFF_FFFF_FFFF),
            -f64::NAN,
            f64::NEG_INFINITY,
            f64::MIN,
            -1.0,
            -f64::MIN_POSITIVE,
            -f64::from_bits(1),
            -0.0,
            0.0,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            1.0,
            f64::MAX,
            f64::INFINITY,
            f64::NAN,
            f64::from_bits(0x7FFF_FFFF_FFFF_FFFF),
        ];
        vals.reverse();
        let mut by_total = vals;
        by_total.sort_by(f64::total_cmp);
        let mut by_key = vals;
        by_key.sort_by_key(|&v| f64_total_key(v));
        for (a, b) in by_total.iter().zip(by_key.iter()) {
            assert_eq!(a.to_bits(), b.to_bits());
        }
    }

    #[test]
    fn bounds_packing_roundtrips_and_matches_lexicographic_order() {
        let mut rects = [
            [i32::MAX, 0, 1, 2],
            [i32::MIN, i32::MAX, -1, 0],
            [0, -1, 10, 20],
            [0, 0, -5, 5],
            [-1, 100, 200, 300],
            [i32::MIN, i32::MIN, i32::MIN, i32::MIN],
        ];
        let mut expected = rects;
        expected.sort_unstable();
        let mut keys: Vec<u128> = rects.iter().map(|&r| pack_bounds(r)).collect();
        u128s(&mut keys);
        for (k, r) in keys.into_iter().zip(rects.iter_mut()) {
            *r = unpack_bounds(k);
        }
        assert_eq!(rects, expected);
    }

    #[test]
    fn by_u64_str_and_permutation_preserve_exact_order() {
        let mut items = vec![(2i32, "b"), (-1, "z"), (2, "a"), (2, "a"), (-1, "a")];
        let mut keys: Vec<(u64, &str, usize)> = items
            .iter()
            .enumerate()
            .map(|(i, &(n, s))| (i32_key(n) as u64, s, i))
            .collect();
        by_u64_str(&mut keys);
        let mut order: Vec<usize> = keys.into_iter().map(|(_, _, i)| i).collect();
        apply_permutation(&mut items, &mut order);
        assert_eq!(
            items,
            vec![(-1, "a"), (-1, "z"), (2, "a"), (2, "a"), (2, "b")]
        );
    }

    #[test]
    fn primitive_slice_sorters_match_std_order() {
        let mut a = [9u32, 0, u32::MAX, 4, 4, 1];
        u32s(&mut a);
        assert_eq!(a, [0, 1, 4, 4, 9, u32::MAX]);

        let mut b = [5i32, i32::MIN, 0, -3, i32::MAX, -3];
        i32s(&mut b);
        assert_eq!(b, [i32::MIN, -3, -3, 0, 5, i32::MAX]);

        let mut c = [8usize, 2, 0, usize::MAX, 2];
        usizes(&mut c);
        assert_eq!(c, [0, 2, 2, 8, usize::MAX]);
    }
}
