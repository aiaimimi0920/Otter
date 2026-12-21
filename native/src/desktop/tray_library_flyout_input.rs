//! One geometry model drives hit testing, visible thumbnail requests and paint.
use super::*;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hit {
    Clear,
    Search,
    Header,
    Chip(usize),
    Card(usize),
    Delete(usize),
    Recap(usize),
    Batch,
    Paste,
}
#[derive(Default)]
pub(super) struct Model {
    pub lib: usize,
    pub dpi: u32,
    pub data: Arc<Data>,
    pub entries: Vec<index::Entry>,
    pub query: String,
    pub all: bool,
    pub focus: bool,
    high: Option<u16>,
    pub slots: Vec<usize>,
    pub colors: Vec<usize>,
    pub selected: Vec<usize>,
    pub hot: Option<Hit>,
    pressed: Option<Hit>,
    pub scroll: i32,
    wheel: i32,
    pub queued_wheel: i32,
    pub scroll_hot: bool,
    pub scroll_drag: Option<(i32, i32)>,
    pub thumbs: Vec<(usize, Thumbnail)>,
    pub busy: bool,
    pub groups: crate::desktop::tray_groups_flyout::GroupModel,
}
#[derive(Clone, Copy)]
pub(super) struct ScrollBar {
    pub hit_track: RECT,
    pub thumb: RECT,
    pub max_scroll: i32,
    pub travel_px: i32,
}
impl Model {
    pub fn px(&self, v: i32) -> i32 {
        (v * self.dpi as i32 + 48) / 96
    }
    pub fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.px(x),
            right: self.px(x + w),
            top: self.px(y),
            bottom: self.px(y + h),
        }
    }
    pub fn bottom(&self) -> i32 {
        if self.selected.is_empty() {
            390
        } else {
            354
        }
    }
    pub fn start(&self) -> i32 {
        50 + self.colors.len().div_ceil(13) as i32 * 26
    }
    pub fn grid(&self) -> impl Iterator<Item = (Hit, RECT)> + '_ {
        let chips = self.colors.iter().enumerate().map(|(i, &k)| {
            (
                Hit::Chip(k),
                self.rect(
                    10 + (i % 13) as i32 * 26,
                    50 + (i / 13) as i32 * 26 - self.scroll,
                    22,
                    22,
                ),
            )
        });
        let first = ((self.scroll - self.start()) / 100).max(0) as usize * 3;
        let cards = self
            .slots
            .iter()
            .enumerate()
            .skip(first)
            .take(15)
            .map(|(i, &k)| {
                (
                    Hit::Card(k),
                    self.rect(
                        9 + (i % 3) as i32 * 114,
                        self.start() + (i / 3) as i32 * 100 - self.scroll,
                        110,
                        94,
                    ),
                )
            });
        chips
            .chain(cards)
            .filter(|(_, r)| r.bottom > self.px(44) && r.top < self.px(self.bottom()))
    }
    pub fn buttons(&self, k: usize, r: RECT) -> impl Iterator<Item = (Hit, RECT)> {
        let d = self.px(20);
        let pad = self.px(4);
        let right = r.right - pad;
        let button = |top| RECT {
            left: right - d,
            top,
            right,
            bottom: top + d,
        };
        let recap = self.lib == 0 && self.data.screenshots[k].region.is_some();
        [
            (Hit::Delete(k), button(r.top + pad)),
            (Hit::Recap(k), button(r.bottom - self.px(21) - pad - d)),
        ]
        .into_iter()
        .take(if recap { 2 } else { 1 })
    }
    fn hit(&self, p: POINT) -> Option<Hit> {
        let inside = |r: RECT| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
        if !inside(self.rect(0, 0, 356, 390)) {
            return None;
        }
        if p.y < self.px(44) {
            return if p.x >= self.px(302) {
                Some(Hit::Header)
            } else if p.x >= self.px(266) && !self.query.is_empty() {
                Some(Hit::Clear)
            } else {
                Some(Hit::Search)
            };
        }
        if p.y >= self.px(self.bottom()) {
            return if p.x >= self.px(240) {
                Some(Hit::Paste)
            } else if p.x >= self.px(119) {
                Some(Hit::Batch)
            } else {
                None
            };
        }
        for (hit, r) in self.grid() {
            if !inside(r) {
                continue;
            }
            if let Hit::Card(k) = hit {
                for (action, b) in self.buttons(k, r) {
                    if inside(b) {
                        return Some(action);
                    }
                }
            }
            return Some(hit);
        }
        None
    }
    pub fn filter(&mut self) {
        let q = otter_core::library_search_filter::Query::new(&self.query);
        if self.lib == 0 {
            self.data.filter(&q, &mut self.colors, &mut self.slots)
        } else {
            self.slots = self
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.keywords.matches(&q).then_some(i))
                .collect()
        }
        self.selected.clear();
        self.scroll = 0;
        self.hot = None;
        self.pressed = None;
        self.scroll_hot = false;
        self.scroll_drag = None
    }
    pub fn scrollbar(&self) -> Option<ScrollBar> {
        let bottom = self.bottom();
        let content_h = self.start() + self.slots.len().div_ceil(3) as i32 * 100;
        if content_h <= bottom {
            return None;
        }
        let max_scroll = (content_h - bottom).max(1);
        let track_top = self.px(48);
        let track_bottom = self.px(bottom - 4);
        let track_h = (track_bottom - track_top).max(1);
        let view_dip = (bottom - 44).max(1);
        let total_dip = (content_h - 44).max(1);
        let min_thumb = self.px(24).min(track_h);
        let thumb_h = ((i64::from(view_dip) * i64::from(track_h)) / i64::from(total_dip))
            .clamp(i64::from(min_thumb), i64::from(track_h)) as i32;
        let travel_px = (track_h - thumb_h).max(0);
        let offset_px = ((i64::from(self.scroll.clamp(0, max_scroll)) * i64::from(travel_px))
            / i64::from(max_scroll)) as i32;
        Some(ScrollBar {
            hit_track: RECT {
                left: self.px(347),
                top: self.px(44),
                right: self.px(356),
                bottom: self.px(bottom),
            },
            thumb: RECT {
                left: self.px(349),
                top: track_top + offset_px,
                right: self.px(353),
                bottom: track_top + offset_px + thumb_h,
            },
            max_scroll,
            travel_px,
        })
    }
    pub fn apply_wheel(&mut self, delta: i32) {
        if self.scroll_drag.is_some() {
            return;
        }
        self.wheel += delta;
        self.scroll -= self.wheel / 120 * 75;
        self.wheel %= 120;
        self.clamp();
    }
    fn clamp(&mut self) {
        let max = self.start() + self.slots.len().div_ceil(3) as i32 * 100 - self.bottom();
        self.scroll = self.scroll.clamp(0, max.max(0))
    }
    pub fn clear_press_and_hover(&mut self, p: POINT) {
        self.pressed = None;
        let on_bar = self
            .scrollbar()
            .is_some_and(|sb| inside_rect(sb.hit_track, p));
        self.scroll_hot = on_bar;
        self.hot = if !on_bar && self.rect_contains(p) {
            self.hit(p)
        } else {
            None
        };
    }
    pub fn release_capture_state(&mut self) {
        self.scroll_drag = None;
        self.pressed = None;
        self.scroll_hot = false;
    }
    pub fn input(&mut self, msg: u32, w: usize, p: POINT, ctrl: bool) -> Option<Hit> {
        match msg {
            WM_KEYDOWN if w == 65 && ctrl => {
                self.focus = true;
                self.all = true
            }
            WM_KEYDOWN if w == 8 || w == 27 => {
                if self.all || w == 27 {
                    self.query.clear()
                } else {
                    self.query.pop();
                }
                self.focus = true;
                self.all = false;
                self.high = None;
                self.filter()
            }
            WM_KEYDOWN if w == 13 => {
                return if self.selected.is_empty() {
                    self.slots.first().copied().map(Hit::Card)
                } else {
                    Some(Hit::Paste)
                }
            }
            WM_CHAR => {
                let u = w as u16;
                if (0xd800..=0xdbff).contains(&u) {
                    self.high = Some(u);
                    return None;
                }
                let c = char::decode_utf16(self.high.take().into_iter().chain([u]))
                    .next()?
                    .ok()?;
                if !c.is_control() {
                    if self.all {
                        self.query.clear()
                    }
                    if self.query.chars().count() < 128 {
                        self.query.push(c)
                    }
                    self.focus = true;
                    self.all = false;
                    self.filter()
                }
            }
            WM_MOUSEWHEEL => {
                self.apply_wheel((w >> 16) as i16 as i32);
                self.clear_press_and_hover(p);
            }
            WM_MOUSEMOVE => {
                if let Some((start_y, start_scroll)) = self.scroll_drag {
                    if let Some(sb) = self.scrollbar() {
                        if let Some(next) = crate::desktop::scrollbar_motion::offset(
                            start_y,
                            start_scroll,
                            p.y,
                            sb.max_scroll,
                            sb.travel_px,
                        ) {
                            self.scroll = next;
                        }
                    } else {
                        self.scroll_drag = None;
                    }
                    self.scroll_hot = self.scroll_drag.is_some();
                    self.hot = None;
                } else {
                    let on_bar = self
                        .scrollbar()
                        .is_some_and(|sb| inside_rect(sb.hit_track, p));
                    self.scroll_hot = on_bar;
                    self.hot = if on_bar { None } else { self.hit(p) };
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(sb) = self.scrollbar().filter(|sb| inside_rect(sb.hit_track, p)) {
                    self.pressed = None;
                    self.focus = false;
                    self.hot = None;
                    self.scroll_hot = true;
                    if p.y >= sb.thumb.top && p.y < sb.thumb.bottom {
                        self.scroll_drag = Some((p.y, self.scroll));
                    } else {
                        let page = (self.bottom() - 44 - 25).max(100);
                        self.scroll += if p.y < sb.thumb.top { -page } else { page };
                        self.clamp();
                    }
                } else {
                    self.scroll_drag = None;
                    self.pressed = self.hit(p);
                    self.focus = self.pressed == Some(Hit::Search);
                }
            }
            WM_LBUTTONUP => {
                if self.scroll_drag.take().is_some() {
                    self.scroll_hot = self
                        .scrollbar()
                        .is_some_and(|sb| inside_rect(sb.hit_track, p));
                    self.hot = if self.scroll_hot { None } else { self.hit(p) };
                    return None;
                }
                let hit = self.pressed.take().filter(|h| Some(*h) == self.hit(p))?;
                match hit {
                    Hit::Clear => {
                        self.query.clear();
                        self.filter();
                        self.focus = true
                    }
                    Hit::Card(i) if ctrl || w & 12 != 0 => {
                        if let Some(j) = self.selected.iter().position(|&k| k == i) {
                            self.selected.remove(j);
                        } else if self.selected.len() < desktop::open_job::MAX_BATCH {
                            self.selected.push(i)
                        }
                        self.clamp()
                    }
                    _ => return Some(hit),
                }
            }
            _ => {}
        }
        None
    }
    fn rect_contains(&self, p: POINT) -> bool {
        p.x >= 0 && p.x < self.px(356) && p.y >= 0 && p.y < self.px(390)
    }
}
fn inside_rect(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
