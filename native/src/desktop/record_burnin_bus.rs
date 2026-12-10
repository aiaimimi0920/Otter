//! Burn-in admission flags and bounded per-recording visual state.
use super::*;
use otter_core::record_burnin_model::{BurninSnapshot, BurninState};
use std::sync::Mutex;

pub(in crate::desktop::record_entry) struct BurninBus {
    pub(in crate::desktop::record_entry) state: Mutex<BurninState>,
    pub(in crate::desktop::record_entry) ripples_enabled: AtomicBool,
    pub(in crate::desktop::record_entry) keycast_enabled: AtomicBool,
    pub(in crate::desktop::record_entry) paused: AtomicBool,
    rect: Mutex<RECT>,
    pub(in crate::desktop::record_entry) window_relative: AtomicBool,
    pub(in crate::desktop::record_entry) follow_hotkey: AtomicBool,
    excluded_hwnds: Mutex<[isize; 8]>,
}

impl Default for BurninBus {
    fn default() -> Self {
        Self {
            state: Mutex::new(BurninState::default()),
            ripples_enabled: AtomicBool::new(true),
            keycast_enabled: AtomicBool::new(true),
            paused: AtomicBool::new(false),
            rect: Mutex::new(RECT::default()),
            window_relative: AtomicBool::new(false),
            follow_hotkey: AtomicBool::new(false),
            excluded_hwnds: Mutex::new([0; 8]),
        }
    }
}

impl BurninBus {
    pub(in crate::desktop::record_entry) fn set_rect(&self, r: RECT) {
        if let Ok(mut rect) = self.rect.lock() {
            *rect = r;
        }
    }

    pub(in crate::desktop::record_entry) fn set_excluded(&self, hwnds: [isize; 8]) {
        if let Ok(mut ex) = self.excluded_hwnds.lock() {
            *ex = hwnds;
        }
    }

    pub(in crate::desktop::record_entry) fn clear(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.clear();
        }
    }

    pub(in crate::desktop::record_entry) fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
        self.clear();
    }

    pub(in crate::desktop::record_entry) fn toggle(&self, ripple: bool) {
        let flag = if ripple {
            &self.ripples_enabled
        } else {
            &self.keycast_enabled
        };
        if flag.fetch_xor(true, Ordering::AcqRel) {
            if let Ok(mut state) = self.state.lock() {
                if ripple {
                    state.clear_ripples()
                } else {
                    state.clear_keycap()
                }
            }
        }
    }

    pub(in crate::desktop::record_entry) fn snapshot_at(
        &self,
        now_ms: u64,
        origin: [i32; 2],
        dpi_scale: f32,
    ) -> BurninSnapshot {
        let (r, k) = (
            self.ripples_enabled.load(Ordering::Acquire),
            self.keycast_enabled.load(Ordering::Acquire),
        );
        self.state.lock().map_or_else(
            |_| BurninSnapshot::default(),
            |mut st| {
                st.snapshot_at(
                    now_ms,
                    [origin[0] as f32, origin[1] as f32],
                    dpi_scale,
                    r,
                    k,
                )
            },
        )
    }

    pub(in crate::desktop::record_entry) fn fit_snapshot(
        snapshot: &mut BurninSnapshot,
        map: &window_capture::FitMap,
    ) {
        let [sw, sh] = map.source_size();
        let ([x, y], [w, h]) = map.content();
        let (sx, sy) = (w as f32 / sw as f32, h as f32 / sh as f32);
        let to_canvas = |px: f32, py: f32| (x as f32 + px * sx, y as f32 + py * sy);
        snapshot
            .ripples
            .retain(|r| (0.0..sw as f32).contains(&r.x) && (0.0..sh as f32).contains(&r.y));
        for r in &mut snapshot.ripples {
            (r.x, r.y) = to_canvas(r.x, r.y);
        }
        snapshot.last_cursor = snapshot.last_cursor.map(|(px, py)| to_canvas(px, py));
    }

    pub(in crate::desktop::record_entry) unsafe fn is_excluded_point(&self, pt: POINT) -> bool {
        let hit = WindowFromPoint(pt);
        if hit.is_invalid() {
            return false;
        }
        let Ok(list) = self.excluded_hwnds.lock().map(|list| *list) else {
            return true;
        };
        let mut current = GetAncestor(hit, GA_ROOT);
        for _ in 0..16 {
            if current.is_invalid() {
                break;
            }
            if list.contains(&(current.0 as isize)) {
                return true;
            }
            current = GetWindow(current, GW_OWNER).unwrap_or_default();
        }
        false
    }

    pub(super) fn gesture_coords(&self, pt: POINT) -> Option<(f32, f32)> {
        if !self.window_relative.load(Ordering::Acquire) {
            return Some((pt.x as f32, pt.y as f32));
        }
        let r = *self.rect.lock().ok()?;
        Some((
            (i64::from(pt.x) - i64::from(r.left)) as f32,
            (i64::from(pt.y) - i64::from(r.top)) as f32,
        ))
    }

    pub(in crate::desktop::record_entry) fn contains(&self, pt: POINT) -> bool {
        self.rect
            .lock()
            .is_ok_and(|r| unsafe { PtInRect(&*r, pt).as_bool() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_pointer_coordinates_preserve_signed_monitor_offsets() {
        let bus = BurninBus::default();
        bus.set_rect(RECT {
            left: -1920,
            top: -1080,
            right: 0,
            bottom: 0,
        });
        bus.window_relative.store(true, Ordering::Release);
        assert_eq!(
            bus.gesture_coords(POINT { x: -1830, y: -1020 }),
            Some((90.0, 60.0))
        );
        assert!(!bus.contains(POINT { x: 0, y: -50 }));
    }
}
