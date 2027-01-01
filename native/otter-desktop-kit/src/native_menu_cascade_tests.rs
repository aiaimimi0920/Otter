//! Real cascade HWNDs/navigation messages; no business-document mutation or clipboard reads.
#[path = "native_menu_gallery_tests.rs"]
mod gallery;
#[path = "native_menu_uia_client_tests.rs"]
mod uia_client;
use super::*;
use windows::core::w;
struct Owner(HWND);
impl Owner {
    fn new() -> Self {
        Self(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("cascade test"),
                WS_OVERLAPPED,
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        })
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
fn item(id: usize) -> Item {
    Item {
        command: id,
        label: format!("命令 {id}"),
        enabled: true,
        checked: false,
        radio: false,
        default: false,
        separator: false,
        children: None,
        delete: None,
        preview: None,
        thumbnail: None,
        accent: None,
    }
}

#[test]
fn tray_diagonal_aim_preserves_child_until_entry_or_timeout() {
    use std::time::{Duration, Instant};
    let owner = Owner::new();
    let mut parent = item(1);
    parent.children = Some(vec![item(42), item(43), item(44), item(45)]);
    let mut menu = Cascade::open_with_tray_mode(
        owner.0,
        vec![parent, item(2)],
        POINT { x: 100, y: 100 },
        true,
    )
    .unwrap();
    let width = menu.content_width(0);
    let first = menu.pages[0].layout.rect(0, width);
    let next = menu.pages[0].layout.rect(1, width);
    let start = Event::Move(width / 4, (first.top + first.bottom) / 2);
    let across = Event::Move(width * 3 / 4, next.top + 2);
    menu.event(0, start).unwrap();
    assert_eq!(menu.pages.len(), 2);
    menu.event(0, across).unwrap();
    assert_eq!(menu.pages.len(), 2);
    menu.event(1, Event::Move(10, 10)).unwrap();
    menu.expire_aim(Instant::now() + Duration::from_secs(1))
        .unwrap();
    assert_eq!(menu.pages.len(), 2);
    assert_eq!(menu.pages[1].focus, Some(0));
    menu.event(0, start).unwrap();
    menu.event(0, across).unwrap();
    let since = menu.aim.pending.unwrap().0;
    menu.expire_aim(since + Duration::from_millis(119)).unwrap();
    assert_eq!(menu.pages.len(), 2);
    menu.expire_aim(since + Duration::from_millis(120)).unwrap();
    assert_eq!(menu.pages.len(), 1);
    assert_eq!(menu.pages[0].focus, Some(1));
    menu.event(0, start).unwrap();
    menu.event(0, Event::Move(width / 4, next.top + 2)).unwrap();
    assert_eq!(menu.pages.len(), 1);
}

#[test]
fn tray_aim_wedge_mirrors_for_left_opening_submenus() {
    let left = RECT {
        left: -100,
        right: 0,
        top: -150,
        bottom: 50,
    };
    for (x, y, expected) in [
        (30, -60, true),
        (30, 48, false),
        (80, -10, false),
        (90, 0, false),
    ] {
        assert_eq!(
            input::toward_child(POINT { x: 80, y: 0 }, POINT { x, y }, left),
            expected,
            "{x},{y}"
        );
    }
}

#[test]
fn hover_opens_real_child_and_keyboard_returns_command_after_cleanup() {
    let owner = Owner::new();
    let mut parent = item(1);
    parent.children = Some(vec![item(42)]);
    let mut menu = Cascade::open(owner.0, vec![parent], POINT { x: 30, y: 30 }).unwrap();
    menu.event(0, Event::Move(10, 10)).unwrap();
    assert_eq!(menu.pages.len(), 2);
    let handles: Vec<_> = menu
        .pages
        .iter()
        .map(|page| page.panel.handle().unwrap())
        .collect();
    menu.key(0x28).unwrap();
    menu.key(0x0d).unwrap();
    assert!(menu.closed());
    assert_eq!(menu.take_command(), Some(42));
    assert!(menu.take_command().is_none());
    for hwnd in handles {
        assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
    }
}
#[test]
fn keyboard_skips_disabled_separator_and_reveals_offscreen_rows() {
    let owner = Owner::new();
    let mut items: Vec<_> = (0..40).map(item).collect();
    items[0].enabled = false;
    items[1].separator = true;
    let mut menu = Cascade::open(owner.0, items, POINT { x: 30, y: 30 }).unwrap();
    menu.key(0x28).unwrap();
    assert_eq!(menu.pages[0].focus, Some(2));
    for _ in 0..20 {
        menu.key(0x28).unwrap();
    }
    let page = &menu.pages[0];
    assert!(page.first > 0);
    assert_eq!(page.focus, Some(22));
    assert!((page.first..page.first + page.visible).contains(&22));
    menu.key(0x0d).unwrap();
    assert_eq!(menu.take_command(), Some(22));
}
#[test]
fn mismatched_click_and_owner_destruction_never_return_command() {
    let owner = Owner::new();
    let mut menu = Cascade::open(owner.0, vec![item(1), item(2)], POINT { x: 30, y: 30 }).unwrap();
    menu.event(0, Event::Down(10, 1)).unwrap();
    menu.event(0, Event::Up(10, menu.row + 1)).unwrap();
    assert!(menu.take_command().is_none());
    menu.key(0x28).unwrap();
    drop(owner);
    menu.key(0x0d).unwrap();
    menu.poll().unwrap();
    assert!(menu.closed());
    assert!(menu.take_command().is_none());
}

#[test]
fn right_focuses_first_enabled_child_left_restores_parent_and_escape_closes() {
    let owner = Owner::new();
    let mut disabled = item(40);
    disabled.enabled = false;
    let mut parent = item(1);
    parent.children = Some(vec![disabled, item(42)]);
    let mut menu = Cascade::open(owner.0, vec![parent], POINT { x: 30, y: 30 }).unwrap();
    menu.key(0x28).unwrap();
    menu.key(0x27).unwrap();
    assert_eq!(menu.pages[1].focus, Some(1));
    menu.key(0x25).unwrap();
    assert_eq!(menu.pages.len(), 1);
    assert_eq!(menu.pages[0].focus, Some(0));
    menu.key(0x1b).unwrap();
    assert!(menu.closed());
    assert!(menu.take_command().is_none());
}

#[test]
fn accessibility_requests_use_existing_cascade_and_revoke_after_close() {
    use crate::native_menu::accessibility::Action;
    let owner = Owner::new();
    let mut parent = item(1);
    parent.children = Some(vec![item(42)]);
    let mut menu = Cascade::open(owner.0, vec![parent], POINT { x: 30, y: 30 }).unwrap();
    let parent = menu.pages[0].panel.accessibility_nodes().remove(0);
    parent.enqueue(Action::Expand).unwrap();
    menu.poll().unwrap();
    assert_eq!(menu.pages.len(), 2);
    assert!(parent.read().unwrap().expanded);
    assert!(menu.take_command().is_none());
    let leaf = menu.pages[1].panel.accessibility_nodes().remove(0);
    leaf.enqueue(Action::Invoke).unwrap();
    assert!(menu.take_command().is_none()); // Queueing does not mean business execution.
    menu.poll().unwrap();
    assert!(menu.closed());
    assert_eq!(menu.take_command(), Some(42));
    assert!(leaf.read().is_none());
}

#[test]
fn accessibility_commit_tracks_same_depth_refresh_and_child_only_collapse() {
    use crate::native_menu::accessibility::{Action, Rejected};
    let owner = Owner::new();
    let mut parent = item(1);
    parent.children = Some(vec![item(42)]);
    let mut menu = Cascade::open(owner.0, vec![parent, item(2)], POINT { x: 30, y: 30 }).unwrap();
    assert_eq!(menu.accessibility_pages.get(), Some(1));
    let root = menu.pages[0].panel.accessibility_nodes();
    root[0].enqueue(Action::Focus).unwrap();
    menu.poll().unwrap();
    assert_eq!(menu.pages[0].focus, Some(0));
    root[0].enqueue(Action::Expand).unwrap();
    menu.poll().unwrap();
    let child = root[0].child().unwrap();
    let child_row = child.node(0).unwrap();
    child_row.enqueue(Action::Focus).unwrap();
    menu.poll().unwrap();
    assert!(child.focused().unwrap().1.read().unwrap().focused);
    assert!(!root[0].read().unwrap().focused);
    assert_eq!(menu.accessibility_pages.get(), Some(2));
    menu.poll().unwrap();
    root[0].enqueue(Action::Collapse).unwrap();
    menu.poll().unwrap();
    assert_eq!(menu.pages.len(), 1);
    assert_eq!(menu.accessibility_pages.get(), Some(1));
    assert!(root[0].child().is_none());
    assert!(root[0].read().unwrap().focused);
    assert!(!root[0].read().unwrap().expanded);
    assert!(menu.take_command().is_none());
    assert_eq!(
        child_row.enqueue(Action::Invoke),
        Err(Rejected::Unavailable)
    );
    root[1].enqueue(Action::Focus).unwrap();
    root[1].enqueue(Action::Invoke).unwrap();
    menu.poll().unwrap();
    assert_eq!(menu.take_command(), Some(2));
}

#[test]
fn accessibility_visible_slot_cannot_target_a_different_row_after_scroll() {
    use crate::native_menu::accessibility::{Action, Rejected};
    let owner = Owner::new();
    let mut menu =
        Cascade::open(owner.0, (0..40).map(item).collect(), POINT { x: 30, y: 30 }).unwrap();
    let stale = menu.pages[0].panel.accessibility_nodes().remove(0);
    stale.enqueue(Action::Invoke).unwrap();
    for _ in 0..=menu.pages[0].visible {
        menu.key(0x28).unwrap();
    }
    assert!(menu.pages[0].first > 0);
    assert!(stale.read().is_none());
    assert_eq!(stale.enqueue(Action::Invoke), Err(Rejected::Unavailable));
    menu.poll().unwrap();
    assert!(menu.take_command().is_none());
    let first = menu.pages[0].first;
    menu.pages[0].panel.accessibility_nodes()[0]
        .enqueue(Action::Invoke)
        .unwrap();
    menu.poll().unwrap();
    assert_eq!(menu.take_command(), Some(first));
}
