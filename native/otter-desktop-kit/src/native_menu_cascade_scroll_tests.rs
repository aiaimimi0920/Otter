//! Real-panel scrolling and click isolation. Pixel geometry is tested in media.
use super::*;
use windows::core::w;
struct Owner(HWND);
impl Owner {
    fn new() -> Self {
        Self(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("scroll test"),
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
fn tree() -> Vec<Item> {
    (0..40)
        .map(|id| Item {
            command: id,
            label: format!("条目 {id}"),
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
        })
        .collect()
}
#[test]
fn thumb_drag_clamps_and_release_never_activates_a_row() {
    let owner = Owner::new();
    let mut menu = Cascade::open(owner.0, tree(), POINT { x: 30, y: 30 }).unwrap();
    let bar = menu.bar(0).unwrap();
    menu.event(0, Event::Down(bar.track.left, bar.thumb.top))
        .unwrap();
    assert_eq!(menu.dragging(), Some(0));
    menu.event(0, Event::Move(-1000, i32::MAX)).unwrap();
    assert_eq!(menu.pages[0].first, 40 - menu.pages[0].visible);
    menu.event(0, Event::Up(5, 5)).unwrap();
    assert!(menu.dragging().is_none());
    assert!(menu.take_command().is_none());
    let expected = menu.pages[0].first;
    menu.event(0, Event::Down(5, 5)).unwrap();
    menu.event(0, Event::Up(5, 5)).unwrap();
    assert_eq!(menu.take_command(), Some(expected));
}
#[test]
fn track_pages_and_keyboard_ends_drag_without_stale_click() {
    let owner = Owner::new();
    let mut menu = Cascade::open(owner.0, tree(), POINT { x: 30, y: 30 }).unwrap();
    let bar = menu.bar(0).unwrap();
    menu.event(0, Event::Down(bar.track.left, bar.track.bottom - 1))
        .unwrap();
    assert_eq!(menu.pages[0].first, menu.pages[0].visible);
    let bar = menu.bar(0).unwrap();
    menu.event(0, Event::Down(bar.track.left, bar.thumb.top))
        .unwrap();
    assert_eq!(menu.dragging(), Some(0));
    menu.key(0x28).unwrap();
    assert!(menu.dragging().is_none());
    menu.event(0, Event::Up(5, 5)).unwrap();
    assert!(menu.take_command().is_none());
}
