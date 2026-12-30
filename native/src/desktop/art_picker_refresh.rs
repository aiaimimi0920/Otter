//! Drive the shared background job while DialogBox owns the UI thread. Never borrow it across Win32 calls.
use super::*;
use desktop::capability_catalog::{Catalog, CatalogError};

pub(super) const TIMER: usize = 0xA705;

#[derive(Clone, Default)]
pub(in crate::desktop) struct Frame {
    pub(super) catalog: Option<Rc<Loaded>>,
    pub(super) loading: bool,
    pub(super) failure: Option<CatalogError>,
}
impl Frame {
    pub(super) fn status(&self, empty: bool) -> &'static str {
        if self.loading {
            crate::ui_text::text("art-picker-loading")
        } else if let Some(error) = self.failure {
            crate::ui_text::text(error.key())
        } else if self.catalog.is_none() {
            crate::ui_text::text("art-picker-not-loaded")
        } else if empty {
            crate::ui_text::text("art-picker-empty")
        } else {
            ""
        }
    }
    pub(in crate::desktop) fn capture(shared: &RefCell<Catalog>) -> Self {
        let c = shared.borrow();
        Self {
            catalog: c.loaded.clone(),
            loading: c.job.is_busy() || c.requested,
            failure: c.failure,
        }
    }
    pub(in crate::desktop) fn step(shared: &RefCell<Catalog>, start: bool) -> Self {
        shared.borrow_mut().picker_step(start);
        Self::capture(shared)
    }
    pub(super) fn displayed(&self) -> Option<Rc<Loaded>> {
        if self.loading || self.failure.is_some() {
            None
        } else {
            self.catalog.clone()
        }
    }
}

impl Ui<'_> {
    pub(super) fn selection(&self, index: usize) -> Outcome {
        let Some(catalog) = self.frame.borrow().displayed() else {
            return Outcome::Cancel;
        };
        if self
            .context
            .initial
            .catalog
            .as_ref()
            .is_some_and(|old| Rc::ptr_eq(old, &catalog))
        {
            Outcome::Select(index)
        } else {
            Outcome::Updated(index, catalog)
        }
    }
}
impl Outcome {
    // Bind only the list actually shown. Both callers still verify source, authorization and Rc identity.
    pub(in crate::desktop) fn bind(&self, catalog: &mut Option<Rc<Loaded>>) {
        if let Self::Updated(_, shown) = self {
            *catalog = Some(shown.clone());
        }
    }
}
pub(super) unsafe fn initialize(hwnd: HWND, ui: &Ui<'_>) -> Result<()> {
    let initial = &ui.context.initial;
    if !ui.context.session_end.paused()
        && (initial.loading || (initial.catalog.is_none() && initial.failure.is_none()))
    {
        begin(hwnd, ui, !initial.loading)?;
    } else {
        refresh(hwnd, ui);
    }
    Ok(())
}
unsafe fn begin(hwnd: HWND, ui: &Ui<'_>, start: bool) -> Result<()> {
    if SetTimer(Some(hwnd), TIMER, 80, None) == 0 {
        return Err(Error::from_win32());
    }
    let frame = (ui.context.step)(start);
    if !frame.loading {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    ui.frame.replace(frame);
    refresh(hwnd, ui);
    Ok(())
}
pub(super) unsafe fn retry(hwnd: HWND, ui: &Ui<'_>) {
    if ui.frame.borrow().loading || ui.context.session_end.paused() {
        return;
    }
    let _ = SetFocus(GetDlgItem(Some(hwnd), SEARCH).ok());
    if begin(hwnd, ui, true).is_err() {
        ui.frame.borrow_mut().failure = Some(CatalogError::ConnectionFailed);
        refresh(hwnd, ui);
    }
}
pub(super) unsafe fn poll(hwnd: HWND, ui: &Ui<'_>) {
    if !ui.frame.borrow().loading || ui.context.session_end.paused() {
        return;
    }
    let frame = (ui.context.step)(false);
    if !frame.loading {
        let _ = KillTimer(Some(hwnd), TIMER);
        ui.frame.replace(frame);
        refresh(hwnd, ui);
    }
}
