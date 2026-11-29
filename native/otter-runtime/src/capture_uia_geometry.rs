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
        if element.CurrentProcessId()? != pid as i32 || element.CurrentIsPassword()?.as_bool() {
            return Err(deny());
        }
        let r = element.CurrentBoundingRectangle()?;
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
            // cancellable pipe and Job enforce the independent 40 ms budget.
            client.SetConnectionTimeout(500)?;
            client.SetTransactionTimeout(500)?;
            Ok(Self {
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
            let root = self.client.ElementFromHandle(target.hwnd())?;
            if !hit(geometry(&root, req.pid)?, req.point) {
                return Ok(Vec::new());
            }
            let walker = self.client.ControlViewWalker()?;
            let point = POINT {
                x: req.point[0],
                y: req.point[1],
            };
            let mut result = None;
            if let Ok(mut e) = self.client.ElementFromPoint(point) {
                let mut path = Vec::new();
                for _ in 0..MAX_DEPTH {
                    // The transparent selector itself normally receives the hit.
                    if e.CurrentProcessId()? != req.pid as i32 {
                        break;
                    }
                    path.push(geometry(&e, req.pid)?);
                    if self.client.CompareElements(&e, &root)?.as_bool() {
                        result = Some(path);
                        break;
                    }
                    let Ok(parent) = walker.GetParentElement(&e) else {
                        break;
                    };
                    e = parent;
                }
            }
            let rects = match result {
                Some(path) => path,
                None => Self::under_overlay(root, &walker, req)?,
            };
            check(&target)?;
            Ok(rects)
        }
    }
    /// Do not hide the overlay or forward mouse events. Descend only into a
    /// containing branch of the window cached before showing the selector.
    unsafe fn under_overlay(
        mut node: IUIAutomationElement,
        walker: &IUIAutomationTreeWalker,
        req: Request,
    ) -> Result<Vec<Rect>> {
        let mut path = vec![geometry(&node, req.pid)?];
        let mut remaining = 64;
        while path.len() < MAX_DEPTH && remaining > 0 {
            let Ok(mut sibling) = walker.GetFirstChildElement(&node) else {
                break;
            };
            let next = loop {
                if remaining == 0 {
                    break None;
                }
                remaining -= 1;
                if sibling.CurrentProcessId()? == req.pid as i32 {
                    let r = sibling.CurrentBoundingRectangle()?;
                    let bounds = [r.left, r.top, r.right, r.bottom];
                    if hit(bounds, req.point) {
                        if sibling.CurrentIsPassword()?.as_bool() {
                            return Err(deny());
                        }
                        break Some((sibling, bounds));
                    }
                }
                let Ok(other) = walker.GetNextSiblingElement(&sibling) else {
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
