//! Cascade controller for owned menu panels; returns only command IDs, while callers retain business authorization.
use super::{
    panel::{Event, Panel, Row},
    Item,
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::{Error, Result};
#[cfg(test)]
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
#[path = "native_menu_gallery_interaction.rs"]
mod gallery;
#[path = "native_menu_cascade_geometry.rs"]
mod geometry;
#[path = "native_menu_cascade_input.rs"]
mod input;
#[path = "native_menu_mnemonic.rs"]
mod mnemonic;
#[path = "native_menu_modal.rs"]
mod modal;
#[path = "native_menu_navigation.rs"]
mod navigation;
#[path = "native_menu_cascade_scroll.rs"]
mod scroll;
#[path = "native_menu_side_edit.rs"]
pub mod side_edit;
#[path = "native_menu_cascade_update.rs"]
mod update;
#[cfg(any(test, feature = "test-support"))]
pub use modal::{run_auto_width, COMPACT_REQUEST};
pub use modal::{
    track, track_auto_width, track_compact, track_hmenu, track_live, track_slim, track_tray,
    track_tray_live,
};

struct Page {
    delete_pressed: Option<usize>,
    layout: super::layout::Layout,
    path: Vec<usize>,
    panel: Panel,
    bounds: RECT,
    first: usize,
    visible: usize,
    focus: Option<usize>,
    pressed: Option<usize>,
    wheel: i32,
    drag: Option<(i32, usize)>,
}
/// A business-owned side panel. Mouse capture stays with the root even during native text entry.
#[derive(Default)]
pub struct SidePanel {
    pub commands: std::ops::Range<usize>,
    pub anchor: Option<(usize, RECT)>,
    pub bounds: Option<RECT>,
    pub events: std::collections::VecDeque<(u32, usize, POINT)>,
    pub dragging: bool,
    edit: Option<(HWND, HWND)>,
}
impl SidePanel {
    pub(super) fn push(&mut self, msg: u32, w: usize, p: POINT) {
        if msg == WM_MOUSEMOVE && matches!(self.events.back(), Some((WM_MOUSEMOVE, _, _))) {
            self.events.pop_back();
        }
        if self.events.len() < 64 {
            self.events.push_back((msg, w, p));
        }
    }
    pub fn clear(&mut self) {
        self.release_edit();
        self.anchor = None;
        self.bounds = None;
        self.events.clear();
        self.dragging = false;
    }
}
pub struct Cascade {
    aim: input::Aim,
    pub side: SidePanel,
    preview: Option<gallery::PreviewWindow>,
    pending_delete: Option<usize>,
    galleries: std::collections::HashMap<usize, Vec<Item>>,
    tree: Vec<Item>,
    pages: Vec<Page>,
    accessibility_pages: std::cell::Cell<Option<usize>>,
    owner: HWND,
    tray_mode: bool,
    slim: bool,
    row: i32,
    width: i32,
    gallery_width: i32,
    closed: bool,
    command: Option<usize>,
    pending_surrogate: Option<u16>,
    navigation: navigation::State,
}
impl Cascade {
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_root(&self) -> Result<HWND> {
        self.pages[0].panel.handle()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_open_compact(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Self> {
        Self::open(owner, tree, point)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_open_slim(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Self> {
        Self::open_sized_with(owner, tree, point, false, 0, true)
    }
    pub fn open(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Self> {
        Self::open_with_tray_mode(owner, tree, point, false)
    }
    fn open_with_tray_mode(
        owner: HWND,
        tree: Vec<Item>,
        point: POINT,
        tray_mode: bool,
    ) -> Result<Self> {
        Self::open_sized_with(owner, tree, point, tray_mode, 120, false)
    }
    fn open_sized_with(
        owner: HWND,
        tree: Vec<Item>,
        point: POINT,
        tray_mode: bool,
        width: u32,
        slim: bool,
    ) -> Result<Self> {
        super::model::validate(&tree, None)?;
        let dpi = unsafe { GetDpiForWindow(owner) }.clamp(48, 768);
        let row_dip = if slim { 24 } else { 28 };
        let mut this = Self {
            aim: Default::default(),
            side: Default::default(),
            preview: None,
            pending_delete: None,
            galleries: Default::default(),
            tree,
            pages: Vec::new(),
            accessibility_pages: Default::default(),
            owner,
            tray_mode,
            slim,
            row: ((row_dip * dpi) / 96) as i32,
            width: (width.min(120) * dpi / 96) as i32,
            gallery_width: (248 * dpi / 96) as i32,
            closed: false,
            command: None,
            pending_surrogate: None,
            navigation: Default::default(),
        };
        this.add(
            Vec::new(),
            RECT {
                left: point.x,
                right: point.x,
                top: point.y,
                bottom: point.y,
            },
        )?;
        Ok(this)
    }
    fn items(&self, path: &[usize]) -> &[Item] {
        let mut items = self.tree.as_slice();
        for (depth, &index) in path.iter().enumerate() {
            items = if depth == 0 {
                self.galleries
                    .get(&index)
                    .map(Vec::as_slice)
                    .unwrap_or_else(|| items[index].children.as_deref().unwrap_or(&[]))
            } else {
                items[index].children.as_deref().unwrap_or(&[])
            };
        }
        items
    }
    fn rows(&self, path: &[usize], first: usize, visible: usize, focus: Option<usize>) -> Vec<Row> {
        self.items(path)
            .iter()
            .enumerate()
            .skip(first)
            .take(visible)
            .map(|(index, item)| Row {
                deletable: item.delete.is_some(),
                key: index,
                thumbnail: item.thumbnail.clone(),
                accent: item.accent,
                label: item.label.clone(),
                enabled: item.enabled,
                checked: item.checked,
                submenu: item.children.is_some(),
                separator: item.separator,
                focused: focus == Some(index),
                radio: item.radio,
                default: item.default,
            })
            .collect()
    }
    fn add(&mut self, path: Vec<usize>, anchor: RECT) -> Result<()> {
        if self.pages.len() >= 16 {
            return Err(Error::new(E_INVALIDARG, "Menu nesting limit"));
        }
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !GetMonitorInfoW(
                MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .as_bool()
            {
                return Err(Error::from_win32());
            }
        }
        let work = monitor.rcWork;
        let (layout, visible, size) = self.page_size(&path, work)?;
        // Only tray roots anchor a lower corner to the mouse; child pages still expand sideways from parent-row top edges.
        let alignment = if self.tray_mode && path.is_empty() {
            let horizontal = if i64::from(anchor.right) + i64::from(size.cx) > i64::from(work.right)
            {
                TPM_RIGHTALIGN
            } else {
                TPM_LEFTALIGN
            };
            TPM_BOTTOMALIGN | horizontal
        } else {
            TPM_TOPALIGN
        };
        let mut bounds = RECT::default();
        unsafe {
            CalculatePopupWindowPosition(
                &POINT {
                    x: anchor.right,
                    y: anchor.top,
                },
                &size,
                (TPM_VERTICAL | TPM_WORKAREA | alignment).0,
                Some(&anchor),
                &mut bounds,
            )?;
        }
        let panel = Panel::create(
            self.owner,
            bounds,
            layout.row,
            self.rows(&path, 0, visible, None),
        )?;
        panel.set_layout(
            layout,
            self.items(&path)
                .iter()
                .any(|item| item.thumbnail.is_some()),
        );
        panel.set_slim(self.slim);
        self.pages.push(Page {
            delete_pressed: None,
            layout,
            path,
            panel,
            bounds,
            first: 0,
            visible,
            focus: None,
            pressed: None,
            wheel: 0,
            drag: None,
        });
        let level = self.pages.len() - 1;
        self.refresh(level)?;
        if self.tray_mode {
            // Tray overlays may be topmost; raise only this menu's pages, not hidden business-owner z-order.
            unsafe {
                SetWindowPos(
                    self.pages[level].panel.handle()?,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
            }
        }
        self.pages[level].panel.show()?;
        self.sync_accessibility();
        if self.tray_mode && level == 0 {
            self.pages[level].panel.announce_tray_popup()?;
        }
        Ok(())
    }
    pub fn raise_topmost(&self) {
        if !self.tray_mode {
            return;
        }
        for page in &self.pages {
            if let Ok(hwnd) = page.panel.handle() {
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
            }
        }
    }
    fn refresh(&self, level: usize) -> Result<()> {
        self.refresh_frame(level, false)
    }
    fn refresh_frame(&self, level: usize, fresh: bool) -> Result<()> {
        // After row/focus/viewport generation changes, recommit relationships/notices even if page count is unchanged.
        self.accessibility_pages.set(None);
        let page = &self.pages[level];
        page.panel.set_scroll(
            page.first / page.layout.columns,
            page.visible / page.layout.columns,
            self.items(&page.path).len().div_ceil(page.layout.columns),
        );
        page.panel.update_frame(
            self.rows(&page.path, page.first, page.visible, page.focus),
            self.bar(level),
            fresh,
        )
    }
    fn focus(&mut self, level: usize, index: Option<usize>) -> Result<()> {
        if self.pages[level].focus == index {
            return Ok(());
        }
        if level == 0 {
            self.side.clear();
        }
        self.pages.truncate(level + 1);
        if self.pages[level].layout.columns != 3 {
            self.preview = None;
        }
        self.pages[level].focus = index;
        self.pages[level].pressed = None;
        self.pages[level].delete_pressed = None;
        if let Some(index) = index {
            let page = &mut self.pages[level];
            if index < page.first {
                page.first = page.layout.align(index);
            }
            if index >= page.first + page.visible {
                page.first = page.layout.align(index) + page.layout.columns - page.visible;
            }
        }
        self.refresh(level)
    }
    fn expand(&mut self, level: usize, index: usize) -> Result<()> {
        if self.pages.len() > level + 1 && self.pages[level + 1].path.last() == Some(&index) {
            return Ok(());
        }
        let page = &self.pages[level];
        let item = &self.items(&page.path)[index];
        if !item.enabled || item.separator || item.children.is_none() {
            return Ok(());
        }
        let mut path = page.path.clone();
        path.push(index);
        let rect = page
            .layout
            .rect(index - page.first, self.content_width(level));
        let anchor = RECT {
            left: page.bounds.left + rect.left,
            right: if page.layout.columns == 3 {
                page.bounds.right
            } else {
                page.bounds.left + rect.right
            },
            top: page.bounds.top + rect.top,
            bottom: page.bounds.top + rect.bottom,
        };
        if level == 0 && self.tray_mode {
            if let Some(cmd) = item
                .children
                .as_ref()
                .and_then(|v| v.first())
                .map(|i| i.command)
                .filter(|c| self.side.commands.contains(c))
            {
                self.side.anchor = Some((
                    cmd,
                    RECT {
                        top: anchor.top,
                        ..page.bounds
                    },
                ));
                self.pages.truncate(1);
                return Ok(());
            }
        }
        self.pages.truncate(level + 1);
        self.add(path, anchor)
    }
    pub fn closed(&self) -> bool {
        self.closed
    }
    fn sync_accessibility(&self) {
        // Truncation changes only page count, not necessarily rows; empty polls need no weak-link rebuild/listener query.
        let count = Some(self.pages.len());
        if self.accessibility_pages.replace(count) == count {
            return;
        }
        let active = self.pages.iter().rposition(|page| page.focus.is_some());
        for page in &self.pages {
            page.panel.clear_accessibility_links();
        }
        for (level, page) in self.pages.iter().enumerate() {
            page.panel.set_accessibility_active(active == Some(level));
            if let Some(child) = self.pages.get(level + 1) {
                if let Some(&key) = child.path.last() {
                    page.panel.link_accessibility_child(&child.panel, key);
                }
            }
            page.panel.set_expanded(
                self.pages
                    .get(level + 1)
                    .and_then(|child| child.path.last())
                    .copied(),
            );
        }
        // Notify only after committing all relationships/focus; UIA callbacks must never observe a half-old, half-new tree.
        for page in &self.pages {
            page.panel.notify_accessibility();
        }
    }
    pub fn take_command(&mut self) -> Option<usize> {
        self.command.take()
    }
    pub fn cancel(&mut self) {
        self.aim = Default::default();
        self.preview = None;
        self.pending_delete = None;
        self.navigation.pending = None;
        self.closed = true;
        self.pages.clear();
    }
    /// Outer message loops call after each dispatch; no private business messages or background-content pointers.
    pub fn poll(&mut self) -> Result<()> {
        self.sync_geometry()?;
        self.sync_accessibility();
        if self.closed {
            return Ok(());
        }
        for _ in 0..128 {
            let next = self
                .pages
                .iter()
                .enumerate()
                .find_map(|(level, page)| page.panel.next_event().map(|event| (level, event)))
                .or_else(|| {
                    self.preview.as_ref().and_then(|view| {
                        view.panel.next_event().map(|event| {
                            (
                                view.level,
                                match event {
                                    Event::WheelAt(..) | Event::Cancel | Event::Dpi => event,
                                    _ => Event::PreviewPointer,
                                },
                            )
                        })
                    })
                });
            let Some((level, event)) = next else {
                return self.expire_aim(std::time::Instant::now());
            };
            if let Err(error) = self.event(level, event) {
                self.cancel();
                return Err(error);
            }
            if self.closed || self.navigation.pending.is_some() || self.pending_delete.is_some() {
                return Ok(());
            }
        }
        self.cancel(); // Bounded processing; input overload cannot continue an incomplete gesture.
        Ok(())
    }
    /// Outer menu message loops must route hardware keyboard messages for nonactivating windows here.
    pub fn key(&mut self, key: u32) -> Result<()> {
        self.sync_geometry()?;
        if self.closed || self.pages.is_empty() {
            return Ok(());
        }
        if self.pages.iter().any(|page| !page.panel.alive()) {
            self.cancel();
            return Ok(());
        }
        let result = self.event(self.pages.len() - 1, Event::Key(key));
        if result.is_err() {
            self.cancel();
        }
        result
    }
}

#[cfg(test)]
#[path = "native_menu_cascade_tests.rs"]
mod tests;
