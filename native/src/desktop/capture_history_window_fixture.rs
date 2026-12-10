//! Shared isolated HWND, input, and preview fixtures for the capture history grid.
use super::*;
use windows::{
    core::BOOL,
    Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
};

pub(super) struct MoveProbe {
    child: HWND,
    pub(super) moves: Cell<usize>,
}
impl MoveProbe {
    pub(super) unsafe fn new(child: HWND) -> Box<Self> {
        let probe = Box::new(Self {
            child,
            moves: Cell::new(0),
        });
        assert!(SetWindowSubclass(
            child,
            Some(observe_move),
            1,
            &*probe as *const Self as usize
        )
        .as_bool());
        probe
    }
}
impl Drop for MoveProbe {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.child, Some(observe_move), 1);
        }
    }
}
unsafe extern "system" fn observe_move(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        let probe = &*(data as *const MoveProbe);
        probe.moves.set(probe.moves.get() + 1);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) unsafe fn child_windows(hwnd: HWND) -> Vec<HWND> {
    unsafe extern "system" fn visit(child: HWND, param: LPARAM) -> BOOL {
        (&mut *(param.0 as *mut Vec<HWND>)).push(child);
        BOOL(1)
    }
    let mut list = Vec::new();
    let _ = EnumChildWindows(
        Some(hwnd),
        Some(visit),
        LPARAM(&mut list as *mut _ as isize),
    );
    list
}

pub(super) unsafe fn assert_search_is_only_child(hwnd: HWND) -> HWND {
    let edit = GetDlgItem(Some(hwnd), search::ID as i32).unwrap();
    assert_eq!(child_windows(hwnd), [edit]);
    let mut class = [0; 8];
    let len = GetClassNameW(edit, &mut class) as usize;
    assert!(String::from_utf16_lossy(&class[..len]).eq_ignore_ascii_case("Edit"));
    edit
}

pub(super) unsafe fn caption(hwnd: HWND) -> String {
    let mut text = [0u16; 128];
    let len = GetWindowTextW(hwnd, &mut text) as usize;
    String::from_utf16(&text[..len]).unwrap()
}

pub(super) unsafe fn make_source() -> crate::desktop::Window {
    crate::desktop::Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("history fixture"),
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
        .unwrap(),
    )
}

pub(super) unsafe fn click_rect(hwnd: HWND, rc: RECT) {
    let x = ((rc.left + rc.right) / 2) as isize;
    let y = ((rc.top + rc.bottom) / 2) as isize;
    let lp = Some(LPARAM((x & 0xFFFF) | ((y & 0xFFFF) << 16)));
    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), lp);
    SendMessageW(hwnd, WM_LBUTTONUP, None, lp);
}

pub(super) unsafe fn wheel(hwnd: HWND, delta: i16) {
    SendMessageW(
        hwnd,
        WM_MOUSEWHEEL,
        Some(WPARAM((delta as u16 as usize) << 16)),
        None,
    );
}

pub(super) struct RestoreKeys([u8; 256]);
impl Drop for RestoreKeys {
    fn drop(&mut self) {
        unsafe {
            let _ = SetKeyboardState(&self.0);
        }
    }
}
pub(super) unsafe fn clear_keys() -> (RestoreKeys, [u8; 256]) {
    let mut saved = [0u8; 256];
    GetKeyboardState(&mut saved).unwrap();
    let keys = [0u8; 256];
    SetKeyboardState(&keys).unwrap();
    (RestoreKeys(saved), keys)
}
pub(super) unsafe fn decode_all(shared: &Shared) {
    let data = shared.borrow().data.clone();
    let batch = shared.borrow().previews.batch(&data);
    if let Some(batch) = batch {
        let decoded = batch.decode();
        shared.borrow_mut().previews.publish(decoded, &data);
    }
}

pub(super) fn sample_image(w: u32, h: u32, bgra: [u8; 4]) -> crate::image_decode::Image {
    crate::image_decode::Image {
        width: w,
        height: h,
        pixels: bgra.repeat((w * h) as usize).into(),
    }
}

pub(super) fn origin(id: &str) -> Origin {
    Origin {
        unit: crate::workspace_id::UnitId::parse(id).unwrap(),
        lifetime: Default::default(),
    }
}

pub(super) fn screenshot(view: &Shared, id: &str, image: &crate::image_decode::Image, at: u64) {
    let entry = crate::capture_history::image::capture(id.to_owned(), image, at).unwrap();
    view.borrow_mut().screenshot(entry);
}
