//! Pure burn-in click ripple queue and zero-password-leak shortcut classifier.
use std::collections::VecDeque;

pub const MAX_RIPPLES: usize = 8;
pub const RIPPLE_DURATION_MS: u64 = 520;
pub const HOLD_ANCHOR_DELAY_MS: u64 = 180;
pub const HOLD_RELEASE_FADE_MS: u64 = 220;
pub const SHORTCUT_HOLD_MS: u64 = 1480;
pub const SHORTCUT_FADE_MS: u64 = 320;
pub const SHORTCUT_TOTAL_MS: u64 = SHORTCUT_HOLD_MS + SHORTCUT_FADE_MS;
pub const SHORTCUT_REPEAT_MS: u64 = 650;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RippleButton {
    Left,
    Right,
    Middle,
}

impl RippleButton {
    pub fn bgra(self) -> [u8; 3] {
        match self {
            Self::Left => [0xF8, 0xBD, 0x38],
            Self::Right => [0x0B, 0x9E, 0xF5],
            Self::Middle => [0xFA, 0x8B, 0xA7],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClickRipple {
    pub x: f32,
    pub y: f32,
    pub button: RippleButton,
    pub start_ms: u64,
    pub released_ms: Option<u64>,
}

#[path = "record_shortcut_classification.rs"]
mod shortcuts;
pub use shortcuts::{Modifiers, SafeShortcut, ShortcutChord};

#[derive(Clone, Debug)]
struct ActiveKeycap {
    chord: ShortcutChord,
    repeat: u8,
    start_ms: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct RippleVisual {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub stroke: f32,
    pub alpha: f32,
    pub bgra: [u8; 3],
    pub hold_anchor: bool,
}

#[derive(Clone, Debug)]
pub struct KeycapVisual {
    pub keys: Vec<&'static str>,
    pub repeat: u8,
    pub alpha: f32,
}

#[derive(Clone, Debug, Default)]
pub struct BurninSnapshot {
    pub ripples: Vec<RippleVisual>,
    pub keycap: Option<KeycapVisual>,
    pub last_cursor: Option<(f32, f32)>,
}

impl BurninSnapshot {
    pub fn is_empty(&self) -> bool {
        self.ripples.is_empty() && self.keycap.is_none()
    }
}

#[derive(Default)]
pub struct BurninState {
    ripples: VecDeque<ClickRipple>,
    keycap: Option<ActiveKeycap>,
    last_cursor: Option<(f32, f32)>,
}

impl BurninState {
    pub fn clear(&mut self) {
        self.clear_ripples();
        self.clear_keycap();
        self.last_cursor = None;
    }
    pub fn clear_ripples(&mut self) {
        self.ripples.clear();
    }
    pub fn clear_keycap(&mut self) {
        self.keycap = None;
    }

    pub fn push_click(&mut self, x: f32, y: f32, button: RippleButton, now_ms: u64) {
        self.last_cursor = Some((x, y));
        if self.ripples.len() == MAX_RIPPLES {
            self.ripples.pop_front();
        }
        self.ripples.push_back(ClickRipple {
            x,
            y,
            button,
            start_ms: now_ms,
            released_ms: None,
        });
    }

    pub fn update_cursor(&mut self, x: f32, y: f32) {
        self.last_cursor = Some((x, y));
        for r in self.ripples.iter_mut().filter(|r| r.released_ms.is_none()) {
            (r.x, r.y) = (x, y);
        }
    }

    pub fn release_button(&mut self, button: RippleButton, now_ms: u64) {
        if let Some(r) = self
            .ripples
            .iter_mut()
            .rev()
            .find(|r| r.button == button && r.released_ms.is_none())
        {
            r.released_ms = Some(now_ms);
        }
    }

    pub fn push_key(&mut self, vk: u16, mods: Modifiers, now_ms: u64) -> bool {
        let Some(chord) = SafeShortcut::classify(vk, mods) else {
            return false;
        };
        self.push_shortcut(chord, now_ms);
        true
    }

    pub fn push_shortcut(&mut self, chord: ShortcutChord, now_ms: u64) {
        if let Some(cur) = &mut self.keycap {
            if cur.chord == chord && now_ms.saturating_sub(cur.start_ms) <= SHORTCUT_REPEAT_MS {
                cur.repeat = cur.repeat.saturating_add(1).min(99);
                cur.start_ms = now_ms;
                return;
            }
        }
        self.keycap = Some(ActiveKeycap {
            chord,
            repeat: 1,
            start_ms: now_ms,
        });
    }

    pub fn prune(&mut self, now_ms: u64) {
        self.ripples.retain(|r| {
            now_ms.saturating_sub(r.start_ms) < RIPPLE_DURATION_MS
                || r.released_ms
                    .is_none_or(|rel| now_ms.saturating_sub(rel) < HOLD_RELEASE_FADE_MS)
        });
        if self
            .keycap
            .as_ref()
            .is_some_and(|k| now_ms.saturating_sub(k.start_ms) >= SHORTCUT_TOTAL_MS)
        {
            self.keycap = None;
        }
    }

    pub fn has_active(&mut self, now_ms: u64) -> bool {
        self.prune(now_ms);
        !self.ripples.is_empty() || self.keycap.is_some()
    }

    pub fn snapshot(
        &mut self,
        now_ms: u64,
        dpi_scale: f32,
        show_ripples: bool,
        show_keys: bool,
    ) -> BurninSnapshot {
        self.snapshot_at(now_ms, [0.0, 0.0], dpi_scale, show_ripples, show_keys)
    }

    pub fn snapshot_at(
        &mut self,
        now_ms: u64,
        view_origin: [f32; 2],
        dpi_scale: f32,
        show_ripples: bool,
        show_keys: bool,
    ) -> BurninSnapshot {
        self.prune(now_ms);
        let s = dpi_scale.clamp(0.5, 4.0);
        let (ox, oy) = (view_origin[0], view_origin[1]);
        let mut ripples = Vec::new();
        if show_ripples {
            for r in &self.ripples {
                let (lx, ly) = (r.x - ox, r.y - oy);
                let age = now_ms.saturating_sub(r.start_ms);
                if age < RIPPLE_DURATION_MS {
                    let p = (age as f32 / RIPPLE_DURATION_MS as f32).clamp(0.0, 1.0);
                    let e = 1.0 - (1.0 - p).powi(3);
                    ripples.push(RippleVisual {
                        x: lx,
                        y: ly,
                        radius: (7.0 + 25.0 * e) * s,
                        stroke: (2.8 - 1.1 * p) * s,
                        alpha: (1.0 - p).powf(1.2) * 0.90,
                        bgra: r.button.bgra(),
                        hold_anchor: false,
                    });
                }
                let hold = r.released_ms.map_or(age > HOLD_ANCHOR_DELAY_MS, |rel| {
                    rel.saturating_sub(r.start_ms) > HOLD_ANCHOR_DELAY_MS
                        && now_ms.saturating_sub(rel) < HOLD_RELEASE_FADE_MS
                });
                if hold {
                    let fade = r.released_ms.map_or(1.0, |rel| {
                        1.0 - (now_ms.saturating_sub(rel) as f32 / HOLD_RELEASE_FADE_MS as f32)
                    });
                    ripples.push(RippleVisual {
                        x: lx,
                        y: ly,
                        radius: 10.0 * s,
                        stroke: 2.0 * s,
                        alpha: 0.38 * fade.clamp(0.0, 1.0),
                        bgra: r.button.bgra(),
                        hold_anchor: true,
                    });
                }
            }
        }
        let keycap = show_keys
            .then(|| self.keycap.as_ref())
            .flatten()
            .and_then(|k| {
                let age = now_ms.saturating_sub(k.start_ms);
                let alpha = if age <= SHORTCUT_HOLD_MS {
                    1.0
                } else {
                    1.0 - ((age - SHORTCUT_HOLD_MS) as f32 / SHORTCUT_FADE_MS as f32)
                };
                (age < SHORTCUT_TOTAL_MS).then(|| KeycapVisual {
                    keys: k.chord.keys.clone(),
                    repeat: k.repeat,
                    alpha: alpha.clamp(0.0, 1.0),
                })
            });
        BurninSnapshot {
            ripples,
            keycap,
            last_cursor: self.last_cursor.map(|(cx, cy)| (cx - ox, cy - oy)),
        }
    }
}

#[cfg(test)]
#[path = "record_burnin_model_tests.rs"]
mod tests;
