//! Real child messages, selected indicator pixels and update counts, not a timing threshold.
use super::*;
use std::cell::Cell;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel, ReleaseDC,
    SelectObject, HGDIOBJ,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODT_BUTTON};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

#[derive(Default)]
struct Counts {
    freezes: Cell<u32>,
    thaws: Cell<u32>,
    paints: Cell<u32>,
    shows: Cell<u32>,
    text: Cell<u32>,
    premature: Cell<bool>,
    close: Cell<*const State>,
}

unsafe extern "system" fn observe(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let c = &*(data as *const Counts);
    let bump = |n: &Cell<u32>| n.set(n.get() + 1);
    match msg {
        WM_SETREDRAW if wp.0 == 0 => {
            bump(&c.freezes);
            if let Some(state) = c.close.take().as_ref() {
                settings::close(state);
            }
        }
        WM_SETREDRAW => bump(&c.thaws),
        WM_PAINT => {
            bump(&c.paints);
            if c.freezes.get() != c.thaws.get() {
                c.premature.set(true);
            }
        }
        WM_SHOWWINDOW if wp.0 != 0 => bump(&c.shows),
        WM_WINDOWPOSCHANGING
            if lp.0 != 0 && (*(lp.0 as *const WINDOWPOS)).flags.contains(SWP_SHOWWINDOW) =>
        {
            bump(&c.shows)
        }
        WM_SETTEXT => bump(&c.text),
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

struct Watch(HWND, Box<Counts>);
impl Watch {
    unsafe fn new(hwnd: HWND) -> Self {
        let c = Box::<Counts>::default();
        SetWindowSubclass(hwnd, Some(observe), 707, &*c as *const _ as usize)
            .ok()
            .unwrap();
        Self(hwnd, c)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.0, Some(observe), 707);
        }
    }
}

unsafe fn highlighted(button: HWND) -> bool {
    let mut rect = RECT::default();
    GetClientRect(button, &mut rect).unwrap();
    let vp = GetParent(button).unwrap();
    let screen = GetDC(Some(button));
    let dc = CreateCompatibleDC(Some(screen));
    let bmp = CreateCompatibleBitmap(screen, rect.right, rect.bottom);
    let old = SelectObject(dc, HGDIOBJ(bmp.0));
    let item = DRAWITEMSTRUCT {
        CtlType: ODT_BUTTON,
        CtlID: GetDlgCtrlID(button) as u32,
        hwndItem: button,
        hDC: dc,
        rcItem: rect,
        ..Default::default()
    };
    SendMessageW(
        vp,
        WM_DRAWITEM,
        Some(WPARAM(item.CtlID as usize)),
        Some(LPARAM(&item as *const _ as isize)),
    );
    // Sample the selected face beside the icon, not a one-pixel underline.
    let color = GetPixel(dc, rect.right / 5, rect.bottom / 2);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(dc);
    ReleaseDC(Some(button), screen);
    color.0 == 0x232d21u32.swap_bytes() >> 8
}

// Include synchronous activation before BN_CLICKED and post-dispatch refresh.
unsafe fn click(f: &Fixture, button: HWND) -> u32 {
    let start = settings::REFRESHES.get();
    SendMessageW(button, BM_CLICK, None, None);
    let mut msg = MSG::default();
    assert!(PeekMessageW(
        &mut msg,
        Some(f.owner.0),
        tool_panel::EXECUTE,
        tool_panel::EXECUTE,
        PM_REMOVE
    )
    .as_bool());
    assert_eq!(msg.lParam.0, neuro_mini_ui::PANEL);
    assert_eq!(msg.wParam.0 * 4, GetDlgCtrlID(button) as usize);
    DispatchMessageW(&msg);
    settings::REFRESHES.get() - start
}

#[test]
fn pin_settings_tabs_commit_one_frame_and_restore_every_control() {
    unsafe {
        let f = Fixture::new();
        let root = open(&f);
        let common = field(root, settings::TAB_SETTINGS);
        let layers = field(root, settings::TAB_LAYERS);
        let node = field(root, settings::TAB_NODE);
        let viewport = GetParent(common).unwrap();
        let width = field(root, settings::WIDTH);
        let lock = GetDlgItem(Some(viewport), 0x4f4c).unwrap();
        let mut initial = RECT::default();
        GetWindowRect(root, &mut initial).unwrap();
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(root) as i32;
        assert_eq!(initial.right - initial.left, (164 * dpi + 48) / 96);
        let check = |active_btn: HWND| {
            let mut bounds = RECT::default();
            GetWindowRect(root, &mut bounds).unwrap();
            assert_eq!(bounds, initial);
            for h in [root, viewport] {
                assert_ne!(GetWindowLongW(h, GWL_STYLE) as u32 & WS_CLIPCHILDREN.0, 0);
            }
            for h in [common, layers, node] {
                assert!(IsWindowVisible(h).as_bool() && IsWindowEnabled(h).as_bool());
                assert_eq!(highlighted(h), h == active_btn);
            }
        };
        check(common);
        // Focus hand-off can emit these even when the test desktop has no active IME.
        let before_ime = settings::REFRESHES.get();
        SendMessageW(f.owner.0, WM_IME_SETCONTEXT, Some(WPARAM(0)), None);
        SendMessageW(f.owner.0, WM_IME_NOTIFY, Some(WPARAM(1)), None);
        assert_eq!(settings::REFRESHES.get(), before_ime);
        crate::desktop::strip_theme::samples::check(viewport, "pin", || {
            check(common);
            assert_eq!(field(root, settings::WIDTH), width);
            assert_eq!(GetDlgItem(Some(viewport), 0x4f4c).unwrap(), lock);
        });
        let mut controls = Vec::new();
        let mut next = GetWindow(viewport, GW_CHILD).ok();
        while let Some(h) = next {
            if h != common && h != layers && h != node {
                assert!(IsWindowVisible(h).as_bool());
                controls.push(Watch::new(h));
            }
            next = GetWindow(h, GW_HWNDNEXT).ok();
        }
        assert!(controls.iter().any(|w| w.0 == lock));
        let shell = [Watch::new(root), Watch::new(viewport)];
        let captions = [Watch::new(common), Watch::new(layers), Watch::new(node)];
        let scans = crate::desktop::property_panel_captions::SCANS.get();
        let cycle = [layers, node, common, node, layers, common];
        for (idx, &tab) in cycle.iter().enumerate() {
            let n = (idx + 1) as u32;
            let on_common = tab == common;
            let on_layers = tab == layers;
            let on_node = tab == node;
            let paints = tree_view::PAINTS.get();
            for w in &controls {
                w.1.shows.set(0);
                w.1.text.set(0);
            }
            let refreshes = click(&f, tab);
            check(tab);
            if let Some(tree) = tree_view::tree_window(root) {
                assert_eq!(IsWindowVisible(tree).as_bool(), on_layers);
            }
            if let Some(node_hwnd) = crate::desktop::pin_node_inspector_view::node_window(root) {
                assert_eq!(IsWindowVisible(node_hwnd).as_bool(), on_node);
            }
            assert_eq!(tree_view::PAINTS.get() - paints, usize::from(on_layers));
            for tab_w in &captions {
                assert_eq!(tab_w.1.text.get(), 0, "unchanged captions");
            }
            assert_eq!(
                crate::desktop::property_panel_captions::SCANS.get(),
                scans,
                "unchanged sidebar should use its caption cache"
            );
            for w in &shell {
                assert_eq!((w.1.freezes.get(), w.1.thaws.get()), (n, n));
                assert!(!w.1.premature.get());
                assert_eq!(w.1.paints.get(), n, "container {:?}", w.0);
            }
            for w in &controls {
                assert_eq!(
                    IsWindowVisible(w.0).as_bool(),
                    on_common,
                    "control {:?}",
                    w.0
                );
                if !on_common {
                    assert_eq!(w.1.shows.get(), 0, "intermediate show {:?}", w.0);
                    assert_eq!(w.1.text.get(), 0, "hidden field {:?}", w.0);
                }
            }
            // Re-clicking the selected tab must not publish another frame.
            assert_eq!(refreshes, 1, "switch {n}");
            assert_eq!(click(&f, tab), 0);
        }
        assert!(IsWindowEnabled(width).as_bool() && IsWindowEnabled(lock).as_bool());
        let locked = f.state.opacity_floor_locked.get();
        SendMessageW(lock, BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(f.state.opacity_floor_locked.get(), !locked);
        let before = history::frame(f.owner.0).unwrap();
        enter(&f, width, "456");
        dispatch(&f);
        assert_eq!(
            history::frame(f.owner.0).unwrap(),
            crate::desktop::pin_settings_geometry::width(
                before,
                456,
                GetDpiForWindow(f.owner.0).max(96)
            )
            .unwrap()
        );
        assert!(f.state.error.borrow().is_none());

        // Reopening a cached Layers tree must keep fields hidden even after
        // a value change that makes mini-ui relayout the underlying fields.
        settings::open_layers(f.owner.0, &f.state).unwrap();
        settings::close(&f.state);
        f.state.canvas.borrow_mut().window_opacity = 0.63;
        settings::open_layers(f.owner.0, &f.state).unwrap();
        assert!(IsWindowVisible(tree_view::tree_window(root).unwrap()).as_bool());
        assert!(!IsWindowVisible(width).as_bool());
        assert!(!IsWindowVisible(lock).as_bool());

        // Force a synchronous close between the two freezes. The guard must
        // thaw both containers without resurrecting the dismissed panel.
        shell[1].1.close.set(&*f.state);
        assert_eq!(click(&f, common), 0);
        assert!(!settings::is_open(&f.state));
        assert!(!IsWindowVisible(root).as_bool());
        for w in &shell {
            assert_eq!(w.1.freezes.get(), w.1.thaws.get());
        }
    }
}

#[test]
fn pin_settings_inactive_toggles_have_no_static_corner_dot() {
    unsafe {
        let f = Fixture::new();
        let root = open(&f);
        let flip_toggle = field(root, settings::FLIP_X);
        let rot_trigger = field(root, settings::ROTATE_CCW);
        let vp = GetParent(flip_toggle).unwrap();
        let sample = |parent: HWND, btn: HWND, x: i32, y: i32| -> u32 {
            let mut rc = RECT::default();
            GetClientRect(btn, &mut rc).unwrap();
            let screen = GetDC(Some(btn));
            let dc = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, rc.right, rc.bottom);
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            let item = DRAWITEMSTRUCT {
                CtlType: ODT_BUTTON,
                CtlID: GetDlgCtrlID(btn) as u32,
                hwndItem: btn,
                hDC: dc,
                rcItem: rc,
                ..Default::default()
            };
            SendMessageW(
                parent,
                WM_DRAWITEM,
                Some(WPARAM(item.CtlID as usize)),
                Some(LPARAM(&item as *const _ as isize)),
            );
            let px = GetPixel(dc, x, y).0;
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            ReleaseDC(Some(btn), screen);
            ((px & 0xff) << 16) | (px & 0xff00) | ((px >> 16) & 0xff)
        };
        let mut t_rc = RECT::default();
        GetClientRect(flip_toggle, &mut t_rc).unwrap();
        let s = GetDpiForWindow(flip_toggle).max(96) as f32 / 96.0;
        let dot_x = (t_rc.right as f32 - 4.4 * s).round() as i32;
        let dot_y = (4.4 * s).round() as i32;
        let toggle_dot_off = sample(vp, flip_toggle, dot_x, dot_y);
        {
            let c = crate::desktop::strip_theme::current().colors();
            // Disabled controls use the low surface. Compare to a matching action
            // and the mirrored corner so a check marker cannot hide in either state.
            assert!(toggle_dot_off == c.panel || toggle_dot_off == c.low);
            assert_eq!(
                sample(vp, flip_toggle, t_rc.right - 1 - dot_x, dot_y),
                toggle_dot_off
            );
            assert_eq!(sample(vp, rot_trigger, dot_x, dot_y), toggle_dot_off);
        }
    }
}
