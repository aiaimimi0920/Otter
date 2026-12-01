//! Restricted child only. Read geometry inside the admitted window, not names,
//! text, values or patterns. Do not use the live observation/sample protocol.
use super::Request;
use crate::{
    live_window_target::{input_security, Target},
    rect_hierarchy::{hit, Rect, MAX_DEPTH},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
pub(super) struct Scanner {
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
    client: IUIAutomation,
    _apartment: Apartment,
}
fn deny() -> Error {
    Error::from(E_ACCESSDENIED)
}
fn check(target: &Target) -> Result<()> {
    input_security::preflight(target).map_err(|_| deny())?;
    // Unknown display affinity is not permission to inspect the window.
    let mut affinity = 0;
    unsafe { GetWindowDisplayAffinity(target.hwnd(), &mut affinity) }?;
    if affinity != WDA_NONE.0 {
        return Err(deny());
    }
    Ok(())
}
fn geometry(element: &IUIAutomationElement, pid: u32) -> Result<Rect> {
    unsafe {
        if element.CachedProcessId()? != pid as i32 || element.CachedIsPassword()?.as_bool() {
            return Err(deny());
        }
        let r = element.CachedBoundingRectangle()?;
        Ok([r.left, r.top, r.right, r.bottom])
    }
}
impl Scanner {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let apartment = Apartment;
            let client: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // Provider settings are not the selector deadline. The parent's
            // cancellable pipe and Job bound stable-hit refinement off the UI thread.
            client.SetConnectionTimeout(500)?;
            client.SetTransactionTimeout(500)?;
            // Each walker hop should cost one provider round trip, not one
            // per property. Never request text, values, names or input patterns.
            let cache = client.CreateCacheRequest()?;
            for key in [
                UIA_ProcessIdPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_BoundingRectanglePropertyId,
            ] {
                cache.AddProperty(key)?;
            }
            Ok(Self {
                walker: client.ControlViewWalker()?,
                cache,
                client: client.cast()?,
                _apartment: apartment,
            })
        }
    }
    pub fn scan(&self, req: Request) -> Result<Vec<Rect>> {
        let target = Target::bind(HWND(req.hwnd as *mut _))?;
        if target.process_id() != req.pid {
            return Err(deny());
        }
        check(&target)?;
        unsafe {
            let root = self
                .client
                .ElementFromHandleBuildCache(target.hwnd(), &self.cache)?;
            if !hit(geometry(&root, req.pid)?, req.point) {
                return Ok(Vec::new());
            }
            // The input overlay owns the point hit. A global ElementFromPoint
            // spends the provider deadline on the overlay (or another process)
            // before the actual source walk. Start only at the admitted root.
            let rects = if let Some((leaf, ancestors)) = self.native_hit(&target, &root, req)? {
                let mut path = self.under_overlay(leaf, &self.walker, req)?;
                path.extend(ancestors);
                path.truncate(MAX_DEPTH);
                path
            } else {
                self.under_overlay(root, &self.walker, req)?
            };
            check(&target)?;
            Ok(rects)
        }
    }
    // Locate the direct native child without walking dozens of unrelated
    // sibling providers. Verify the complete control-view ancestry before
    // accepting it: a native HWND alone is not a privacy or ownership proof.
    unsafe fn native_hit(
        &self,
        target: &Target,
        root: &IUIAutomationElement,
        req: Request,
    ) -> Result<Option<(IUIAutomationElement, Vec<Rect>)>> {
        let parent = target.hwnd();
        let mut point = POINT {
            x: req.point[0],
            y: req.point[1],
        };
        windows::Win32::Graphics::Gdi::ScreenToClient(parent, &mut point).ok()?;
        let child = ChildWindowFromPointEx(parent, point, CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT);
        if child.is_invalid() || child == parent {
            return Ok(None);
        }
        let mut pid = 0;
        GetWindowThreadProcessId(child, Some(&mut pid));
        if pid != req.pid || GetParent(child)? != parent {
            return Err(deny());
        }
        let leaf = self
            .client
            .ElementFromHandleBuildCache(child, &self.cache)?;
        let mut node = leaf.clone();
        let mut ancestors = Vec::new();
        for _ in 0..MAX_DEPTH {
            if !hit(geometry(&node, req.pid)?, req.point) {
                return Err(deny());
            }
            if self.client.CompareElements(&node, root)?.as_bool() {
                return Ok(Some((leaf, ancestors)));
            }
            node = self.walker.GetParentElementBuildCache(&node, &self.cache)?;
            ancestors.push(geometry(&node, req.pid)?);
        }
        Err(deny())
    }
    /// Do not hide the overlay or forward mouse events. Descend only into a
    /// containing branch of the window cached before showing the selector.
    unsafe fn under_overlay(
        &self,
        mut node: IUIAutomationElement,
        walker: &IUIAutomationTreeWalker,
        req: Request,
    ) -> Result<Vec<Rect>> {
        let mut path = vec![geometry(&node, req.pid)?];
        let mut remaining = 64;
        while path.len() < MAX_DEPTH && remaining > 0 {
            let Ok(mut sibling) = walker.GetFirstChildElementBuildCache(&node, &self.cache) else {
                break;
            };
            let next = loop {
                if remaining == 0 {
                    break None;
                }
                remaining -= 1;
                if sibling.CachedProcessId()? == req.pid as i32 {
                    let r = sibling.CachedBoundingRectangle()?;
                    let bounds = [r.left, r.top, r.right, r.bottom];
                    if hit(bounds, req.point) {
                        if sibling.CachedIsPassword()?.as_bool() {
                            return Err(deny());
                        }
                        break Some((sibling, bounds));
                    }
                }
                let Ok(other) = walker.GetNextSiblingElementBuildCache(&sibling, &self.cache)
                else {
                    break None;
                };
                sibling = other;
            };
            let Some((child, r)) = next else { break };
            node = child;
            path.push(r);
        }
        path.reverse();
        Ok(path)
    }
}
