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
        UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
    },
};

struct Apartment;
// This private worker bypasses desktop startup. UIA bounds and the pipe
// point are physical; never pass them to DPI-virtualized ScreenToClient.
struct Physical(DPI_AWARENESS_CONTEXT);
impl Physical {
    fn enter() -> Result<Self> {
        let old =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if old.0.is_null() {
            Err(Error::from_win32())
        } else {
            Ok(Self(old))
        }
    }
}
impl Drop for Physical {
    fn drop(&mut self) {
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}
/// Libtest bypasses desktop startup. Keep owned window creation, row bounds and
/// synthetic selector coordinates in the same physical pixels as the real worker.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn physical_pixels_for_test() -> impl Drop {
    Physical::enter().expect("set capture fixture thread DPI")
}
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
    _physical: Physical,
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
            let physical = Physical::enter()?;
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
                _physical: physical,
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
    // Descend bounded same-PID native child HWNDs without walking unrelated
    // sibling providers. Verify full control-view ancestry before accepting it.
    unsafe fn native_hit(
        &self,
        target: &Target,
        root: &IUIAutomationElement,
        req: Request,
    ) -> Result<Option<(IUIAutomationElement, Vec<Rect>)>> {
        let mut cur = target.hwnd();
        for _ in 0..MAX_DEPTH {
            let mut point = POINT {
                x: req.point[0],
                y: req.point[1],
            };
            windows::Win32::Graphics::Gdi::ScreenToClient(cur, &mut point).ok()?;
            let next = ChildWindowFromPointEx(cur, point, CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT);
            if next.is_invalid() || next == cur {
                break;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(next, Some(&mut pid));
            if pid != req.pid || GetParent(next)? != cur {
                return Err(deny());
            }
            cur = next;
        }
        if cur == target.hwnd() {
            return Ok(None);
        }
        let leaf = self.client.ElementFromHandleBuildCache(cur, &self.cache)?;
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
    /// Do not hide the overlay or forward mouse events. Descend into the tightest
    /// containing branch of the window cached before showing the selector so
    /// full-window backdrop siblings do not mask actual UI controls underneath.
    unsafe fn under_overlay(
        &self,
        mut node: IUIAutomationElement,
        walker: &IUIAutomationTreeWalker,
        req: Request,
    ) -> Result<Vec<Rect>> {
        let area_of = |[l, t, r, b]: Rect| -> i64 {
            (i64::from(r) - i64::from(l)).max(0) * (i64::from(b) - i64::from(t)).max(0)
        };
        let mut path = vec![geometry(&node, req.pid)?];
        let mut remaining = 192usize;
        while path.len() < MAX_DEPTH && remaining > 0 {
            let Ok(mut sibling) = walker.GetFirstChildElementBuildCache(&node, &self.cache) else {
                break;
            };
            let parent_area = path.last().copied().map(area_of).unwrap_or(i64::MAX);
            let mut best: Option<(IUIAutomationElement, Rect, i64)> = None;
            let mut level_steps = 48usize;
            let mut post_tight_hits = 0usize;
            while remaining > 0 && level_steps > 0 {
                remaining -= 1;
                level_steps -= 1;
                if sibling.CachedProcessId()? == req.pid as i32 {
                    let r = sibling.CachedBoundingRectangle()?;
                    let bounds = [r.left, r.top, r.right, r.bottom];
                    if hit(bounds, req.point) {
                        if sibling.CachedIsPassword()?.as_bool() {
                            return Err(deny());
                        }
                        let area = area_of(bounds);
                        if area > 0 && best.as_ref().is_none_or(|(_, _, ba)| area < *ba) {
                            best = Some((sibling.clone(), bounds, area));
                            post_tight_hits = 0;
                        }
                    }
                }
                if let Some((_, _, ba)) = &best {
                    if *ba <= parent_area / 4 {
                        post_tight_hits += 1;
                        if post_tight_hits >= 10 {
                            break;
                        }
                    }
                }
                let Ok(other) = walker.GetNextSiblingElementBuildCache(&sibling, &self.cache)
                else {
                    break;
                };
                sibling = other;
            }
            let Some((child, r, _)) = best else { break };
            node = child;
            path.push(r);
        }
        path.reverse();
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_source_uia_test_window::Window as Source;
    use std::sync::mpsc;

    #[test]
    fn scanner_holds_per_monitor_dpi_and_restores_thread_context_on_drop() {
        unsafe {
            let initial = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
            assert!(!initial.0.is_null());
            let _restore = Physical(initial);
            let scanner = Scanner::new().unwrap();
            assert!(AreDpiAwarenessContextsEqual(
                GetThreadDpiAwarenessContext(),
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
            )
            .as_bool());
            drop(scanner);
            assert!(AreDpiAwarenessContextsEqual(
                GetThreadDpiAwarenessContext(),
                DPI_AWARENESS_CONTEXT_UNAWARE
            )
            .as_bool());
        }
    }

    #[test]
    fn native_hit_descends_nested_same_pid_child_and_denies_password() {
        let (tx, rx) = mpsc::sync_channel(1);
        let (stop, stopped) = mpsc::channel::<()>();
        let owner = std::thread::spawn(move || unsafe {
            let window = Source::new();
            let container = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WS_CHILD | WS_VISIBLE,
                8,
                72,
                220,
                80,
                Some(window.hwnd),
                None,
                None,
                None,
            )
            .unwrap();
            let nested = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("LISTBOX"),
                None,
                WS_CHILD | WS_VISIBLE,
                4,
                4,
                200,
                64,
                Some(container),
                None,
                None,
                None,
            )
            .unwrap();
            for _ in 0..72 {
                let sibling = CreateWindowExW(
                    Default::default(),
                    w!("BUTTON"),
                    None,
                    WS_CHILD | WS_VISIBLE,
                    1,
                    1,
                    5,
                    5,
                    Some(window.hwnd),
                    None,
                    None,
                    None,
                )
                .unwrap();
                SetWindowPos(
                    sibling,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )
                .unwrap();
            }
            let rect = |hwnd| {
                // The selector sends physical coordinates even when the HWND
                // belongs to a DPI-unaware application.
                let _scope = Physical::enter().unwrap();
                let mut r = RECT::default();
                GetWindowRect(hwnd, &mut r).unwrap();
                [r.left, r.top, r.right, r.bottom]
            };
            let pass = rect(GetDlgItem(Some(window.hwnd), 102).unwrap());
            tx.send((
                window.hwnd.0 as usize,
                rect(window.hwnd),
                rect(container),
                rect(nested),
                pass,
            ))
            .unwrap();
            while matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                Source::pump();
                MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
            }
        });
        let (hwnd, root_rect, container_rect, nested_rect, pass_rect) = rx.recv().unwrap();
        let pid = std::process::id();
        let scanner = Scanner::new().unwrap();
        let target = Target::bind(HWND(hwnd as *mut _)).unwrap();
        unsafe {
            let root = scanner
                .client
                .ElementFromHandleBuildCache(target.hwnd(), &scanner.cache)
                .unwrap();
            let nested_req = Request {
                hwnd,
                pid,
                point: [nested_rect[0] + 6, nested_rect[1] + 6],
            };
            for attempt in ["first", "repeat"] {
                let start = std::time::Instant::now();
                let (leaf, ancestors) = scanner
                    .native_hit(&target, &root, nested_req)
                    .unwrap()
                    .expect("nested control should resolve via native_hit");
                let mut path = scanner
                    .under_overlay(leaf, &scanner.walker, nested_req)
                    .unwrap();
                path.extend(ancestors);
                for expected in [nested_rect, container_rect, root_rect] {
                    assert!(path.contains(&expected), "{attempt}: {path:?}");
                }
                eprintln!(
                    "owned nested HWND, {attempt} geometry: {:?}",
                    start.elapsed()
                );
            }

            let pass_req = Request {
                hwnd,
                pid,
                point: [pass_rect[0] + 4, pass_rect[1] + 4],
            };
            assert!(scanner.native_hit(&target, &root, pass_req).is_err());
        }
        drop(stop);
        owner.join().unwrap();
    }
}
