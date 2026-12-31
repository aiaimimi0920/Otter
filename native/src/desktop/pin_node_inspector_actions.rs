//! Gesture scrub, single-click actions, right-click slim menus, and port-eye dispatch for Tab 3 (`节点`).
use super::{active_state, begin_inline_edit};
use crate::desktop::{
    application::chrome::ports as port_settings,
    execution_start, node_settings,
    pin_node_inspector_layout::{compute_layout, px, select_anchor, HitPart},
    pin_node_inspector_model::RowControl,
    pin_node_inspector_view::{NodeHost, ScrubState},
    sticker_input, tool_panel, State,
};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetClientRect, IsWindow, MF_CHECKED, MF_ENABLED,
    MF_GRAYED, MF_STRING, MF_UNCHECKED,
};

pub(super) unsafe fn start_scrub_if_number(host: &NodeHost, idx: usize, x: i32) {
    let Ok(snap) = host.snapshot.try_borrow() else {
        return;
    };
    if let (Some(params), Some(row)) = (snap.params.clone(), snap.rows.get(idx)) {
        if let RowControl::Number {
            choice_idx,
            spec,
            text,
            range,
            enabled: true,
            ..
        } = &row.control
        {
            host.scrub.replace(Some(ScrubState {
                row_idx: idx,
                start_x: x,
                moved: false,
                start_text: text.clone(),
                latest_text: text.clone(),
                range: *range,
                start_ratio: range.map_or(0.0, |r| r.ratio()),
                spec: spec.clone(),
                params,
                choice_idx: *choice_idx,
            }));
        }
    }
}

pub(super) unsafe fn update_scrub(hwnd: HWND, host: &NodeHost, x: i32) -> bool {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut next_preview = None;
    {
        let mut scrub = host.scrub.borrow_mut();
        let Some(s) = scrub.as_mut() else {
            return false;
        };
        let dx = x - s.start_x;
        if !s.moved && dx.abs() < px(3, dpi) {
            return true;
        }
        s.moved = true;
        let width = px(82, dpi).max(24) as f32;
        let candidate = if let Some(rng) = s.range {
            rng.scrubbed(s.start_ratio, dx as f32 / width)
                .and_then(|v| s.spec.parse(&v.to_string()))
                .map(|v| v.to_string())
        } else {
            let steps = dx / px(6, dpi).max(2);
            let mut cur = s.start_text.clone();
            for _ in 0..steps.unsigned_abs() {
                if let Some(t) = s.spec.stepped(&cur, steps > 0) {
                    cur = t;
                }
            }
            Some(cur)
        };
        if let Some(txt) = candidate {
            if txt != s.latest_text {
                s.latest_text = txt.clone();
                next_preview = Some((s.row_idx, txt));
            }
        }
    }
    if let Some((idx, txt)) = next_preview {
        if let Ok(mut snap) = host.snapshot.try_borrow_mut() {
            if let Some(RowControl::Number {
                text, range, spec, ..
            }) = snap.rows.get_mut(idx).map(|r| &mut r.control)
            {
                *range = spec.slider(&txt);
                *text = txt;
            }
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    true
}

pub(super) unsafe fn finish_scrub(host: &NodeHost) -> bool {
    let Some(s) = host.scrub.borrow_mut().take() else {
        return false;
    };
    if !s.moved {
        return false;
    }
    if s.latest_text != s.start_text {
        if let Some(state) = active_state(host) {
            let owner = host.owner.get();
            let _ = s
                .params
                .submit_texts(owner, state, &[(s.choice_idx, s.latest_text)]);
            tool_panel::refresh(owner);
        }
    }
    true
}

pub(super) unsafe fn handle_click(hwnd: HWND, host: &NodeHost, hit: HitPart) {
    let Some(state) = active_state(host) else {
        return;
    };
    let owner = host.owner.get();
    match hit {
        HitPart::Top(slot) => {
            let enabled = host.snapshot.borrow().top[slot as usize].enabled;
            if !enabled {
                return;
            }
            let res = match slot.node_action() {
                Some(act) => node_settings::apply(owner, state, act),
                None => execution_start::request(owner, state),
            };
            if let Err(e) = res {
                eprintln!("native-node-tab-top: {e}");
            }
            tool_panel::refresh(owner);
        }
        HitPart::RowEye(idx) => {
            let target = {
                let snap = host.snapshot.borrow();
                snap.rows.get(idx).and_then(|r| {
                    r.eye_enabled
                        .then(|| r.port_name.clone().map(|n| (n, !r.eye_visible)))
                        .flatten()
                })
            };
            if let Some((name, next_vis)) = target {
                if port_settings::request_named(
                    &state.chrome,
                    owner,
                    &state.unit_id,
                    name,
                    next_vis,
                ) {
                    if let Ok(mut snap) = host.snapshot.try_borrow_mut() {
                        if let Some(r) = snap.rows.get_mut(idx) {
                            r.eye_visible = next_vis;
                        }
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
        HitPart::RowStepUp(idx) | HitPart::RowStepDown(idx) => {
            let up = matches!(hit, HitPart::RowStepUp(_));
            let step_edit = {
                let snap = host.snapshot.borrow();
                snap.params
                    .clone()
                    .and_then(|p| match &snap.rows.get(idx)?.control {
                        RowControl::Number {
                            choice_idx,
                            spec,
                            text,
                            enabled: true,
                            ..
                        } => Some((p, *choice_idx, spec.stepped(text, up)?)),
                        _ => None,
                    })
            };
            if let Some((params, choice_idx, next_txt)) = step_edit {
                let _ = params.submit_texts(owner, state, &[(choice_idx, next_txt)]);
                tool_panel::refresh(owner);
            }
        }
        HitPart::RowBody(idx) => {
            let action = {
                let snap = host.snapshot.borrow();
                let params = snap.params.clone();
                let stamp = snap.stamp.clone();
                snap.rows
                    .get(idx)
                    .map(|r| (stamp, params, r.control.clone()))
            };
            let Some((stamp, params, ctrl)) = action else {
                return;
            };
            match ctrl {
                RowControl::Text { enabled: true, .. }
                | RowControl::Number { enabled: true, .. } => {
                    begin_inline_edit(hwnd, host, idx);
                }
                RowControl::Boolean {
                    choice_idx,
                    enabled: true,
                    ..
                }
                | RowControl::Trigger {
                    choice_idx,
                    enabled: true,
                    ..
                } => {
                    if let Some(p) = params {
                        let _ = p.submit_guarded(owner, state, choice_idx, None, &|| {
                            IsWindow(Some(hwnd)).as_bool()
                        });
                        tool_panel::refresh(owner);
                    }
                }
                RowControl::StickerImage { enabled: true, .. } => {
                    let _ = sticker_input::apply(
                        owner,
                        state,
                        &stamp,
                        sticker_input::Action::Upload,
                        &|| IsWindow(Some(hwnd)).as_bool(),
                    );
                    tool_panel::refresh(owner);
                }
                RowControl::Select {
                    options,
                    enabled: true,
                    ..
                } => {
                    if let Some(p) = params {
                        let mut cr = RECT::default();
                        if GetClientRect(hwnd, &mut cr).is_err() {
                            return;
                        }
                        let dpi = GetDpiForWindow(hwnd).max(96);
                        let layout = compute_layout(cr, host.snapshot.borrow().rows.len(), dpi);
                        let Some(mut pt) = select_anchor(&layout, idx, host.scroll.get(), dpi)
                        else {
                            return;
                        };
                        if !ClientToScreen(hwnd, &mut pt).as_bool() {
                            return;
                        }
                        let entries: Vec<_> = options
                            .iter()
                            .map(|(ci, t, sel)| (*ci + 1, t.as_str(), true, *sel))
                            .collect();
                        if let Some(cmd) = show_slim_menu(owner, state, &entries, pt) {
                            let _ = p.submit_guarded(owner, state, cmd - 1, None, &|| {
                                IsWindow(Some(hwnd)).as_bool()
                            });
                            tool_panel::refresh(owner);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) unsafe fn handle_right_click(hwnd: HWND, host: &NodeHost, idx: usize, screen_pt: POINT) {
    let Some(state) = active_state(host) else {
        return;
    };
    let owner = host.owner.get();
    let row_data = {
        let snap = host.snapshot.borrow();
        snap.rows
            .get(idx)
            .cloned()
            .map(|r| (snap.stamp.clone(), snap.params.clone(), r))
    };
    let Some((stamp, params, row)) = row_data else {
        return;
    };
    if let RowControl::StickerImage {
        enabled: true,
        has_asset,
        disabled,
        ..
    } = row.control
    {
        let items = vec![
            (
                1usize,
                crate::ui_text::text("parameter-clear-image"),
                has_asset,
                false,
            ),
            (
                2usize,
                crate::ui_text::text(if disabled {
                    "parameter-enable-image"
                } else {
                    "parameter-disable-image"
                }),
                true,
                false,
            ),
        ];
        if let Some(cmd) = show_slim_menu(owner, state, &items, screen_pt) {
            let act = if cmd == 1 {
                sticker_input::Action::Clear
            } else {
                sticker_input::Action::ToggleDisabled
            };
            let _ = sticker_input::apply(owner, state, &stamp, act, &|| {
                IsWindow(Some(hwnd)).as_bool()
            });
            tool_panel::refresh(owner);
        }
        return;
    }
    let Some(p) = params else {
        return;
    };
    let mut entries = Vec::new();
    if let RowControl::Trigger {
        clear_idx: Some(ci),
        enabled,
        ..
    } = row.control
    {
        entries.push((
            ci + 1,
            crate::ui_text::text("parameter-clear-color"),
            enabled,
            false,
        ));
    }
    if let Some(ri) = row.reset_idx {
        let en = p.choices.get(ri).is_some_and(|c| c.enabled);
        entries.push((
            ri + 1,
            crate::ui_text::text("parameter-reset-default"),
            en,
            false,
        ));
    }
    if let Some((di, is_dis)) = row.disable_idx {
        let en = p.choices.get(di).is_some_and(|c| c.enabled);
        entries.push((
            di + 1,
            crate::ui_text::text(if is_dis {
                "parameter-enable"
            } else {
                "parameter-disable"
            }),
            en,
            false,
        ));
    }
    if !entries.is_empty() {
        if let Some(cmd) = show_slim_menu(owner, state, &entries, screen_pt) {
            let _ = p.submit_guarded(owner, state, cmd - 1, None, &|| {
                IsWindow(Some(hwnd)).as_bool()
            });
            tool_panel::refresh(owner);
        }
    }
}

unsafe fn show_slim_menu(
    owner: HWND,
    state: &State,
    entries: &[(usize, &str, bool, bool)],
    screen_pt: POINT,
) -> Option<usize> {
    let dialog = state.file_dialog.clone();
    let _modal = crate::desktop::file_dialog::Guard::begin(&dialog)?;
    let _popup = state.modals.enter_popup(&dialog);
    let menu = CreatePopupMenu().ok()?;
    for &(id, label, enabled, checked) in entries {
        let wide = HSTRING::from(label);
        let flags = MF_STRING
            | if enabled { MF_ENABLED } else { MF_GRAYED }
            | if checked { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
    }
    let items = crate::native_menu::snapshot(menu).ok();
    let _ = DestroyMenu(menu);
    crate::native_menu::cascade::track_slim(owner, items?, screen_pt)
        .ok()
        .flatten()
}
