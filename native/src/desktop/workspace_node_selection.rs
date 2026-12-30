//! Node selection is explicit pointer intent, not inferred from foreground focus or the last extension-shortcut target.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
impl Owner {
    #[cfg(test)]
    pub(in crate::desktop::application) unsafe fn select_for_test(&self, hwnd: HWND) {
        let key = (hwnd.0 as isize, GetWindowLongPtrW(hwnd, GWLP_USERDATA));
        let mut selected = self.ui.selected.borrow_mut();
        if !selected.contains(&key) {
            selected.push(key);
        }
    }
    pub(in crate::desktop::application) unsafe fn selected_units(
        &self,
    ) -> Option<Vec<crate::workspace_id::UnitId>> {
        let scene = self.ui.scene.borrow();
        let nodes = self.ui.nodes.borrow();
        let scene = scene.as_ref()?;
        self.ui
            .selected
            .borrow()
            .iter()
            .map(|&(hwnd, marker)| {
                let node = nodes
                    .iter()
                    .find(|n| n.hwnd == hwnd && n.marker == marker && n.interactive)?;
                (GetWindowLongPtrW(HWND(hwnd as *mut _), GWLP_USERDATA) == marker)
                    .then(|| {
                        scene
                            .catalog
                            .endpoints
                            .get(node.endpoint)
                            .map(|e| e.unit.clone())
                    })
                    .flatten()
            })
            .collect()
    }
}
pub(in crate::desktop) unsafe fn multi_selected(binding: &Binding, host: HWND) -> bool {
    let Some(ui) = binding.try_borrow().ok().and_then(|b| b.upgrade()) else {
        return false;
    };
    let Ok(group) = ui.selected.try_borrow() else {
        return false;
    };
    group.len() > 1 && group.contains(&(host.0 as isize, GetWindowLongPtrW(host, GWLP_USERDATA)))
}

// Release selection borrows before any HWND call can re-enter the renderer.
fn refresh_group(group: &[(isize, isize)]) {
    for &(raw, marker) in group {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == marker {
                crate::desktop::tool_panel::strip::focus::sync(hwnd);
            }
        }
    }
}

pub(in crate::desktop) unsafe fn observe(binding: &Binding, hwnd: HWND, msg: u32) {
    if !matches!(
        msg,
        WM_LBUTTONDOWN | WM_NCLBUTTONDOWN | WM_RBUTTONDOWN | WM_NCRBUTTONDOWN
    ) {
        return;
    }
    let Some(ui) = binding.borrow().upgrade() else {
        return;
    };
    if ui.blocked() {
        return;
    }
    let marker = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    let Some(node) = ui
        .nodes
        .borrow()
        .iter()
        .find(|n| n.hwnd == hwnd.0 as isize && n.marker == marker && n.interactive)
        .cloned()
    else {
        return;
    };
    let key = (node.hwnd, node.marker);
    let mut selected = ui.selected.borrow_mut();
    let mut refresh = Vec::new();
    if GetKeyState(VK_CONTROL.0 as i32) >= 0 && !selected.contains(&key) {
        ui.selection_epoch
            .set(ui.selection_epoch.get().wrapping_add(1));
        if selected.len() > 1 {
            refresh = std::mem::take(&mut *selected);
        }
        selected.clear();
    }
    if !selected.contains(&key) {
        selected.push(key);
        if selected.len() == 2 {
            refresh.extend_from_slice(&selected);
        } else if selected.len() > 2 {
            refresh.push(key);
        }
    }
    drop(selected);
    refresh_group(&refresh);
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
}
pub(in crate::desktop) unsafe fn selected_hosts(
    binding: &Binding,
    current: HWND,
) -> std::result::Result<Vec<(HWND, isize)>, &'static str> {
    let Some(ui) = binding.borrow().upgrade() else {
        return Ok(Vec::new());
    };
    let marker = GetWindowLongPtrW(current, GWLP_USERDATA);
    let selected = ui.selected.borrow();
    if selected.len() < 2 || !selected.contains(&(current.0 as isize, marker)) {
        return Ok(Vec::new());
    }
    let nodes = ui.nodes.borrow();
    selected
        .iter()
        .map(|&(raw, m)| {
            let hwnd = HWND(raw as *mut _);
            let live = nodes
                .iter()
                .any(|n| n.hwnd == raw && n.marker == m && n.interactive)
                && IsWindow(Some(hwnd)).as_bool()
                && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == m
                && crate::desktop::host_lifetime::owns(hwnd);
            // A selected group is one output request, not a best-effort subset.
            live.then_some((hwnd, m))
                .ok_or("Selected drag pin is no longer available")
        })
        .collect()
}
pub(super) fn reconcile(ui: &Ui) {
    let nodes = ui.nodes.borrow();
    let mut group = ui.selected.borrow_mut();
    let was_multi = group.len() > 1;
    group.retain(|&(hwnd, marker)| nodes.iter().any(|n| n.hwnd == hwnd && n.marker == marker));
    if was_multi && group.len() == 1 {
        let last = group[0];
        drop(group);
        drop(nodes);
        refresh_group(&[last]);
    }
}
