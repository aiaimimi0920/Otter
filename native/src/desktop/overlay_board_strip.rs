//! Shared Pin (`钉图`) toolbar host (`OverlayStrip`) for Screen Whiteboard 2.0, Live Pin, and Region Recording 2.0!
//! Instantiates the REAL `neuro_mini_ui` toolbar (`edit_strip::catalog` + `edit_strip::icons`) and
//! secondary property bar (`overlay_board_strip_props`), plus draggable 4-edge snap & `420ms` auto-collapse.
use crate::{
    desktop::{
        overlay_board::{
            BoardOutcome, OverlayBoard, OverlaySpecial, ID_CLEAR, ID_LASER, ID_SAVE_PIN,
        },
        overlay_board_dock::{
            create_edge_tab, drag_subclass, DragState, EdgeSnapState, DRAG_SUBCLASS,
        },
        tool_commands::{self, TOOLS},
        tool_panel::strip::{catalog, icons, menus},
    },
    editor::Tool,
};
use neuro_mini_ui::{Button, Icon, Item, MenuItem};
use std::cell::{Cell, RefCell};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{
        Foundation::*,
        UI::{
            Input::Ime::{ImmAssociateContext, HIMC},
            Shell::{RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

#[path = "overlay_board_strip_place.rs"]
mod place;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "overlay_board_strip_property_tests.rs"]
mod property_tests;
#[path = "overlay_board_strip_props.rs"]
mod props;

pub(in crate::desktop) const STRIP_EXEC_MSG: u32 = WM_APP + 0x5E;
pub(super) const ID_EXIT: u16 = 0x6113;

#[derive(Clone, Copy)]
pub(in crate::desktop) enum StripPlacement {
    ScreenDock(RECT, bool), // Bounds and standalone whiteboard exit affordance.
    AttachedPin,
}

pub(in crate::desktop) struct OverlayStrip {
    pub(super) owner: HWND,
    pub(super) panel: HWND,
    pub(super) tab_hwnd: HWND,
    show_save_pin: bool,
    pub(super) placement: Cell<StripPlacement>,
    pub(super) popup_open: Cell<bool>,
    prop_context: Cell<u64>,
    pub(super) drag_raw: *mut DragState,
}

fn laser_icon() -> Icon {
    Icon::svg(
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"><circle cx="12" cy="12" r="2.8" fill="currentColor"/><path d="M12 3.5v3.2M12 17.3v3.2M3.5 12h3.2M17.3 12h3.2M6 6l2.3 2.3M15.7 15.7 18 18M18 6l-2.3 2.3M8.3 15.7 6 18"/></svg>"#,
    )
}

fn save_pin_icon() -> Icon {
    Icon::svg(
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3.5h8l-1 6 3 2.8v1.7H6v-1.7L9 9.5Z"/><path d="M12 14v6.5"/></svg>"#,
    )
}

fn overlay_choices(id: u16) -> &'static [usize] {
    match id {
        catalog::EFFECT => &[tool_commands::SOLID_REDACT, 0x21F1],
        _ => catalog::choices(id),
    }
}

pub(in crate::desktop) fn strip_items(show_save_pin: bool, show_exit: bool) -> Vec<Item> {
    let btn = |id: u16, key: &'static str, icon: Icon, dropdown: bool| {
        let raw = crate::ui_text::text(key);
        Item::Button(Button {
            id,
            label: raw.split('\t').next().unwrap_or(raw),
            icon,
            dropdown,
        })
    };
    let mut v = vec![
        btn(0x56, "board-tool-passthrough", icons::icon(0x56), false),
        btn(catalog::MODE, "edit-select", icons::icon(0x53), false),
        btn(0x1007, "common-undo", icons::icon(0x1007), false),
        btn(0x1008, "common-redo", icons::icon(0x1008), false),
        Item::Divider,
        btn(ID_LASER, "board-tool-laser", laser_icon(), false),
        btn(catalog::SHAPE, "edit-rectangle", icons::icon(0x52), true),
        btn(catalog::LINE, "edit-line", icons::icon(0x4C), true),
        btn(catalog::BRUSH, "edit-pencil", icons::icon(0x42), true),
        btn(catalog::LABEL, "edit-text", icons::icon(0x58), true),
        btn(
            catalog::EFFECT,
            "tool-solid-redact",
            icons::icon(tool_commands::SOLID_REDACT),
            true,
        ),
        btn(0x57, "edit-eraser", icons::icon(0x57), false),
        Item::Divider,
        btn(ID_CLEAR, "board-tool-clear", icons::icon(0x1023), false),
    ];
    if show_save_pin {
        v.push(btn(
            ID_SAVE_PIN,
            "board-tool-capture-pin",
            save_pin_icon(),
            false,
        ));
    }
    if show_exit {
        let close = Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"><path d="M6 6l12 12M18 6 6 18"/></svg>"#,
        );
        v.push(Item::Divider);
        v.push(btn(ID_EXIT, "board-tool-exit", close, false));
    }
    v
}

fn choice_key(id: u16) -> HSTRING {
    HSTRING::from(format!("Otter.OverlayStrip.Choice.{id}"))
}

unsafe fn stored_choice(panel: HWND, id: u16) -> usize {
    if id == catalog::MODE {
        return 0x53;
    }
    let vals = overlay_choices(id);
    if vals.is_empty() {
        return id as usize;
    }
    let cur = GetPropW(panel, &choice_key(id)).0 as usize;
    if vals.contains(&cur) {
        cur
    } else {
        vals[0]
    }
}

impl OverlayStrip {
    pub unsafe fn spawn(
        owner: HWND,
        placement: StripPlacement,
        show_save_pin: bool,
        board: &OverlayBoard,
    ) -> Result<Self> {
        Self::spawn_with_prepare(owner, placement, show_save_pin, board, |strip| {
            neuro_mini_ui::prepare(strip.panel)
        })
    }

    pub(super) unsafe fn spawn_with_prepare(
        owner: HWND,
        placement: StripPlacement,
        show_save_pin: bool,
        board: &OverlayBoard,
        prepare: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<Self> {
        let items = strip_items(
            show_save_pin,
            matches!(placement, StripPlacement::ScreenDock(_, true)),
        );
        let anchor = match placement {
            StripPlacement::ScreenDock(r, _) => r,
            StripPlacement::AttachedPin => {
                let mut r = RECT::default();
                GetWindowRect(owner, &mut r)?;
                r
            }
        };
        let (_, monitor) = place::monitor_work_and_full(&anchor);
        let panel = neuro_mini_ui::create(
            owner,
            crate::ui_text::text("edit-strip-title"),
            STRIP_EXEC_MSG,
            &items,
        )?;
        // Live Pin can survive a strip setup error. Own the panel independently
        // of the parent, including failures before there is an edge tab.
        let mut strip = Self {
            owner,
            panel,
            tab_hwnd: HWND::default(),
            show_save_pin,
            placement: Cell::new(placement),
            popup_open: Cell::new(false),
            prop_context: Cell::new(1),
            drag_raw: Box::into_raw(Box::new(DragState {
                dragging: Cell::new(None),
                moved: Cell::new(false),
                monitor: Cell::new(monitor),
                snap: Cell::new(EdgeSnapState::default()),
            })),
        };
        crate::desktop::button_visual_scheme::attach_toolbar(panel)?;
        let _ = ImmAssociateContext(panel, HIMC::default());
        for item in &items {
            if let Item::Button(b) = item {
                if let Ok(ch) = GetDlgItem(Some(panel), i32::from(b.id)) {
                    let _ = ImmAssociateContext(ch, HIMC::default());
                }
            }
        }
        let _ = SetPropW(panel, w!("NonRudeHWND"), Some(HANDLE(1usize as _)));
        SetWindowDisplayAffinity(panel, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        GetWindowDisplayAffinity(panel, &mut affinity)?;
        if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
            return Err(Error::from(E_ACCESSDENIED));
        }
        strip.tab_hwnd = create_edge_tab(owner)?;
        if !SetWindowSubclass(
            panel,
            Some(drag_subclass),
            DRAG_SUBCLASS,
            strip.drag_raw as usize,
        )
        .as_bool()
        {
            return Err(Error::from(E_FAIL));
        }
        prepare(&strip)?;
        strip.refresh(board);
        strip.place_initial()?;
        let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            panel,
            Some(strip.band()),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        let _ = neuro_mini_ui::sync_attached(panel);
        Ok(strip)
    }

    pub unsafe fn refresh(&self, board: &OverlayBoard) {
        if !neuro_mini_ui::ready(self.panel) || self.popup_open.get() {
            return;
        }
        let tool = board.canvas.tool;
        let line_faces = icons::LineFaces::read(&board.canvas);
        let peer = if board.special == OverlaySpecial::None {
            if tool == Tool::Mosaic && board.canvas.tool_profiles.solid_redact {
                Some(tool_commands::SOLID_REDACT)
            } else if tool == Tool::Text && board.canvas.tool_profiles.callout {
                Some(tool_commands::CALLOUT)
            } else {
                None
            }
        } else {
            None
        };
        // Exit is static; it never takes on a tool's label or active state.
        for item in strip_items(self.show_save_pin, false) {
            let Item::Button(b) = item else { continue };
            let mut cmd = stored_choice(self.panel, b.id);
            if board.special == OverlaySpecial::None {
                if let Some(p) = peer.filter(|c| overlay_choices(b.id).contains(c)) {
                    cmd = p;
                    let _ = SetPropW(self.panel, &choice_key(b.id), Some(HANDLE(cmd as _)));
                } else if peer.is_none() {
                    if let Some(entry) = TOOLS.iter().find(|e| {
                        b.id != catalog::MODE
                            && (e.tool == tool || (e.tool == Tool::SpotRect && tool.spotlight()))
                            && overlay_choices(b.id).contains(&e.id)
                    }) {
                        cmd = entry.id;
                        let _ = SetPropW(self.panel, &choice_key(b.id), Some(HANDLE(cmd as _)));
                    }
                }
            }
            let active = match b.id {
                0x56 => board.special == OverlaySpecial::PassThrough,
                ID_LASER => board.special == OverlaySpecial::Laser,
                catalog::MODE => board.special == OverlaySpecial::None && tool == Tool::Select,
                0x1007 | 0x1008 | ID_CLEAR | ID_SAVE_PIN => false,
                _ if board.special != OverlaySpecial::None => false,
                _ => {
                    if let Some(p) = peer {
                        cmd == p
                    } else {
                        TOOLS.iter().any(|e| {
                            e.id == cmd
                                && (e.tool == tool
                                    || (e.tool == Tool::SpotRect && tool.spotlight()))
                        })
                    }
                }
            };
            let enabled = match b.id {
                0x1007 => board.canvas.editor.history_state().0,
                0x1008 => board.canvas.editor.history_state().1,
                ID_CLEAR => board.has_ink(),
                _ => true,
            };
            let icon = match b.id {
                ID_LASER => laser_icon(),
                ID_SAVE_PIN => save_pin_icon(),
                ID_CLEAR => icons::icon(0x1023),
                _ => line_faces.icon(cmd),
            };
            let label = match b.id {
                0x56 | ID_LASER | ID_CLEAR | ID_SAVE_PIN | catalog::MODE => b.label,
                _ => {
                    let raw = menus::label(cmd);
                    if raw.is_empty() {
                        b.label
                    } else {
                        raw.split('\t').next().unwrap_or(raw)
                    }
                }
            };
            let _ = neuro_mini_ui::update(
                self.panel,
                b.id,
                icon,
                active,
                enabled,
                !overlay_choices(b.id).is_empty(),
                label,
            );
        }
        let ctx = self.prop_context.get().wrapping_add(1);
        self.prop_context.set(ctx);
        props::refresh_properties(self, ctx, board);
        let _ = neuro_mini_ui::sync_attached(self.panel);
    }

    /// Dispatch a toolbar or secondary property bar message.
    /// Never holds a `RefCell<OverlayBoard>` borrow across `track_menu`, `track_list`, or `color_dialog::track`.
    pub unsafe fn dispatch_exec(
        &self,
        board: &RefCell<OverlayBoard>,
        wp: WPARAM,
        lp: LPARAM,
        current: impl Fn() -> bool,
    ) -> BoardOutcome {
        let current = || current() && neuro_mini_ui::owner(self.panel) == Some(self.owner);
        if !current() {
            return BoardOutcome::Idle;
        }
        if wp.0 == 0 && lp.0 == neuro_mini_ui::PREPARED {
            if let Ok(b) = board.try_borrow() {
                self.refresh(&b);
            }
            return BoardOutcome::Idle;
        }
        if wp.0 == 0 && lp.0 == neuro_mini_ui::CLOSE {
            return BoardOutcome::Exit;
        }
        if self.popup_open.get() {
            return BoardOutcome::Idle;
        }
        if lp.0 == neuro_mini_ui::PROPERTY {
            let out = props::execute_property(self, board, wp.0 as u16, &current)
                .unwrap_or(BoardOutcome::Idle);
            if current() {
                if let Ok(b) = board.try_borrow() {
                    self.refresh(&b);
                }
            }
            return out;
        }
        let id = wp.0 as u16;
        if id == ID_EXIT && matches!(self.placement.get(), StripPlacement::ScreenDock(_, true)) {
            return BoardOutcome::Exit;
        }
        let dropdown = lp.0 == 1;
        let cmd = if dropdown && !overlay_choices(id).is_empty() {
            let line_faces = board
                .try_borrow()
                .map(|b| icons::LineFaces::read(&b.canvas))
                .unwrap_or_default();
            let entries: Vec<MenuItem> = overlay_choices(id)
                .iter()
                .map(|&c| {
                    let raw = menus::label(c);
                    let shortcut = raw
                        .split_once('\t')
                        .map(|(_, s)| s.to_owned())
                        .unwrap_or_default();
                    MenuItem {
                        id: c as u16,
                        label: raw.split('\t').next().unwrap_or(raw).to_owned(),
                        shortcut,
                        icon: line_faces.icon(c),
                        selected: stored_choice(self.panel, id) == c,
                        enabled: true,
                    }
                })
                .collect();
            let mut anchor = RECT::default();
            if let Ok(btn) = GetDlgItem(Some(self.panel), id as i32) {
                let _ = GetWindowRect(btn, &mut anchor);
            }
            self.popup_open.set(true);
            let picked =
                crate::desktop::strip_theme::track_menu(self.panel, anchor, entries, false);
            self.popup_open.set(false);
            if !current() {
                return BoardOutcome::Idle;
            }
            match picked {
                Ok(Some(c)) => usize::from(c),
                _ => {
                    if let Ok(b) = board.try_borrow() {
                        self.refresh(&b);
                    }
                    return BoardOutcome::Idle;
                }
            }
        } else {
            stored_choice(self.panel, id)
        };
        if overlay_choices(id).contains(&cmd) {
            let _ = SetPropW(self.panel, &choice_key(id), Some(HANDLE(cmd as _)));
        }
        let out = board
            .try_borrow_mut()
            .map_or(BoardOutcome::Idle, |mut b| b.execute_command(cmd));
        if let Ok(b) = board.try_borrow() {
            self.refresh(&b);
        }
        out
    }
}

impl Drop for OverlayStrip {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.tab_hwnd)).as_bool() {
                let _ = DestroyWindow(self.tab_hwnd);
            }
            if IsWindow(Some(self.panel)).as_bool() {
                let _ = RemoveWindowSubclass(self.panel, Some(drag_subclass), DRAG_SUBCLASS);
                let _ = DestroyWindow(self.panel);
            }
            drop(Box::from_raw(self.drag_raw));
        }
    }
}
