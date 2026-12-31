//! Two-digit inline editor for the per-pixel layered launcher. A draft may be empty;
//! only a validated duration is ever handed to the timer or written to preferences.
use std::ops::Range;

pub struct Seconds {
    saved: u32,
    text: String,
    anchor: usize,
    caret: usize,
    pub editing: bool,
}

impl Seconds {
    pub fn new(n: u32) -> Self {
        Self {
            saved: n,
            text: n.to_string(),
            anchor: 0,
            caret: 0,
            editing: false,
        }
    }
    pub fn value(&self) -> u32 {
        self.text
            .parse::<u32>()
            .ok()
            .filter(|v| (1..=99).contains(v))
            .unwrap_or(self.saved)
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    pub fn finish(&mut self) {
        *self = Self::new(self.value());
    }
    pub fn step(&mut self, up: bool) {
        let n = self.value();
        *self = Self::new(if up {
            (n + 1).min(99)
        } else {
            n.saturating_sub(1).max(1)
        });
    }
    pub fn select_all(&mut self) {
        self.editing = true;
        self.anchor = 0;
        self.caret = self.text.len();
    }
    // Consolas at 14 DIP has an advance of 7.70 DIP. The trailing unit is not editable.
    pub fn x(&self, index: usize) -> f32 {
        222. + (index as f32 - (self.text.len() + 1) as f32 * 0.5) * 7.70
    }
    pub fn point(&mut self, x: f32, extend: bool) {
        self.caret = (((x - self.x(0)) / 7.70).round() as usize).min(self.text.len());
        if !extend {
            self.anchor = self.caret;
        }
    }
    pub fn key(&mut self, vk: usize, shift: bool, ctrl: bool) {
        if ctrl {
            if vk == 0x41 {
                self.select_all();
            }
            return;
        }
        match vk {
            0x26 | 0x28 => return self.step(vk == 0x26),
            0x30..=0x39 | 0x60..=0x69 | 8 | 0x2e | 0x23..=0x25 | 0x27 => {}
            _ => return,
        }
        if !self.editing {
            self.select_all();
            if vk == 8 {
                self.anchor = self.caret;
            }
        }
        let mut range = self.selection();
        match vk {
            0x23..=0x25 | 0x27 => {
                self.caret = match vk {
                    0x23 => self.text.len(),
                    0x24 => 0,
                    0x25 if !shift && !range.is_empty() => range.start,
                    0x27 if !shift && !range.is_empty() => range.end,
                    0x25 => self.caret.saturating_sub(1),
                    _ => (self.caret + 1).min(self.text.len()),
                };
                if !shift {
                    self.anchor = self.caret;
                }
                return;
            }
            8 | 0x2e => {
                if range.is_empty() {
                    if vk == 8 {
                        range.start = range.start.saturating_sub(1);
                    } else {
                        range.end = (range.end + 1).min(self.text.len());
                    }
                }
                self.caret = range.start;
                self.text.replace_range(range, "");
            }
            _ => {
                let digit = (vk & 15) as u8;
                if self.text.len() - range.len() >= 2 || (digit == 0 && range.start == 0) {
                    return;
                }
                self.caret = range.start + 1;
                self.text
                    .replace_range(range, &char::from(b'0' + digit).to_string());
            }
        }
        self.anchor = self.caret;
    }
}

#[test]
fn capture_delay_seconds_replace_move_delete_and_restore_empty_draft() {
    let mut s = Seconds::new(17);
    s.select_all();
    assert_eq!(s.selection(), 0..2);
    for k in [0x35, 0x60, 0x39] {
        s.key(k, false, false);
    }
    assert_eq!(s.text(), "50");
    s.key(0x24, false, false);
    s.key(0x27, true, false);
    s.key(0x39, false, false);
    assert_eq!(s.value(), 90);
    s.point(s.x(1), false);
    s.key(0x2e, false, false);
    assert_eq!(s.text(), "9");
    s.key(0x41, false, true);
    s.key(8, false, false);
    assert_eq!(s.text(), "");
    s.finish();
    assert_eq!(s.value(), 17);
    assert!(!s.editing);
    s.select_all();
    s.key(0x60, false, false);
    assert_eq!((s.text(), s.selection()), ("17", 0..2));
    s.key(0x69, false, false);
    s.finish();
    assert_eq!((s.text(), s.value(), s.editing), ("9", 9, false));
}
