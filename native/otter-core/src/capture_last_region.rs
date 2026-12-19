//! Volatile provenance of a successfully delivered ordinary region. No pixels or window titles.
use crate::capture_loupe_layout::Bounds;

#[derive(Clone, Debug)]
pub struct Last {
    rect: Bounds,
    topology: Vec<Bounds>,
}
fn clip(a: Bounds, b: Bounds) -> Option<Bounds> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}
pub fn covered(rect: Bounds, monitors: &[Bounds]) -> bool {
    if rect[0] >= rect[2] || rect[1] >= rect[3] || monitors.len() > 64 {
        return false;
    }
    let tiles: Vec<_> = monitors.iter().filter_map(|r| clip(rect, *r)).collect();
    let mut xs = vec![rect[0], rect[2]];
    for r in &tiles {
        xs.extend([r[0], r[2]]);
    }
    crate::sort::i32s(&mut xs);
    xs.dedup();
    xs.windows(2).all(|span| {
        let mut intervals: Vec<u64> = tiles
            .iter()
            .filter(|r| r[0] <= span[0] && r[2] >= span[1])
            .map(|r| {
                ((crate::sort::i32_key(r[1]) as u64) << 32) | (crate::sort::i32_key(r[3]) as u64)
            })
            .collect();
        crate::sort::u64s(&mut intervals);
        let mut end = rect[1];
        for key in intervals {
            let lo = crate::sort::key_i32((key >> 32) as u32);
            let hi = crate::sort::key_i32(key as u32);
            if lo > end {
                return false;
            }
            end = end.max(hi);
        }
        end >= rect[3]
    })
}
impl Last {
    pub fn rect(&self) -> Bounds {
        self.rect
    }
    pub fn topology(&self) -> &[Bounds] {
        &self.topology
    }
    pub fn new(rect: Bounds, mut topology: Vec<Bounds>) -> Option<Self> {
        if topology.is_empty()
            || topology.len() > 64
            || !topology.iter().any(|m| clip(rect, *m).is_some())
        {
            return None;
        }
        let mut keys: Vec<u128> = topology
            .iter()
            .map(|&r| crate::sort::pack_bounds(r))
            .collect();
        crate::sort::u128s(&mut keys);
        for (slot, key) in topology.iter_mut().zip(keys) {
            *slot = crate::sort::unpack_bounds(key);
        }
        Some(Self { rect, topology })
    }
    pub fn restore(&self, monitors: &[Bounds]) -> Option<Bounds> {
        if monitors.is_empty() || monitors.len() > 64 {
            return None;
        }
        if self.topology == monitors && covered(self.rect, monitors) {
            return Some(self.rect);
        }
        let pieces: Vec<_> = monitors
            .iter()
            .filter_map(|r| clip(self.rect, *r))
            .collect();
        let union = pieces.iter().copied().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })?;
        if covered(union, monitors) {
            return Some(union);
        }
        // A rectangular selection cannot represent a hole. Use the largest
        // contiguous clipped monitor rectangle rather than filling a missing display.
        pieces.into_iter().max_by_key(|r| {
            (
                (i64::from(r[2]) - i64::from(r[0])) as u64
                    * (i64::from(r[3]) - i64::from(r[1])) as u64,
                *r,
            )
        })
    }
}

pub const RECENT_LIMIT: usize = 12;

#[derive(Clone, Debug, Default)]
pub struct RecentRegions {
    items: Vec<Last>,
}
impl RecentRegions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn from_single(last: Option<Last>) -> Self {
        let mut ring = Self::default();
        if let Some(last) = last {
            ring.push(last);
        }
        ring
    }
    pub fn push(&mut self, last: Last) {
        self.items.retain(|old| old.rect != last.rect);
        self.items.insert(0, last);
        self.items.truncate(RECENT_LIMIT);
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn latest(&self) -> Option<&Last> {
        self.items.first()
    }
    pub fn valid_count(&self, monitors: &[Bounds]) -> usize {
        self.items
            .iter()
            .filter(|last| last.restore(monitors).is_some())
            .count()
    }
    pub fn cycle(&self, step: usize, monitors: &[Bounds]) -> Option<(Bounds, usize, usize)> {
        let valid: Vec<Bounds> = self
            .items
            .iter()
            .filter_map(|last| last.restore(monitors))
            .collect();
        if valid.is_empty() {
            return None;
        }
        let index = step % valid.len();
        Some((valid[index], index + 1, valid.len()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_contiguous_spans_but_never_a_hole_after_topology_change() {
        let left = [-100, 0, 0, 100];
        let right = [0, 0, 100, 100];
        let rect = [-80, 20, 80, 80];
        let last = Last::new(rect, vec![left, right]).unwrap();
        assert_eq!(last.restore(&[left, right]), Some(rect));
        assert_eq!(
            last.restore(&[[-60, 0, 10, 100], [10, 0, 70, 100]]),
            Some([-60, 20, 70, 80])
        );
        assert_eq!(last.restore(&[left]), Some([-80, 20, 0, 80]));
        assert_eq!(last.restore(&[[200, 10, 300, 150]]), None);
        assert!(!covered(rect, &[left, [0, 60, 100, 160]]));
        assert_eq!(
            last.restore(&[left, [0, 60, 100, 160]]),
            Some([-80, 20, 0, 80])
        );
    }
    #[test]
    fn recent_regions_deduplicates_promotes_and_clips_on_monitor_removal() {
        let primary = [0, 0, 100, 100];
        let secondary = [100, 0, 200, 100];
        let both = vec![primary, secondary];
        let a = [10, 10, 50, 50];
        let b = [120, 10, 180, 60]; // entirely on secondary
        let c = [60, 20, 140, 80]; // spans primary + secondary
        let mut ring = RecentRegions::default();
        for rect in [a, b, a, c] {
            ring.push(Last::new(rect, both.clone()).unwrap());
        }
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.cycle(0, &both), Some((c, 1, 3)));
        assert_eq!(ring.cycle(1, &both), Some((a, 2, 3)));
        assert_eq!(ring.cycle(2, &both), Some((b, 3, 3)));
        assert_eq!(ring.cycle(3, &both), Some((c, 1, 3)));
        // Unplugging secondary drops B completely and clips C to primary.
        let single = [primary];
        assert_eq!(ring.valid_count(&single), 2);
        assert_eq!(ring.cycle(0, &single), Some(([60, 20, 100, 80], 1, 2)));
        assert_eq!(ring.cycle(1, &single), Some((a, 2, 2)));
        assert_eq!(ring.cycle(2, &single), Some(([60, 20, 100, 80], 1, 2)));
        for i in 0..20 {
            ring.push(Last::new([i, 0, i + 10, 10], vec![primary]).unwrap());
        }
        assert_eq!(ring.len(), RECENT_LIMIT);
    }
}
