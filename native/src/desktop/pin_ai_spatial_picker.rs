//! Application-wide cross-Pin interactions for O2 Spatial AI:
//! 1. `+` Spatial Picker (`添加钉图` / `添加图层`) with crosshair cursor, `Ctrl`-hold multi-select,
//!    and automatic commit on `VK_CONTROL` keyup (merging same-Pin layers within one session into 1 `@rXXXX`);
//! 2. Pre-selected multi-Pin & cross-Pin selected-layer auto-population when clicking `✦`;
//! 3. Live `#ffd438` yellow hover highlight across all open `DocumentWindow`s.
use crate::{
    desktop::{
        application::Application,
        pin_ai_spatial::{
            actions::{ensure_composer, read_draft_meta},
            highlight::YellowHighlightOverlay,
            refs::{
                capture_pin_layers_draft, capture_whole_pin_draft, hit_scene_node_on_pin,
                resolve_live_highlight_rects, ActivePickSession, PickMode, RefSource,
            },
            target::eligible_pin,
        },
        pin_border_style,
    },
    editor::scene_tree::SceneNodeId,
    loom_image_task::MAX_REFS,
};
use std::rc::Rc;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetWindowRect, IsIconic, IsWindowVisible, LoadCursorW, SetCursor, WindowFromPoint,
    GA_ROOT, IDC_CROSS, MSG, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_NCRBUTTONDOWN,
    WM_RBUTTONDOWN, WM_SETCURSOR,
};

impl Application {
    /// Sync cross-Pin hover highlights, pre-selected multi-Pin/layer `✦` orb auto-population,
    /// and pending `+` spatial picker activation without holding reentrant `RefCell` borrows.
    pub(in crate::desktop) unsafe fn poll_spatial_ai_cross_pin(&mut self) {
        for idx in 0..self.documents.len() {
            if !self.documents[idx].is_alive() {
                continue;
            }
            let owner = self.documents[idx].window.0;
            let owner_unit = self.documents[idx].state.unit_id.clone();
            let (start_pick, auto_orb, hover_changed) = {
                let Ok(mut s) = self.documents[idx].state.pin_ai_spatial.try_borrow_mut() else {
                    continue;
                };
                let pick = s.pending_pick_start.take();
                let orb = core::mem::replace(&mut s.pending_orb_autoselect, false);
                let hov = s.hover_dirty.then(|| {
                    s.hover_dirty = false;
                    s.hovered_ref_idx
                });
                (pick, orb, hov)
            };

            if auto_orb {
                self.auto_populate_cross_pin_refs(idx);
            }
            if let Some(mode) = start_pick {
                self.spatial_ai_picker = Some(ActivePickSession::new(mode, owner, owner_unit));
                if let Ok(cross) = LoadCursorW(None, IDC_CROSS) {
                    let _ = SetCursor(Some(cross));
                }
            }
            if let Some(hov_opt) = hover_changed {
                self.present_ref_yellow_highlight(idx, hov_opt);
            }
        }
    }

    unsafe fn auto_populate_cross_pin_refs(&mut self, host_idx: usize) {
        let host_unit = self.documents[host_idx].state.unit_id.clone();
        let mut seed = self.documents[host_idx]
            .state
            .pin_ai_spatial
            .borrow()
            .ref_uid_seed;
        let mut drafted = Vec::new();

        // Collect other open Pins that either belong to workspace multi-selection or have selected layers!
        let multi_units: Vec<_> = self
            .chrome
            .selected_units()
            .unwrap_or_default()
            .into_iter()
            .filter(|u| *u != host_unit)
            .collect();

        for (i, doc) in self.documents.iter().enumerate() {
            if i == host_idx || !doc.is_alive() || !eligible_pin(&doc.state) {
                continue;
            }
            if drafted.len() >= MAX_REFS {
                break;
            }
            let selected_layers: Vec<SceneNodeId> = doc
                .state
                .canvas
                .try_borrow()
                .ok()
                .map(|c| {
                    let mut nodes: Vec<SceneNodeId> = c
                        .editor
                        .selected_layer_ids_for_display()
                        .into_iter()
                        .filter(|&id| id != 1)
                        .map(SceneNodeId::Layer)
                        .collect();
                    let ann_indices: Vec<usize> = if let Some((ref list, _)) = c.multi_selection {
                        list.clone()
                    } else {
                        c.selected.map(|(idx, _)| vec![idx]).unwrap_or_default()
                    };
                    for idx in ann_indices {
                        if let Some(st) = c.editor.elements().get(idx) {
                            let n = SceneNodeId::Annotation(st.annotation_id().to_owned());
                            if !nodes.contains(&n) {
                                nodes.push(n);
                            }
                        }
                    }
                    nodes
                })
                .unwrap_or_default();

            if !selected_layers.is_empty() {
                if let Some(dr) =
                    capture_pin_layers_draft(doc, i + 1, &selected_layers, &mut seed, &drafted)
                {
                    drafted.push(dr);
                    continue;
                }
            }
            if multi_units.contains(&doc.state.unit_id) {
                if let Some(dr) = capture_whole_pin_draft(doc, i + 1, &mut seed, &drafted) {
                    drafted.push(dr);
                }
            }
        }

        if !drafted.is_empty() {
            let owner = self.documents[host_idx].window.0;
            let comp = {
                let mut s = self.documents[host_idx].state.pin_ai_spatial.borrow_mut();
                s.ref_uid_seed = seed;
                s.draft_refs = drafted;
                s.composer.clone()
            };
            let (preset, labels) = read_draft_meta(&self.documents[host_idx].state);
            if let Some(c) = comp {
                if c.is_visible() {
                    let _ = c.sync_controls(owner, preset, labels, false);
                }
            }
        }
    }

    unsafe fn present_ref_yellow_highlight(&mut self, host_idx: usize, ref_idx: Option<usize>) {
        let owner = self.documents[host_idx].window.0;
        let (overlay, draft_ref, comp_rect) = {
            let st = &self.documents[host_idx].state;
            let existing = st
                .pin_ai_spatial
                .try_borrow()
                .ok()
                .and_then(|s| s.highlight.clone());
            let hl = match existing {
                Some(h) => Some(h),
                None if ref_idx.is_some() => {
                    YellowHighlightOverlay::new(owner).ok().map(|created| {
                        let rc = Rc::new(created);
                        if let Ok(mut s) = st.pin_ai_spatial.try_borrow_mut() {
                            s.highlight = Some(rc.clone());
                        }
                        rc
                    })
                }
                None => None,
            };
            let Ok(s) = st.pin_ai_spatial.try_borrow() else {
                return;
            };
            let dr = ref_idx.and_then(|i| s.draft_refs.get(i).cloned());
            let mut crc = RECT::default();
            if let Some(c) = &s.composer {
                let _ = GetWindowRect(c.hwnd(), &mut crc);
            }
            (hl, dr, crc)
        };
        let Some(hl) = overlay else {
            return;
        };
        let Some(dr) = draft_ref else {
            hl.hide();
            return;
        };
        match &dr.source {
            RefSource::LocalFile => {
                let _ =
                    hl.present_local_file_card(owner, comp_rect, &dr.uid, &dr.label, &dr.snapshot);
            }
            src => {
                if let Some((pin_rc, sub_rcs)) = resolve_live_highlight_rects(&self.documents, src)
                {
                    let _ = hl.present_pin_or_layers(owner, pin_rc, &sub_rcs, &dr.uid);
                } else {
                    hl.hide();
                }
            }
        }
    }

    /// Intercept mouse/key messages while `+` Spatial Picker (`添加钉图` / `添加图层`) is active.
    pub(in crate::desktop) unsafe fn intercept_spatial_ai_picker(&mut self, message: &MSG) -> bool {
        if self.spatial_ai_picker.is_none() {
            return false;
        }
        match message.message {
            WM_KEYDOWN if message.wParam.0 == VK_ESCAPE.0 as usize => {
                self.finish_spatial_picker(false);
                true
            }
            WM_RBUTTONDOWN | WM_NCRBUTTONDOWN => {
                self.finish_spatial_picker(false);
                true
            }
            WM_KEYUP if message.wParam.0 == VK_CONTROL.0 as usize => {
                let ready = self
                    .spatial_ai_picker
                    .as_ref()
                    .is_some_and(ActivePickSession::has_selection);
                if ready {
                    self.finish_spatial_picker(true);
                }
                true
            }
            WM_SETCURSOR | WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
                if let Ok(cross) = LoadCursorW(None, IDC_CROSS) {
                    let _ = SetCursor(Some(cross));
                }
                self.preview_picker_hover(message.pt);
                true
            }
            WM_LBUTTONDOWN | WM_NCLBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                if let Some(hit_idx) = self.hit_eligible_pin_at(message.pt) {
                    let unit = self.documents[hit_idx].state.unit_id.clone();
                    let mode = self.spatial_ai_picker.as_ref().unwrap().mode;
                    match mode {
                        PickMode::Pin => {
                            let picker = self.spatial_ai_picker.as_mut().unwrap();
                            if unit != picker.owner_unit {
                                picker.toggle_pin(unit);
                            }
                        }
                        PickMode::Layer => {
                            if let Some(node) =
                                hit_scene_node_on_pin(&self.documents[hit_idx], message.pt)
                            {
                                self.spatial_ai_picker
                                    .as_mut()
                                    .unwrap()
                                    .toggle_layer(unit, node);
                            }
                        }
                    }
                    if !ctrl {
                        self.finish_spatial_picker(true);
                    } else {
                        self.preview_picker_hover(message.pt);
                    }
                } else if !ctrl {
                    self.finish_spatial_picker(false);
                }
                true
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP => true,
            _ => false,
        }
    }

    unsafe fn hit_eligible_pin_at(&self, pt: POINT) -> Option<usize> {
        // Walk from top Z-order window downward or match `WindowFromPoint` root/owner
        let hit_hwnd = WindowFromPoint(pt);
        let root = GetAncestor(hit_hwnd, GA_ROOT);
        for (i, doc) in self.documents.iter().enumerate() {
            if !doc.is_alive() || !eligible_pin(&doc.state) {
                continue;
            }
            let h = doc.window.0;
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                continue;
            }
            if hit_hwnd == h || root == h {
                return Some(i);
            }
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_ok()
                && pt.x >= r.left
                && pt.x < r.right
                && pt.y >= r.top
                && pt.y < r.bottom
            {
                return Some(i);
            }
        }
        None
    }

    unsafe fn preview_picker_hover(&mut self, pt: POINT) {
        let Some(owner_hwnd) = self.spatial_ai_picker.as_ref().map(|p| p.owner_hwnd) else {
            return;
        };
        let Some(owner_idx) = self
            .documents
            .iter()
            .position(|d| d.is_alive() && d.window.0 == owner_hwnd)
        else {
            return;
        };
        let hl = {
            let st = &self.documents[owner_idx].state;
            let existing = st
                .pin_ai_spatial
                .try_borrow()
                .ok()
                .and_then(|s| s.highlight.clone());
            match existing {
                Some(h) => Some(h),
                None => YellowHighlightOverlay::new(owner_hwnd).ok().map(|created| {
                    let rc = Rc::new(created);
                    if let Ok(mut s) = st.pin_ai_spatial.try_borrow_mut() {
                        s.highlight = Some(rc.clone());
                    }
                    rc
                }),
            }
        };
        let Some(hl) = hl else {
            return;
        };
        let Some(hit_idx) = self.hit_eligible_pin_at(pt) else {
            hl.hide();
            return;
        };
        let doc = &self.documents[hit_idx];
        let dpi = GetDpiForWindow(doc.window.0).max(96);
        let mut win_rc = RECT::default();
        if GetWindowRect(doc.window.0, &mut win_rc).is_ok() {
            let outer = pin_border_style::outer_rect(doc.window.0, &doc.state, win_rc, dpi);
            let badge = match self.spatial_ai_picker.as_ref().unwrap().mode {
                PickMode::Pin => "+ Pin",
                PickMode::Layer => "+ Layer",
            };
            let _ = hl.present_pin_or_layers(owner_hwnd, outer, &[], badge);
        }
    }

    pub(in crate::desktop) unsafe fn finish_spatial_picker(&mut self, commit: bool) {
        let Some(session) = self.spatial_ai_picker.take() else {
            return;
        };
        let Some(owner_idx) = self
            .documents
            .iter()
            .position(|d| d.is_alive() && d.window.0 == session.owner_hwnd)
        else {
            return;
        };

        // Hide picker yellow preview first
        if let Some(hl) = self.documents[owner_idx]
            .state
            .pin_ai_spatial
            .borrow()
            .highlight
            .clone()
        {
            hl.hide();
        }

        if commit {
            let (mut seed, mut current_refs) = {
                let s = self.documents[owner_idx].state.pin_ai_spatial.borrow();
                (s.ref_uid_seed, s.draft_refs.clone())
            };
            match session.mode {
                PickMode::Pin => {
                    for unit in session.pending_pins {
                        if current_refs.len() >= MAX_REFS {
                            break;
                        }
                        if let Some((i, doc)) = self
                            .documents
                            .iter()
                            .enumerate()
                            .find(|(_, d)| d.is_alive() && d.state.unit_id == unit)
                        {
                            if let Some(dr) =
                                capture_whole_pin_draft(doc, i + 1, &mut seed, &current_refs)
                            {
                                current_refs.push(dr);
                            }
                        }
                    }
                }
                PickMode::Layer => {
                    for (unit, nodes) in session.pending_layers {
                        if current_refs.len() >= MAX_REFS {
                            break;
                        }
                        if let Some((i, doc)) = self
                            .documents
                            .iter()
                            .enumerate()
                            .find(|(_, d)| d.is_alive() && d.state.unit_id == unit)
                        {
                            if let Some(dr) = capture_pin_layers_draft(
                                doc,
                                i + 1,
                                &nodes,
                                &mut seed,
                                &current_refs,
                            ) {
                                current_refs.push(dr);
                            }
                        }
                    }
                }
            }
            let mut s = self.documents[owner_idx].state.pin_ai_spatial.borrow_mut();
            s.ref_uid_seed = seed;
            s.draft_refs = current_refs;
        }

        // Re-open Composer Capsule with preserved draft text & updated reference chips!
        let owner = self.documents[owner_idx].window.0;
        let (existing_comp, saved_text) = {
            let s = self.documents[owner_idx].state.pin_ai_spatial.borrow();
            (s.composer.clone(), (*s.saved_draft_text).clone())
        };
        let comp = ensure_composer(owner, &self.documents[owner_idx].state, existing_comp);
        let (preset, labels) = read_draft_meta(&self.documents[owner_idx].state);
        if let Some(c) = comp {
            let origin = c.origin();
            let _ = c.open_at(owner, origin, &saved_text, preset, labels);
        }
    }
}
