//! Single-slot pin indexing policy. The host owns worker cancellation and pixel evidence.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub const MAX_CACHED_SCENES: usize = 12;
const FOCUS: Duration = Duration::from_millis(250);
const IDLE: Duration = Duration::from_millis(800);
const EDIT: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub struct Scheduler {
    entries: HashMap<usize, Entry>,
    cooling: Option<Instant>,
    running: Option<usize>,
    serial: u64,
}
struct Entry {
    visible: bool,
    recent: u64,
    due: Option<Instant>,
    edited: Option<Instant>,
    hot: bool,
    cached: bool,
}
#[derive(Debug, PartialEq)]
pub enum Decision {
    Idle,
    Wait(Instant),
    Start(usize),
    Evict(usize),
}

impl Scheduler {
    pub fn retain(&mut self, mut live: impl FnMut(usize) -> bool) {
        self.entries.retain(|&id, _| live(id));
        self.running = self.running.filter(|k| self.entries.contains_key(k));
    }
    pub fn observe(
        &mut self,
        id: usize,
        visible: bool,
        focus: bool,
        changed: bool,
        cached: bool,
        now: Instant,
    ) {
        // Only the latest focus/arrival gets the short path. A burst of restored
        // windows must not turn every visible pin into a back-to-back P1 job.
        let activate = visible && (focus || self.entries.get(&id).is_some_and(|e| !e.visible));
        if activate {
            for (&other, pending) in &mut self.entries {
                if other != id && pending.hot && pending.due.is_some() {
                    pending.hot = false;
                    pending.due = Some((now + IDLE).max(pending.edited.unwrap_or(now)));
                }
            }
        }
        let e = self.entries.entry(id).or_insert(Entry {
            visible,
            recent: 0,
            due: Some(now + IDLE),
            edited: None,
            hot: false,
            cached: false,
        });
        e.visible = visible;
        if activate || (cached && !e.cached) {
            self.serial += 1;
            e.recent = self.serial;
        }
        if changed || (e.cached && !cached) {
            e.edited = Some(now + EDIT);
            e.due = e.edited;
            e.hot = true;
        }
        e.cached = cached;
        if cached {
            e.due = None;
            e.edited = None;
        } else if activate {
            e.hot = true;
            e.due = Some((now + FOCUS).max(e.edited.unwrap_or(now)));
        }
    }
    // P0 bypasses debounce. The worker slot retires the old ticket immediately;
    // its interrupted pin can resume only as background work after the next cooldown.
    pub fn complete(&mut self, now: Instant, interrupted: bool) {
        if let Some(id) = self.running.take() {
            self.cooling = Some(now + IDLE);
            if let Some(e) = self.entries.get_mut(&id) {
                if interrupted && !e.cached && e.due.is_none() {
                    e.hot = false;
                    e.due = self.cooling;
                }
            }
        }
    }
    pub fn running(&self) -> Option<usize> {
        self.running
    }
    pub fn decide(&mut self, now: Instant, busy: bool) -> Decision {
        if self.entries.values().filter(|e| e.cached).count() > MAX_CACHED_SCENES {
            let (&id, e) = self
                .entries
                .iter_mut()
                .filter(|(_, e)| e.cached)
                .min_by_key(|(_, e)| e.recent)
                .unwrap();
            e.cached = false;
            e.due = None; // Don't churn the same 13 scenes forever.
            return Decision::Evict(id);
        }
        if busy || self.running.is_some() {
            return Decision::Idle;
        }
        let mut next = None;
        let mut best = None;
        for (&id, e) in self.entries.iter().filter(|(_, e)| e.visible) {
            let Some(mut due) = e.due else { continue };
            if !e.hot {
                due = due.max(self.cooling.unwrap_or(now));
            }
            if due > now {
                next = Some(due.min(next.unwrap_or(due)));
                continue;
            }
            best = best.max(Some((e.hot, e.recent, id)));
        }
        if let Some((_, _, id)) = best {
            self.entries.get_mut(&id).unwrap().due = None;
            self.running = Some(id);
            Decision::Start(id)
        } else {
            next.map_or(Decision::Idle, Decision::Wait)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Decision::*, *};
    #[test]
    fn focus_serializes_and_preemption_resumes_cold_after_cooldown() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        for i in 1..=3 {
            s.observe(i, true, true, false, false, t);
        }
        assert_eq!(s.decide(t, false), Wait(t + FOCUS));
        let t = t + FOCUS;
        assert_eq!(s.decide(t, true), Idle);
        assert_eq!(s.decide(t, false), Start(3));
        assert_eq!(s.decide(t, false), Idle);
        s.complete(t, true);
        for i in 1..=3 {
            let t = t + IDLE * i;
            assert_eq!(s.decide(t - Duration::from_millis(1), false), Wait(t));
            assert_eq!(s.decide(t, false), Start(4 - i as usize));
            s.complete(t, false);
        }
    }
    #[test]
    fn continuous_edits_visibility_and_eviction_do_not_spin() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        s.observe(1, false, false, false, false, t);
        assert_eq!(s.decide(t + EDIT, false), Idle);
        s.observe(1, true, false, false, false, t);
        assert_eq!(s.decide(t, false), Wait(t + FOCUS));
        for i in 0..3 {
            s.observe(1, true, false, true, false, t + FOCUS * i);
        }
        let end = t + FOCUS * 2 + EDIT;
        assert_eq!(s.decide(t + EDIT, false), Wait(end));
        assert_eq!(s.decide(end, false), Start(1));
        s.complete(end, false);
        for i in 1..=12 {
            s.observe(i, true, false, false, true, end);
        }
        s.observe(1, true, true, false, true, end);
        s.observe(13, true, true, false, true, end);
        assert_eq!(s.decide(end, false), Evict(2));
        s.observe(2, true, false, false, false, end);
        assert_eq!(s.decide(end + EDIT, false), Idle);
        s.observe(2, true, true, false, false, end + EDIT);
        assert_eq!(s.decide(end + EDIT + FOCUS, false), Start(2));
    }
}
