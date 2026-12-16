//! Retired per-document bottom triangle drawer owner: all node execution/relay toggles, manual Run,
//! and per-port visibility controls now live inside PinSettings Tab 3 (`节点`).
use super::*;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "workspace_node_drawer_tests.rs"]
mod tests;

pub(super) struct Open(std::convert::Infallible);

pub(super) unsafe fn sync(app: &mut Application) -> Result<()> {
    app.chrome.ui.drawers.borrow_mut().clear();
    for doc in &app.documents {
        if !doc.state.click.active() {
            doc.state.click.chrome.take();
        }
    }
    Ok(())
}

pub(super) fn snapshot(_ui: &Ui, _n: &Node) -> Option<(bool, bool)> {
    None
}

pub(in crate::desktop::application) unsafe fn tab(
    _binding: &Binding,
    _host: HWND,
    _expanded: bool,
) {
}

pub(super) fn handles(_ui: &Ui) -> Vec<HWND> {
    Vec::new()
}

pub(super) fn moving(_ui: &Ui, _host: HWND) -> Vec<HWND> {
    Vec::new()
}

pub(super) fn idle(_ui: &Ui) -> bool {
    true
}

pub(super) fn cancel(_ui: &Ui) {}

pub(super) unsafe fn geometry(_ui: &Ui) -> Result<()> {
    Ok(())
}

pub(super) unsafe fn translate(_ui: &Ui, _msg: &MSG) -> bool {
    false
}
