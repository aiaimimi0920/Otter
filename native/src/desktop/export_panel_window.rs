//! A document owns the export draft until the main pump observes the closed HWND.
//! Never run a nested DialogBox loop here: only Application can publish new pins.
use super::*;
#[cfg(test)]
use crate::desktop::application::appearance::Shared;
use crate::desktop::{modal_scope::ExportGuard, State};
use otter_core::export_zoom_policy::PinZoomSnapshot;
use std::cell::UnsafeCell;
use windows::core::Error;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

pub(in crate::desktop) struct Window<'a> {
    hwnd: HWND,
    // Win32 holds a stable pointer, even when Application moves its document list.
    // Only the procedure uses the draft until WM_NCDESTROY removes the binding.
    draft: Box<UnsafeCell<Panel<'a>>>,
    _guard: Option<ExportGuard>,
}

impl<'a> Window<'a> {
    unsafe fn create(owner: HWND, panel: Panel<'a>, host: Option<&State>) -> Result<Self> {
        if !IsWindowEnabled(owner).as_bool() {
            return Err(Error::from(E_ABORT));
        }
        #[cfg(test)]
        let started = std::time::Instant::now();
        let tpl = template::template(panel.long, panel.beautify.enabled);
        let mut draft = Box::new(UnsafeCell::new(panel));
        let result = CreateDialogIndirectParamW(
            None,
            tpl.as_ptr().cast(),
            Some(owner),
            Some(procedure),
            LPARAM(draft.get() as isize),
        );
        let hwnd = match result {
            Ok(h) => h,
            Err(e) => return Err(draft.get_mut().fatal.take().unwrap_or(e)),
        };
        let mut window = Self {
            hwnd,
            draft,
            _guard: None,
        };
        if !window.bound() {
            return Err(window
                .draft
                .get_mut()
                .fatal
                .take()
                .unwrap_or_else(|| Error::from(E_ABORT)));
        }
        window._guard = host.map(|s| {
            s.modals
                .enter_export_with_keys(hwnd, window.draft.get_mut().watermark_editor.keys())
        });
        // Let DefDlgProc finish first-show focus, font and DPI changes without
        // exposing template rectangles or partially painted child windows.
        #[cfg(test)]
        let created = started.elapsed();
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        // DefDlgProc normally keeps the hidden layout. Only refit if first show
        // changed its DPI, font metrics or size; never print an extra transparent frame.
        if window.bound() && (*window.draft.get()).viewport.needs_refit(hwnd)? {
            SendMessageW(hwnd, scroll::REFIT, Some(WPARAM(1)), None);
        }
        if !window.bound() {
            return Err(window
                .draft
                .get_mut()
                .fatal
                .take()
                .unwrap_or_else(|| Error::from(E_ABORT)));
        }
        use windows::Win32::Graphics::Gdi::*;
        RedrawWindow(
            Some(hwnd),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME | RDW_UPDATENOW,
        )
        .ok()?;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        #[cfg(test)]
        if std::env::var_os("OTTER_NATIVE_SMOKE_TIMING").is_some() {
            eprintln!(
                "export window: created {created:?}, visible {:?}",
                started.elapsed()
            );
        }
        Ok(window)
    }

    pub(in crate::desktop::export_job) unsafe fn bound(&self) -> bool {
        GetWindowLongPtrW(self.hwnd, USER) == self.draft.get() as isize
    }

    pub(in crate::desktop::export_job) unsafe fn finish(mut self) -> Result<Option<Choice>> {
        if self.bound() {
            return Err(Error::from(E_ABORT));
        }
        let draft = self.draft.get_mut();
        match draft.fatal.take() {
            Some(error) => Err(error),
            None => Ok(draft.value.take()),
        }
    }
}

impl Drop for Window<'_> {
    fn drop(&mut self) {
        unsafe {
            if self.bound() {
                close(self.hwnd);
                if self.bound() {
                    SetWindowLongPtrW(self.hwnd, USER, 0);
                }
            }
        }
    }
}

pub(super) unsafe fn close(hwnd: HWND) {
    let owner = GetWindow(hwnd, GW_OWNER).ok();
    if let Err(e) = DestroyWindow(hwnd) {
        eprintln!("native-export-close: {e}");
    } else if let Some(owner) = owner {
        // A sent command may close the dialog inside GetMessageW. Wake the
        // outer pump so it can consume the choice even without further input.
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
    }
}

pub(in crate::desktop::export_job) unsafe fn open(
    owner: HWND,
    host: &State,
    source: Source,
    stem: String,
    preference: &preference::Preference,
    app: Option<String>,
    zoom: Option<PinZoomSnapshot>,
) -> Result<Window<'static>> {
    let mut panel = prepare(
        owner,
        source,
        stem,
        super::super::default_export_directory(),
        preference,
        move || app.clone(),
        zoom,
        Some(&host.appearance),
    )?;
    // Only a production export has a policy destination. Detached previews and fixtures never
    // fall back to the user's LOCALAPPDATA when the explicit save-default action is invoked.
    panel.watermark_editor.root = crate::desktop::paired_watermark::profile::root();
    Window::create(owner, panel, Some(host))
}

// These isolated control fixtures have no Application; drive the same window locally.
#[cfg(test)]
pub(super) unsafe fn choose_remembered(
    hwnd: HWND,
    source: Source,
    stem: String,
    default_dir: PathBuf,
    preference: &preference::Preference,
    resolve: &dyn Fn() -> Option<String>,
    snapshot: Option<PinZoomSnapshot>,
    profile: Option<&Shared>,
    host: Option<&State>,
) -> Result<Option<Choice>> {
    let panel = prepare(
        hwnd,
        source,
        stem,
        default_dir,
        preference,
        resolve,
        snapshot,
        profile,
    )?;
    let keys = panel.watermark_editor.keys();
    let window = Window::create(hwnd, panel, host)?;
    let mut msg = MSG::default();
    while window.bound() {
        match GetMessageW(&mut msg, None, 0, 0).0 {
            -1 => return Err(Error::from_win32()),
            0 => {
                PostQuitMessage(msg.wParam.0 as i32);
                return Err(Error::from(E_ABORT));
            }
            _ => {}
        }
        if !window.bound()
            || !(keys.translate(&msg) || IsDialogMessageW(window.hwnd, &msg).as_bool())
        {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    window.finish()
}
