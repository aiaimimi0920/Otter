//! Weak-keyed compressed PNG memo cache for unchanged session rasters during checkpoints and workspace saves.
use crate::{
    byte_budget::Lease,
    pixels::{Pixels, Storage},
};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
};
use windows::{
    core::{Error, Result},
    Win32::Foundation::{E_ABORT, E_OUTOFMEMORY},
};

/// Weak keys are pruned on cache access; idle entries do not hold decoded pixels or their leases.
const MAX_ENTRIES: usize = 32;
const MAX_CACHED_BYTES: usize = 32 * 1024 * 1024;

struct Entry {
    source: Weak<Storage>,
    size: (u32, u32),
    png: Arc<[u8]>,
}

static CACHE: OnceLock<Mutex<VecDeque<Entry>>> = OnceLock::new();

fn cache() -> &'static Mutex<VecDeque<Entry>> {
    CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_ENTRIES)))
}

#[inline(never)]
fn retain_live(guard: &mut VecDeque<Entry>, replace: Option<((u32, u32), &Weak<Storage>)>) {
    guard.retain(|entry| {
        entry.source.strong_count() > 0
            && !replace
                .is_some_and(|(size, key)| entry.size == size && Weak::ptr_eq(&entry.source, key))
    });
}

/// Drop cached PNGs whose source `Pixels` have no live owner; keep all live pin entries warm.
#[inline(never)]
pub(in crate::desktop) fn prune_dead() {
    if let Some(cache) = CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            retain_live(&mut guard, None);
        }
    }
}

/// Cache residency and an in-flight save have separate budgets. Keep the save
/// lease attached to its shared bytes even if the LRU evicts the entry first.
pub struct PngBytes(Owner);
enum Owner {
    Encoded(Pixels),
    Shared { png: Arc<[u8]>, _lease: Lease },
}

impl std::ops::Deref for PngBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &self.0 {
            Owner::Encoded(pixels) => pixels,
            Owner::Shared { png, .. } => png,
        }
    }
}

/// Immutable pixel identity plus dimensions lets position-only saves reuse the same PNG.
pub(super) fn encode_cached(
    size: (u32, u32),
    pixels: &Pixels,
    cancel: &AtomicBool,
) -> Result<PngBytes> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::new(E_ABORT, "Session image encoding cancelled"));
    }
    let key = pixels.downgrade();
    if let Ok(mut guard) = cache().lock() {
        retain_live(&mut guard, None);
        if let Some(pos) = guard
            .iter()
            .position(|entry| entry.size == size && Weak::ptr_eq(&entry.source, &key))
        {
            let lease = crate::pixels::reserve(guard[pos].png.len()).ok_or_else(|| {
                Error::new(E_OUTOFMEMORY, "Session PNG cache hit exceeded pixel budget")
            })?;
            let hit = guard.remove(pos).unwrap();
            let png = hit.png.clone();
            guard.push_back(hit);
            return Ok(PngBytes(Owner::Shared { png, _lease: lease }));
        }
    }
    let image = crate::desktop::image::Image {
        width: size.0,
        height: size.1,
        pixels: pixels.clone(),
    };
    let encoded = crate::desktop::export::png_checkpoint(&image, cancel)?;
    if cancel.load(Ordering::Acquire) {
        return Err(Error::new(E_ABORT, "Session image encoding cancelled"));
    }
    if encoded.len() <= MAX_CACHED_BYTES / 2 {
        let shared: Arc<[u8]> = Arc::from(&encoded[..]);
        if let Ok(mut guard) = cache().lock() {
            retain_live(&mut guard, Some((size, &key)));
            let mut total: usize = guard.iter().map(|entry| entry.png.len()).sum();
            while guard.len() >= MAX_ENTRIES || total + shared.len() > MAX_CACHED_BYTES {
                let Some(evicted) = guard.pop_front() else {
                    break;
                };
                total = total.saturating_sub(evicted.png.len());
            }
            if total + shared.len() <= MAX_CACHED_BYTES {
                guard.push_back(Entry {
                    source: key,
                    size,
                    png: shared,
                });
            }
        }
    }
    Ok(PngBytes(Owner::Encoded(encoded)))
}

#[test]
fn checkpoint_cache_shares_png_and_keeps_save_lease_after_eviction() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let source: Pixels = [5, 13, 127, 255].repeat(6).into();
    let cancel = AtomicBool::new(false);
    let encode = || encode_cached((3, 2), &source, &cancel);
    let first = encode().unwrap();
    let a = encode().unwrap();
    let b = encode().unwrap();
    assert_eq!(&*first, &*a);
    assert!(std::ptr::eq(&*a, &*b));
    cancel.store(true, Ordering::Release);
    assert_eq!(encode().err().unwrap().code(), E_ABORT);

    let key = source.downgrade();
    cache()
        .lock()
        .unwrap()
        .retain(|entry| !Weak::ptr_eq(&entry.source, &key));
    let Owner::Shared { png, _lease } = &a.0 else {
        panic!("cache miss")
    };
    assert_eq!(_lease.bytes(), first.len());
    let weak = Arc::downgrade(png);
    drop(a);
    assert_eq!(&*b, &*first);
    assert_eq!(weak.strong_count(), 1);
    drop(b);
    assert_eq!(weak.strong_count(), 0);
}

#[test]
fn prune_dead_releases_dropped_pin_pngs_while_retaining_live_entries() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let cancel = AtomicBool::new(false);
    let live_source: Pixels = [17, 99, 201, 255].repeat(6).into();
    let closed_source: Pixels = [240, 31, 88, 255].repeat(8).into();

    let _ = encode_cached((3, 2), &live_source, &cancel).unwrap();
    let live_hit = encode_cached((3, 2), &live_source, &cancel).unwrap();
    let Owner::Shared { png: live_png, .. } = &live_hit.0 else {
        panic!("expected shared cache hit for live source")
    };
    let live_weak = Arc::downgrade(live_png);
    drop(live_hit);

    let _ = encode_cached((4, 2), &closed_source, &cancel).unwrap();
    let closed_hit = encode_cached((4, 2), &closed_source, &cancel).unwrap();
    let Owner::Shared {
        png: closed_png, ..
    } = &closed_hit.0
    else {
        panic!("expected shared cache hit for closed source")
    };
    let closed_weak = Arc::downgrade(closed_png);
    drop(closed_hit);

    assert_eq!(live_weak.strong_count(), 1);
    assert_eq!(closed_weak.strong_count(), 1);

    drop(closed_source);
    assert_eq!(closed_weak.strong_count(), 1);
    prune_dead();
    assert_eq!(closed_weak.strong_count(), 0);
    assert_eq!(live_weak.strong_count(), 1);

    let again = encode_cached((3, 2), &live_source, &cancel).unwrap();
    let Owner::Shared { png: again_png, .. } = &again.0 else {
        panic!("expected live entry to remain warm after prune_dead")
    };
    assert!(std::ptr::eq(
        live_weak.upgrade().unwrap().as_ref(),
        again_png.as_ref()
    ));
    drop(again);
    drop(live_source);
    prune_dead();
    assert_eq!(live_weak.strong_count(), 0);
}
