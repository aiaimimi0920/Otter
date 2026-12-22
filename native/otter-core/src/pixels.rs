//! Shared pixels/budget leases share one Arc; cache/export clones cannot release budgets prematurely.
use crate::byte_budget::{Budget, Lease};
use std::{
    ops::Deref,
    sync::{Arc, LazyLock},
};

pub const DECODED_PIXEL_LIMIT: usize = 512 * 1024 * 1024;
static DECODED: LazyLock<Arc<Budget>> = LazyLock::new(|| Budget::new(DECODED_PIXEL_LIMIT));

pub fn reserve(bytes: usize) -> Option<Lease> {
    DECODED.reserve(bytes)
}

/// A sizing hint only; every allocation must still claim its own lease.
pub(crate) fn available() -> usize {
    DECODED_PIXEL_LIMIT - DECODED.used()
}

pub fn used() -> usize {
    DECODED.used()
}

#[derive(Debug)]
pub struct Storage {
    bytes: Vec<u8>,
    _lease: Lease,
    _owner_lease: Option<Lease>,
}
#[derive(Debug, Clone)]
pub struct Pixels(Arc<Storage>);
impl Pixels {
    pub fn from_reserved(bytes: Vec<u8>, lease: Lease) -> Self {
        Self::from_owner_reserved(bytes, lease, None)
    }
    /// Keep a narrower owner budget alive even if the buffer outlives that owner.
    pub fn from_owner_reserved(bytes: Vec<u8>, lease: Lease, owner: Option<Lease>) -> Self {
        assert!(
            bytes.capacity() <= lease.bytes()
                && owner
                    .as_ref()
                    .is_none_or(|lease| bytes.capacity() <= lease.bytes()),
            "pixel allocation exceeds reserved capacity"
        );
        Self(Arc::new(Storage {
            bytes,
            _lease: lease,
            _owner_lease: owner,
        }))
    }
    // Long-lived small previews must not retain working buffers with large unused capacities through sharing.
    pub fn is_compact(&self) -> bool {
        self.0.bytes.capacity() == self.0.bytes.len()
    }
    pub fn same_storage(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn downgrade(&self) -> std::sync::Weak<Storage> {
        Arc::downgrade(&self.0)
    }
    pub fn matches_weak(&self, weak: &std::sync::Weak<Storage>) -> bool {
        weak.upgrade().is_some_and(|arc| Arc::ptr_eq(&self.0, &arc))
    }
    /// Edit a worker-owned frame without a second lease or pixel allocation.
    pub fn as_mut_unique(&mut self) -> Option<&mut [u8]> {
        Arc::get_mut(&mut self.0).map(|storage| storage.bytes.as_mut_slice())
    }
}
impl Deref for Pixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0.bytes
    }
}
impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        // Short-circuit shared Arc<Storage> pointers in O(1) before comparing multi-megabyte pixel slices.
        self.same_storage(other) || **self == **other
    }
}
impl Eq for Pixels {}

#[cfg(any(test, feature = "test-support"))]
impl From<Vec<u8>> for Pixels {
    fn from(bytes: Vec<u8>) -> Self {
        let lease = reserve(bytes.capacity()).expect("test pixel budget");
        Self::from_reserved(bytes, lease)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clones_hold_one_lease_until_last_reference_is_dropped() {
        let budget = Budget::new(100);
        let data = vec![1; 80];
        let pixels = Pixels::from_reserved(data, budget.reserve(80).unwrap());
        let clone = pixels.clone();
        assert!(clone.same_storage(&pixels));
        assert_eq!(budget.used(), 80);
        drop(pixels);
        assert_eq!(budget.used(), 80);
        drop(clone);
        assert_eq!(budget.used(), 0);
    }
}
