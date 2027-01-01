//! Cascade navigation/visible-row mapping; return commands only when press/release hit the same current item.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Aim {
    origin: Option<(usize, POINT)>,
    pub(super) pending: Option<(Instant, usize, POINT, RECT)>,
}

// Test the wedge from the last point on the parent row to the child's near
// edge. The child may open to the left, or above the pointer near the taskbar.
pub(super) fn toward_child(from: POINT, to: POINT, child: RECT) -> bool {
    let edge = if from.x < child.left {
        child.left
    } else if from.x >= child.right {
        child.right
    } else {
        return false;
    };
    let progress = (f64::from(to.x) - f64::from(from.x)) / (f64::from(edge) - f64::from(from.x));
    let y = |corner| f64::from(from.y) + progress * (f64::from(corner) - f64::from(from.y));
    progress > 0.0 && progress <= 1.0 && (y(child.top)..=y(child.bottom)).contains(&f64::from(to.y))
}

impl Cascade {
    fn defer_aim(
        &mut self,
        level: usize,
        x: i32,
        y: i32,
        index: Option<usize>,
        now: Instant,
    ) -> bool {
        let page = &self.pages[level];
        let pt = POINT {
            x: page.bounds.left + x,
            y: page.bounds.top + y,
        };
        if let (Some((base, origin)), Some(child)) = (self.aim.origin, self.pages.get(level + 1)) {
            if base == level && index != page.focus && toward_child(origin, pt, child.bounds) {
                // Do not extend the grace period on each subsequent move.
                let since = self.aim.pending.map_or(now, |p| p.0);
                if now.duration_since(since) < Duration::from_millis(120) {
                    self.aim.pending = Some((since, level, pt, child.bounds));
                    return true;
                }
            }
        }
        self.aim.pending = None;
        self.aim.origin = index.map(|_| (level, pt));
        false
    }

    pub(super) fn expire_aim(&mut self, now: Instant) -> Result<()> {
        let Some((since, level, pt, child)) = self.aim.pending else {
            return Ok(());
        };
        if now.duration_since(since) >= Duration::from_millis(120) {
            self.aim = Aim::default();
            if self.pages.get(level + 1).is_some_and(|p| p.bounds == child) {
                let r = self.pages[level].bounds;
                if pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom {
                    self.event(level, Event::Move(pt.x - r.left, pt.y - r.top))?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn row_at(&self, level: usize, x: i32, y: i32) -> Option<usize> {
        let page = &self.pages[level];
        if x < 0
            || y < 0
            || x >= page.bounds.right - page.bounds.left
            || y >= page.bounds.bottom - page.bounds.top
        {
            return None;
        }
        let index = page.first
            + page.layout.hit(
                x,
                y,
                self.content_width(level),
                self.items(&page.path).len().saturating_sub(page.first),
            )?;
        self.items(&page.path)
            .get(index)
            .filter(|item| item.enabled && !item.separator)
            .map(|_| index)
    }
    pub(super) fn activate(&mut self, level: usize, index: usize) -> Result<()> {
        if self.navigation.pending.is_some() {
            return Ok(());
        }
        let item = &self.items(&self.pages[level].path)[index];
        if !item.enabled || item.separator {
            return Ok(());
        }
        if item.children.is_some() {
            self.expand(level, index)
        } else {
            let command = item.command;
            let page = &self.pages[level];
            let Some(slot) = index.checked_sub(page.first) else {
                self.cancel();
                return Ok(());
            };
            if !page.panel.notify_invoked(slot) || self.pages.iter().any(|page| !page.panel.alive())
            {
                self.cancel();
                return Ok(());
            }
            if self.navigation.commands.contains(&command) {
                self.navigation.pending = Some(command);
                return Ok(());
            }
            self.command = Some(command);
            if self.tray_mode {
                // Only the foreground popup may pass permission to this same
                // process. Never activate or show a hidden pin to bridge menus.
                unsafe {
                    if self.pages[0].panel.handle()? == GetForegroundWindow() {
                        if let Err(error) = AllowSetForegroundWindow(std::process::id()) {
                            eprintln!("native-tray-foreground: {error}");
                        }
                    }
                }
            }
            self.cancel();
            Ok(())
        }
    }
    pub(super) fn navigate(&mut self, level: usize, direction: isize) -> Result<()> {
        let page = &self.pages[level];
        let items = self.items(&page.path);
        let count = items.len();
        if count == 0 {
            return Ok(());
        }
        let start = page
            .focus
            .map(|index| index as isize)
            .unwrap_or(if direction > 0 { -1 } else { 0 });
        let found = (1..=count)
            .map(|step| (start + direction * step as isize).rem_euclid(count as isize) as usize)
            .find(|&index| items[index].enabled && !items[index].separator);
        if let Some(index) = found {
            self.focus(level, Some(index))?;
        }
        Ok(())
    }
    pub(super) fn event(&mut self, level: usize, event: Event) -> Result<()> {
        if !matches!(event, Event::Move(..))
            || self.aim.origin.is_some_and(|(base, _)| base != level)
        {
            self.aim = Aim::default();
        }
        if event == Event::PreviewPointer {
            self.retire_clicks();
            return Ok(());
        }
        if let Event::WheelAt(delta, x, y) = event {
            return self.pointer(&MSG {
                message: WM_MOUSEWHEEL,
                wParam: WPARAM((delta as u16 as usize) << 16),
                lParam: LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize),
                ..Default::default()
            });
        }
        if !matches!(
            event,
            Event::Move(..) | Event::Down(..) | Event::Up(..) | Event::Wheel(_)
        ) {
            self.preview = None;
            self.pages[level].panel.set_delete_hover(None);
        }
        self.pending_surrogate = None; // Navigation/pointer events cannot carry half a character from a previous menu into a new target.
        if self.scroll_event(level, event)? {
            self.sync_accessibility();
            return Ok(());
        }
        match event {
            Event::ScrollTo(first) => {
                self.set_first(level, first * self.pages[level].layout.columns)?
            }
            Event::Automation(visible, action) => {
                use crate::native_menu::accessibility::Action;
                let page = &self.pages[level];
                if visible >= page.visible {
                    return Ok(());
                }
                let index = page.first + visible;
                let Some(item) = self.items(&page.path).get(index) else {
                    return Ok(());
                };
                if !item.enabled || item.separator {
                    return Ok(());
                }
                match action {
                    Action::Focus => {
                        // Refocusing the same parent row must also leave the child page, not be swallowed by focus's equal-value fast path.
                        self.pages.truncate(level + 1);
                        self.pages[level].pressed = None;
                        self.pages[level].delete_pressed = None;
                        self.pages[level].drag = None;
                        self.focus(level, Some(index))?;
                    }
                    Action::Invoke if item.children.is_none() => self.activate(level, index)?,
                    Action::Expand if item.children.is_some() => {
                        self.focus(level, Some(index))?;
                        self.expand(level, index)?;
                    }
                    Action::Collapse
                        if item.children.is_some()
                            && self
                                .pages
                                .get(level + 1)
                                .is_some_and(|child| child.path.last() == Some(&index)) =>
                    {
                        self.pages.truncate(level + 1);
                    }
                    _ => {}
                }
            }
            Event::Move(x, y) => {
                let index = self.row_at(level, x, y);
                if self.tray_mode && self.defer_aim(level, x, y, index, Instant::now()) {
                    return Ok(());
                }
                self.focus(level, index)?;
                self.pages[level]
                    .panel
                    .set_delete_hover(self.delete_at(level, x, y));
                self.show_preview(level, index)?;
                if let Some(index) = index.filter(|_| self.pages[level].layout.columns == 1) {
                    self.expand(level, index)?;
                }
            }
            Event::Down(x, y) => {
                let delete = self.delete_at(level, x, y);
                self.pages[level].delete_pressed = delete;
                self.pages[level].pressed = if delete.is_some() {
                    None
                } else {
                    self.row_at(level, x, y)
                };
            }
            Event::Up(x, y) => {
                let delete = self.pages[level].delete_pressed.take();
                if let Some(index) =
                    delete.filter(|index| Some(*index) == self.delete_at(level, x, y))
                {
                    self.pending_delete = self.items(&self.pages[level].path)[index].delete;
                    // Retain the reading frame until deletion confirmation; replace content in place with the new snapshot, closing previews only for empty lists.
                }
                let pressed = self.pages[level].pressed.take();
                if let Some(index) = pressed.filter(|index| {
                    Some(*index) == self.row_at(level, x, y)
                        && self.delete_at(level, x, y).is_none()
                }) {
                    self.activate(level, index)?;
                }
            }
            Event::Key(0x2e) if self.pages[level].layout.columns == 3 => {
                if let Some(index) = self.pages[level].focus {
                    self.pending_delete = self.items(&self.pages[level].path)[index].delete;
                    self.retire_clicks();
                }
            }
            Event::Key(0x26 | 0x28) if self.pages[level].layout.columns == 3 => {
                self.gallery_key(
                    level,
                    if matches!(event, Event::Key(0x26)) {
                        -3
                    } else {
                        3
                    },
                )?;
            }
            Event::Key(0x25 | 0x27) if self.pages[level].layout.columns == 3 => {
                self.gallery_key(
                    level,
                    if matches!(event, Event::Key(0x25)) {
                        -1
                    } else {
                        1
                    },
                )?;
            }
            Event::Key(0x26) => self.navigate(level, -1)?,
            Event::Key(0x28) => self.navigate(level, 1)?,
            Event::Key(0x0d | 0x20 | 0x27) => {
                if let Some(index) = self.pages[level].focus {
                    if matches!(event, Event::Key(0x27)) {
                        self.expand(level, index)?;
                    } else {
                        self.activate(level, index)?;
                    }
                    if !self.closed && self.pages.len() > level + 1 {
                        self.navigate(level + 1, 1)?;
                    }
                }
            }
            Event::Key(0x25 | 0x1b) => {
                if level > 0 {
                    self.pages.truncate(level);
                } else if matches!(event, Event::Key(0x1b)) {
                    self.cancel();
                }
            }
            Event::Wheel(delta) => {
                let mut lines = 3u32;
                unsafe {
                    let _ = SystemParametersInfoW(
                        SPI_GETWHEELSCROLLLINES,
                        0,
                        Some((&mut lines as *mut u32).cast()),
                        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
                    );
                }
                let count = self.items(&self.pages[level].path).len();
                self.pages.truncate(level + 1);
                let page = &mut self.pages[level];
                page.panel.set_delete_hover(None);
                page.delete_pressed = None;
                page.wheel += i32::from(delta);
                let notches = page.wheel / 120;
                page.wheel %= 120;
                let step = if lines == u32::MAX {
                    (page.visible / page.layout.columns) as i64
                } else {
                    i64::from(lines)
                };
                let first = (page.first as i64
                    - i64::from(notches) * step * page.layout.columns as i64)
                    .clamp(0, page.layout.max_first(count, page.visible) as i64)
                    as usize;
                if first != page.first {
                    page.first = first;
                    page.focus = None;
                    page.pressed = None;
                    self.refresh(level)?;
                }
            }
            Event::Cancel | Event::Dpi => self.cancel(), // Close safely on DPI changes, then rebuild fonts/layout.
            _ => {}
        }
        self.sync_accessibility();
        Ok(())
    }
}
