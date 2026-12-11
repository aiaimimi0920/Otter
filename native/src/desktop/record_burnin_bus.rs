//! Burn-in admission flags and bounded per-recording visual state.
use super::*;
use otter_core::{
    record_burnin_model::{BurninSnapshot, BurninState, RippleButton},
    record_follow_cursor::{pack_origin, unpack_origin},
};
use std::sync::{atomic::AtomicU64, Mutex};

pub(in crate::desktop::record_entry) struct BurninBus {
    pub(in crate::desktop::record_entry) state: Mutex<BurninState>,
    pub(in crate::desktop::record_entry) ripples_enabled: AtomicBool,
    pub(in crate::desktop::record_entry) keycast_enabled: AtomicBool,
    pub(in crate::desktop::record_entry) paused: AtomicBool,
    rect: Mutex<RECT>,
    raw_cursor: AtomicU64,
    cursor_generation: AtomicU64,
    // Accessed only with state locked; the producer never changes this counter.
    consumed_cursor: AtomicU64,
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
            raw_cursor: AtomicU64::new(0),
            cursor_generation: AtomicU64::new(0),
            consumed_cursor: AtomicU64::new(0),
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

    pub(in crate::desktop::record_entry) fn record_cursor_screen(&self, pt: POINT) {
        if self.paused.load(Ordering::Acquire)
            || !(self.ripples_enabled.load(Ordering::Acquire)
                || self.keycast_enabled.load(Ordering::Acquire))
        {
            return;
        }
        // The UI hook is the sole producer. Every signed screen coordinate is
        // valid, including (-1, -1), so validity must not use a coordinate sentinel.
        // Odd generations are in flight. SC ordering makes the pair readable
        // without retrying or blocking the hook; snapshots skip an in-flight write.
        self.cursor_generation.fetch_add(1, Ordering::SeqCst);
        self.raw_cursor
            .store(pack_origin(pt.x, pt.y), Ordering::SeqCst);
        self.cursor_generation.fetch_add(1, Ordering::SeqCst);
    }

    fn consume_cursor(&self) -> Option<POINT> {
        let version = self.cursor_generation.load(Ordering::SeqCst);
        if version & 1 != 0 || version == self.consumed_cursor.load(Ordering::Relaxed) {
            return None;
        }
        let [x, y] = unpack_origin(self.raw_cursor.load(Ordering::SeqCst));
        if version != self.cursor_generation.load(Ordering::SeqCst) {
            return None;
        }
        self.consumed_cursor.store(version, Ordering::Relaxed);
        Some(POINT { x, y })
    }

    fn discard_cursor(&self) {
        self.consumed_cursor.store(
            self.cursor_generation.load(Ordering::SeqCst),
            Ordering::Relaxed,
        );
    }

    pub(super) fn record_button(&self, pt: POINT, button: RippleButton, down: bool, now_ms: u64) {
        if let Ok(mut st) = self.state.lock() {
            // Serialize snapshot consumption with button boundaries. The event's
            // own point supersedes earlier coalesced moves, including on release.
            self.discard_cursor();
            if self.paused.load(Ordering::Acquire) {
                return;
            }
            if let Some((x, y)) = self.gesture_coords(pt) {
                st.update_cursor(x, y);
                if down {
                    st.push_click(x, y, button, now_ms);
                } else {
                    st.release_button(button, now_ms);
                }
            }
        }
    }

    pub(in crate::desktop::record_entry) fn clear(&self) {
        if let Ok(mut st) = self.state.lock() {
            self.discard_cursor();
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
                if !self.ripples_enabled.load(Ordering::Acquire)
                    && !self.keycast_enabled.load(Ordering::Acquire)
                {
                    self.discard_cursor();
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
        self.state.lock().map_or_else(
            |_| BurninSnapshot::default(),
            |mut st| {
                if self.paused.load(Ordering::Acquire) {
                    return BurninSnapshot::default();
                }
                let (r, k) = (
                    self.ripples_enabled.load(Ordering::Acquire),
                    self.keycast_enabled.load(Ordering::Acquire),
                );
                if r || k {
                    if let Some((wx, wy)) =
                        self.consume_cursor().and_then(|pt| self.gesture_coords(pt))
                    {
                        st.update_cursor(wx, wy);
                    }
                }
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
    fn in_flight_cursor_is_deferred_and_completed_sample_is_consumed_once() {
        let bus = BurninBus::default();
        bus.window_relative.store(true, Ordering::Release);
        bus.record_cursor_screen(POINT { x: 10, y: 20 });
        // A second publication starts before the snapshot consumes the first.
        bus.cursor_generation.fetch_add(1, Ordering::SeqCst);
        bus.raw_cursor.store(pack_origin(30, 40), Ordering::SeqCst);
        assert_eq!(bus.snapshot_at(100, [0, 0], 1.0).last_cursor, None);
        bus.cursor_generation.fetch_add(1, Ordering::SeqCst);
        assert_eq!(
            bus.snapshot_at(101, [0, 0], 1.0).last_cursor,
            Some((30.0, 40.0))
        );
        bus.set_rect(RECT {
            left: 100,
            top: 200,
            right: 500,
            bottom: 600,
        });
        // No new input: do not reinterpret a consumed sample against a new rect.
        assert_eq!(
            bus.snapshot_at(102, [0, 0], 1.0).last_cursor,
            Some((30.0, 40.0))
        );
        bus.record_cursor_screen(POINT { x: 30, y: 40 });
        assert_eq!(
            bus.snapshot_at(103, [0, 0], 1.0).last_cursor,
            Some((-70.0, -160.0))
        );
    }

    #[test]
    fn coalesced_moves_preserve_button_order_and_ripple_only_drag() {
        for keys in [false, true] {
            let bus = BurninBus::default();
            if !keys {
                bus.toggle(false);
            }
            bus.record_cursor_screen(POINT { x: 1, y: 2 });
            bus.record_button(POINT { x: 10, y: 20 }, RippleButton::Left, true, 100);
            let snap = bus.snapshot_at(110, [0, 0], 1.0);
            assert!(snap.ripples.iter().all(|r| (r.x, r.y) == (10.0, 20.0)));
            assert!(!snap.ripples.is_empty());
            bus.record_cursor_screen(POINT { x: 30, y: 40 });
            let snap = bus.snapshot_at(120, [0, 0], 1.0);
            assert!(snap.ripples.iter().all(|r| (r.x, r.y) == (30.0, 40.0)));
            bus.record_cursor_screen(POINT { x: 50, y: 60 });
            bus.record_button(POINT { x: 51, y: 61 }, RippleButton::Left, false, 130);
            bus.record_cursor_screen(POINT { x: 70, y: 80 });
            let snap = bus.snapshot_at(140, [0, 0], 1.0);
            assert!(snap.ripples.iter().all(|r| (r.x, r.y) == (51.0, 61.0)));
            assert_eq!(snap.last_cursor, Some((70.0, 80.0)));
        }
    }

    #[test]
    fn cursor_coalescing_preserves_signed_points_and_clear_pause_boundaries() {
        let bus = BurninBus::default();
        bus.record_cursor_screen(POINT { x: -1, y: -1 });
        assert_eq!(
            bus.snapshot_at(100, [0, 0], 1.0).last_cursor,
            Some((-1.0, -1.0))
        );
        bus.set_rect(RECT {
            left: -100,
            top: -200,
            right: 0,
            bottom: 0,
        });
        bus.window_relative.store(true, Ordering::Release);
        bus.record_cursor_screen(POINT { x: -1, y: -1 });
        assert_eq!(
            bus.snapshot_at(101, [0, 0], 1.0).last_cursor,
            Some((99.0, 199.0))
        );
        for pause in [false, true] {
            bus.record_cursor_screen(POINT { x: -2, y: -3 });
            if pause {
                bus.pause(true);
                bus.record_cursor_screen(POINT { x: -4, y: -5 });
                bus.pause(false);
            } else {
                bus.clear();
            }
            assert_eq!(bus.snapshot_at(102, [0, 0], 1.0).last_cursor, None);
        }
        bus.record_cursor_screen(POINT { x: -1, y: -1 });
        bus.toggle(false);
        assert_eq!(
            bus.snapshot_at(103, [0, 0], 1.0).last_cursor,
            Some((99.0, 199.0))
        );
    }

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
