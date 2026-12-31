//! Win32 child HWND hosting Tab 3 (`节点`) inside the shared PinSettings viewport.
use super::{
    capability_parameter_menu::Snapshot as ParamSnapshot,
    parameter_slider::Range,
    parameter_value::Spec,
    pin_node_inspector_layout::{compute_layout, px, HitPart},
    pin_node_inspector_model::{capture, NodeSnapshot},
    State,
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Graphics::Gdi::{CreateFontW, InvalidateRect, ScreenToClient, HFONT};
use windows::Win32::UI::Controls::{
    TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};
use windows::Win32::UI::Shell::{GetWindowSubclass, SetWindowSubclass};

#[path = "pin_node_inspector_proc.rs"]
mod proc;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::desktop) use proc::NODE_PAINTS;

const NODE_SUBCLASS: usize = 0x4f54_4e49;
pub(in crate::desktop) const NODE_CTRL_ID: i32 = 0x4f55;
const NODE_EDIT_ID: i32 = 0x4f56;
pub(super) const CACHED_NODE: windows::core::PCWSTR = w!("Otter.PinSettings.NodeInspector");

pub(super) struct ScrubState {
    pub row_idx: usize,
    pub start_x: i32,
    pub moved: bool,
    pub start_text: String,
    pub latest_text: String,
    pub range: Option<Range>,
    pub start_ratio: f32,
    pub spec: Spec,
    pub params: Rc<ParamSnapshot>,
    pub choice_idx: usize,
}

pub(super) struct NodeHost {
    pub root: HWND,
    pub viewport: HWND,
    pub tab: HWND,
    pub owner: Cell<HWND>,
    pub state_ptr: Cell<*const State>,
    pub edit: Cell<HWND>,
    pub edit_font: Cell<HFONT>,
    pub tooltip: Cell<HWND>,
    pub scroll: Cell<i32>,
    pub scroll_drag: Cell<Option<(i32, i32)>>,
    pub hover: Cell<Option<HitPart>>,
    pub pressed: Cell<Option<HitPart>>,
    pub tracking_leave: Cell<bool>,
    pub committing_edit: Cell<bool>,
    pub editing: RefCell<Option<(usize, Rc<ParamSnapshot>, usize)>>,
    pub scrub: RefCell<Option<ScrubState>>,
    pub snapshot: RefCell<NodeSnapshot>,
}

// Each installed subclass owns one strong reference. Hold another across dispatch,
// including synchronous focus changes and teardown triggered by the parent.
pub(super) unsafe fn retain(raw: usize) -> Rc<NodeHost> {
    let ptr = raw as *const NodeHost;
    Rc::increment_strong_count(ptr);
    Rc::from_raw(ptr)
}

unsafe fn visible_bit(hwnd: HWND) -> bool {
    GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0
}

pub(in crate::desktop) unsafe fn node_window(root: HWND) -> Option<HWND> {
    let hwnd = HWND(GetPropW(root, CACHED_NODE).0);
    (is_node_window(hwnd) && IsChild(root, hwnd).as_bool()).then_some(hwnd)
}

pub(in crate::desktop) unsafe fn is_node_window(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && GetDlgCtrlID(hwnd) == NODE_CTRL_ID
        && GetWindowSubclass(hwnd, Some(proc::node_proc), NODE_SUBCLASS, None).as_bool()
}

pub(in crate::desktop) unsafe fn is_node_edit(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && GetDlgCtrlID(hwnd) == NODE_EDIT_ID
        && GetWindowSubclass(hwnd, Some(proc::edit_proc), proc::EDIT_SUBCLASS, None).as_bool()
}

pub(in crate::desktop) unsafe fn escape(root: HWND) -> bool {
    let Some(hwnd) = node_window(root) else {
        return false;
    };
    let mut ptr = 0usize;
    if !GetWindowSubclass(hwnd, Some(proc::node_proc), NODE_SUBCLASS, Some(&mut ptr)).as_bool()
        || ptr == 0
    {
        return false;
    }
    let host = &*retain(ptr);
    if host.editing.borrow().is_some() {
        proc::commit_inline_edit(host, false);
        return true;
    }
    if GetCapture() == hwnd {
        host.scrub.borrow_mut().take();
        host.pressed.set(None);
        let _ = ReleaseCapture();
        let _ = InvalidateRect(Some(hwnd), None, false);
        return true;
    }
    false
}

pub(in crate::desktop) unsafe fn hide_if_present(root: HWND) {
    if let Some(hwnd) = node_window(root) {
        let mut ptr = 0usize;
        if GetWindowSubclass(hwnd, Some(proc::node_proc), NODE_SUBCLASS, Some(&mut ptr)).as_bool()
            && ptr != 0
        {
            proc::commit_inline_edit(&retain(ptr), true);
        }
    }
}

pub(in crate::desktop) unsafe fn sync(root: HWND, owner: HWND, state: &State) -> Result<()> {
    let cached = node_window(root).and_then(|hwnd| {
        let mut ptr = 0;
        if !GetWindowSubclass(hwnd, Some(proc::node_proc), NODE_SUBCLASS, Some(&mut ptr)).as_bool()
            || ptr == 0
        {
            return None;
        }
        let host = &*retain(ptr);
        (IsChild(root, host.viewport).as_bool() && IsChild(host.viewport, host.tab).as_bool())
            .then_some((host.tab, host.viewport))
    });
    let Some((tab_hwnd, viewport)) = cached.or_else(|| {
        let tab = super::pin_layer_tree_view::find_ctrl(
            root,
            i32::from(super::pin_settings::TAB_SETTINGS) * 4,
        )?;
        Some((tab, GetParent(tab).ok()?))
    }) else {
        return Err(Error::new(E_HANDLE, "Missing settings viewport"));
    };
    let dpi = GetDpiForWindow(owner).max(96);

    let mut panel = HWND(GetPropW(root, CACHED_NODE).0);
    if !is_node_window(panel) || !IsChild(viewport, panel).as_bool() {
        let created = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WS_CHILD
                | WS_CLIPSIBLINGS
                | WS_CLIPCHILDREN
                | WINDOW_STYLE(windows::Win32::System::SystemServices::SS_NOTIFY.0),
            0,
            0,
            10,
            10,
            Some(viewport),
            Some(HMENU(NODE_CTRL_ID as *mut _)),
            None,
            None,
        )?;
        let guard = crate::desktop::Window(created);
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WINDOW_STYLE(0x0080 /* ES_AUTOHSCROLL */),
            0,
            0,
            10,
            10,
            Some(created),
            Some(HMENU(NODE_EDIT_ID as *mut _)),
            None,
            None,
        )?;
        let font = CreateFontW(
            -px(11, dpi),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            windows::Win32::Graphics::Gdi::FONT_CHARSET(1),
            windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_QUALITY(5),
            0,
            w!("Segoe UI"),
        );
        SendMessageW(
            edit,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
        let tip = create_tooltip(root, created);
        let host = Rc::new(NodeHost {
            root,
            viewport,
            tab: tab_hwnd,
            owner: Cell::new(owner),
            state_ptr: Cell::new(state as *const State),
            edit: Cell::new(edit),
            edit_font: Cell::new(font),
            tooltip: Cell::new(tip),
            scroll: Cell::new(0),
            scroll_drag: Cell::new(None),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            tracking_leave: Cell::new(false),
            committing_edit: Cell::new(false),
            editing: RefCell::new(None),
            scrub: RefCell::new(None),
            snapshot: RefCell::new(capture(state)),
        });
        let raw = Rc::into_raw(host.clone()) as usize;
        if !SetWindowSubclass(created, Some(proc::node_proc), NODE_SUBCLASS, raw).as_bool() {
            drop(Rc::from_raw(raw as *const NodeHost));
            drop(guard);
            if !font.is_invalid() {
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(font.into());
            }
            if !tip.is_invalid() {
                let _ = DestroyWindow(tip);
            }
            return Err(Error::new(E_FAIL, "Cannot subclass node inspector"));
        }
        let edit_raw = Rc::into_raw(host);
        if !SetWindowSubclass(
            edit,
            Some(proc::edit_proc),
            proc::EDIT_SUBCLASS,
            edit_raw as usize,
        )
        .as_bool()
        {
            drop(Rc::from_raw(edit_raw));
            return Err(Error::new(E_FAIL, "Cannot subclass node editor"));
        }
        SetPropW(root, CACHED_NODE, Some(HANDLE(created.0)))?;
        std::mem::forget(guard);
        panel = created;
    }

    let mut tab_wr = RECT::default();
    let mut vp_cr = RECT::default();
    GetWindowRect(tab_hwnd, &mut tab_wr)?;
    GetClientRect(viewport, &mut vp_cr)?;
    let mut bl = POINT {
        x: tab_wr.left,
        y: tab_wr.bottom,
    };
    let _ = ScreenToClient(viewport, &mut bl);
    let top = bl.y.clamp(0, vp_cr.bottom);
    let target = RECT {
        left: 0,
        top,
        right: vp_cr.right.max(10),
        bottom: vp_cr.bottom.max(top + 10),
    };
    let mut cur = RECT::default();
    let mut cur_tl = POINT::default();
    let same_rect = if GetWindowRect(panel, &mut cur).is_ok() {
        cur_tl.x = cur.left;
        cur_tl.y = cur.top;
        let _ = ScreenToClient(viewport, &mut cur_tl);
        cur_tl.x == target.left
            && cur_tl.y == target.top
            && (cur.right - cur.left) == (target.right - target.left)
            && (cur.bottom - cur.top) == (target.bottom - target.top)
    } else {
        false
    };
    let is_top = GetWindow(viewport, GW_CHILD).ok() == Some(panel);
    if !visible_bit(panel) || !visible_bit(root) {
        super::pin_layer_tree_view::switch_custom_page(viewport, Some((panel, target)))?;
    } else if !same_rect || !is_top {
        SetWindowPos(
            panel,
            Some(HWND_TOP),
            target.left,
            target.top,
            target.right - target.left,
            target.bottom - target.top,
            SWP_NOACTIVATE,
        )?;
    }

    let mut ptr = 0usize;
    if GetWindowSubclass(panel, Some(proc::node_proc), NODE_SUBCLASS, Some(&mut ptr)).as_bool()
        && ptr != 0
    {
        let host = &*retain(ptr);
        host.owner.set(owner);
        host.state_ptr.set(state as *const State);
        if host.scrub.borrow().is_none() && host.editing.borrow().is_none() {
            let next = capture(state);
            let mut cr = RECT::default();
            let _ = GetClientRect(panel, &mut cr);
            let layout = compute_layout(cr, next.rows.len(), dpi);
            let view_h = (layout.list.bottom - layout.list.top).max(1);
            let max_s = ((next.rows.len() as i32) * layout.row_stride - view_h).max(0);
            host.scroll.set(host.scroll.get().clamp(0, max_s));
            let changed = {
                let old = host.snapshot.borrow();
                old.top != next.top || old.rows != next.rows || old.stamp != next.stamp
            };
            *host.snapshot.borrow_mut() = next;
            if changed {
                let _ = InvalidateRect(Some(panel), None, false);
            }
        }
    }
    Ok(())
}

unsafe fn create_tooltip(root: HWND, target: HWND) -> HWND {
    let ex = if (GetWindowLongW(root, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0 {
        WS_EX_TOPMOST
    } else {
        WINDOW_EX_STYLE::default()
    };
    let Ok(tip) = CreateWindowExW(
        ex,
        windows::Win32::UI::Controls::TOOLTIPS_CLASSW,
        w!(""),
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(root),
        None,
        None,
        None,
    ) else {
        return HWND::default();
    };
    let mut wide: Vec<u16> = vec![0];
    let info = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        uFlags: windows::Win32::UI::Controls::TTF_IDISHWND
            | windows::Win32::UI::Controls::TTF_SUBCLASS,
        hwnd: target,
        uId: target.0 as usize,
        lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
        ..Default::default()
    };
    SendMessageW(
        tip,
        TTM_ADDTOOLW,
        None,
        Some(LPARAM(&info as *const _ as isize)),
    );
    tip
}

pub(super) unsafe fn sync_tooltip(target: HWND, host: &NodeHost, hit: Option<HitPart>) {
    let tip = host.tooltip.get();
    if tip.is_invalid() || !IsWindow(Some(tip)).as_bool() {
        return;
    }
    let text = {
        let Ok(snap) = host.snapshot.try_borrow() else {
            return;
        };
        match hit {
            Some(HitPart::Top(slot)) => snap.top[slot as usize].tip.clone(),
            Some(HitPart::RowEye(idx)) => snap
                .rows
                .get(idx)
                .map(|r| {
                    crate::ui_text::text(if r.eye_visible {
                        "pin-node-eye-shown"
                    } else {
                        "pin-node-eye-hidden"
                    })
                    .to_owned()
                })
                .unwrap_or_default(),
            Some(HitPart::RowBody(idx) | HitPart::RowStepUp(idx) | HitPart::RowStepDown(idx)) => {
                snap.rows
                    .get(idx)
                    .map(|r| r.tip.clone())
                    .unwrap_or_default()
            }
            None => String::new(),
        }
    };
    let wide = HSTRING::from(text);
    let info = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        uFlags: windows::Win32::UI::Controls::TTF_IDISHWND,
        hwnd: target,
        uId: target.0 as usize,
        lpszText: windows::core::PWSTR(wide.as_ptr() as *mut _),
        ..Default::default()
    };
    SendMessageW(
        tip,
        TTM_UPDATETIPTEXTW,
        None,
        Some(LPARAM(&info as *const _ as isize)),
    );
}
