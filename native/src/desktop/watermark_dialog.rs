//! Export adapter for the shared Graphite watermark sheet. The document remains owned by
//! the main pump, including while the nested editor is open. No nested GetMessage loop.
use super::{refresh_mark, worker::Preview, Mark, Panel};
use crate::{
    desktop::{
        export::preview_surface::lens::Outcome, image::Image, paired_watermark::profile,
        preferences_dialog::WatermarkSheet,
    },
    ui_text::{format as tr_fmt, text as tr},
};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
};
use windows::core::{Error, Result as WinResult};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, KillTimer, SetTimer, MSG};

pub(super) const POLL: usize = 0x574f;
type Publication = JoinHandle<Result<Mark, String>>;

#[derive(Default)]
struct Exchange {
    requested: Cell<bool>,
    app: OnceCell<Option<String>>,
    save: RefCell<Option<Publication>>,
}

impl Drop for Exchange {
    fn drop(&mut self) {
        // A forced shutdown cannot detach an already-authorized atomic publication.
        if let Some(worker) = self.save.get_mut().take() {
            if !matches!(worker.join(), Ok(Ok(_))) {
                eprintln!("native-export: watermark publication failed during shutdown");
            }
        }
    }
}

pub(super) struct Editor {
    pub(super) root: Option<PathBuf>,
    baseline: Mark,
    shared: Rc<Exchange>,
    sheet: Rc<RefCell<Option<WatermarkSheet>>>,
}

impl Editor {
    pub(super) fn new(mark: &Mark) -> Self {
        Self {
            root: None,
            baseline: mark.clone(),
            shared: Rc::default(),
            sheet: Rc::default(),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.sheet.try_borrow().map_or(true, |v| v.is_some())
    }

    pub(super) fn keys(&self) -> WatermarkKeys {
        WatermarkKeys(Rc::downgrade(&self.sheet))
    }
}

pub(in crate::desktop) struct WatermarkContext {
    preview: Preview,
    shared: Rc<Exchange>,
    root: Option<PathBuf>,
    baseline: Mark,
    deferred: Option<Mark>,
}

impl otter_preferences_ui::WatermarkContext for WatermarkContext {
    fn update(&mut self, mark: &Mark, diagnostic: bool) {
        self.update(mark, diagnostic);
    }
    fn poll(&mut self) -> bool {
        self.poll()
    }
    fn save_default(&mut self, mark: &Mark) -> Result<(), String> {
        self.save_default(mark)
    }
    fn lens_labels(&self, enabled: bool, valid: bool, xray: bool) -> (String, String) {
        self.lens_labels(enabled, valid, xray)
    }
    fn image(&self, xray: bool) -> Option<&Image> {
        self.image(xray)
    }
}

impl WatermarkContext {
    pub(in crate::desktop) fn update(&mut self, mark: &Mark, diagnostic: bool) {
        if diagnostic {
            self.preview.enable_diagnostic();
        }
        // The resolver can borrow the document. Ask its owner on the next tick, only when
        // a valid, enabled template actually uses sourceApp. Never keep a pointer to Panel.
        self.shared.requested.set(false);
        if self.shared.app.get().is_none() {
            let _ = mark.app(&|| {
                self.shared.requested.set(true);
                None
            });
        }
        if self.shared.requested.get() {
            self.deferred = Some(mark.clone());
        } else {
            self.deferred = None;
            self.preview
                .mark(mark, &|| self.shared.app.get().cloned().flatten());
        }
    }

    pub(in crate::desktop) fn poll(&mut self) -> bool {
        if self.shared.requested.get() {
            return true;
        }
        if let Some(mark) = self.deferred.take() {
            self.update(&mark, false);
        }
        self.preview.poll()
    }

    pub(in crate::desktop) fn image(&self, xray: bool) -> Option<&Image> {
        if self.deferred.is_some() {
            return None;
        }
        if !xray {
            return self.preview.thumbnail.as_ref();
        }
        match &self.preview.diagnostic {
            Some(Outcome::Ready { residual, .. }) => Some(residual),
            _ => None,
        }
    }

    pub(in crate::desktop) fn lens_labels(
        &self,
        enabled: bool,
        valid: bool,
        xray: bool,
    ) -> (String, String) {
        let status = if !valid {
            "watermark-invalid"
        } else if !enabled {
            "watermark-lens-disabled"
        } else if self.deferred.is_some() {
            "watermark-lens-pending"
        } else {
            match self.preview.diagnostic.as_ref() {
                Some(Outcome::Ready { hit, psnr, .. }) => {
                    let status = if !xray {
                        tr("watermark-lens-reference").into()
                    } else if let Some(hit) = hit {
                        tr_fmt(
                            "watermark-lens-check",
                            &[
                                ("alg", hit.algorithm.code().into()),
                                ("payload", hit.payload.clone().into()),
                            ],
                        )
                    } else {
                        tr("watermark-detect-none-short").into()
                    };
                    let quality = tr_fmt(
                        "watermark-lens-psnr",
                        &[("value", format!("{psnr:.1}").into())],
                    );
                    return (status, quality);
                }
                Some(Outcome::TooSmall) => "watermark-lens-too-small",
                Some(Outcome::Invalid) => "watermark-lens-invalid",
                None if matches!(self.preview.result, Some(Err(_))) => "watermark-lens-unavailable",
                None => "watermark-lens-pending",
            }
        };
        (tr(status).into(), String::new())
    }

    pub(in crate::desktop) fn save_default(&mut self, mark: &Mark) -> Result<(), String> {
        let failure = || tr("watermark-default-failed").to_owned();
        let root = self.root.clone().ok_or_else(failure)?;
        let mut slot = self.shared.save.borrow_mut();
        if slot.is_some() || !mark.valid() {
            return Err(failure());
        }
        let before = self.baseline.clone();
        let next = mark.clone();
        *slot = Some(
            spawn_typed("otter-watermark-default", move || {
                profile::write_local_settings(&root, &before, &next).map(|_| next)
            })
            .map_err(|_| failure())?,
        );
        Ok(())
    }
}

pub(super) unsafe fn open(hwnd: HWND, panel: &mut Panel) -> WinResult<()> {
    let editor = &mut panel.watermark_editor;
    if editor.is_open() {
        return Ok(());
    }
    let mode = panel
        .remember
        .profile
        .as_ref()
        .map(|p| p.ui_theme())
        .unwrap_or(neuro_mini_ui::theme::Preference::Dark);
    editor.shared.requested.set(false);
    let context = WatermarkContext {
        preview: panel.preview.fork(),
        shared: editor.shared.clone(),
        root: editor.root.clone(),
        baseline: editor.baseline.clone(),
        deferred: None,
    };
    let sheet = WatermarkSheet::open_export(hwnd, &panel.mark, mode, context)?;
    if SetTimer(Some(hwnd), POLL, 30, None) == 0 {
        return Err(Error::from_win32());
    }
    *editor.sheet.borrow_mut() = Some(sheet);
    Ok(())
}

pub(super) unsafe fn poll(hwnd: HWND, panel: &mut Panel) -> WinResult<bool> {
    let editor = &mut panel.watermark_editor;
    let Ok(mut guard) = editor.sheet.try_borrow_mut() else {
        return Ok(false);
    };
    let Some(sheet) = guard.as_mut() else {
        return Ok(false);
    };
    if editor.shared.requested.replace(false) {
        editor.shared.app.get_or_init(&panel.resolve);
    }
    if !sheet.is_done() {
        return Ok(false);
    }
    let mut slot = editor.shared.save.borrow_mut();
    if slot.as_ref().is_some_and(|job| !job.is_finished()) {
        let _ = EnableWindow(sheet.hwnd(), false);
        return Ok(false);
    }
    if let Some(job) = slot.take() {
        match job.join() {
            Ok(Ok(saved)) => editor.baseline = saved,
            _ if IsWindow(Some(sheet.hwnd())).as_bool() => {
                let _ = EnableWindow(sheet.hwnd(), true);
                sheet.save_error(tr("watermark-default-failed").into());
                return Ok(false);
            }
            _ => panel.custom_status = Some(tr("watermark-default-failed").into()),
        }
    }
    drop(slot);
    let _ = KillTimer(Some(hwnd), POLL);
    let mark = sheet.take_result();
    *guard = None;
    drop(guard);
    if let Some(mark) = mark {
        panel.mark = mark;
        refresh_mark(hwnd, panel)?;
    }
    Ok(true)
}

// Route modeless keyboard input without borrowing a document or trusting a reused HWND.
#[derive(Default, Clone)]
pub(in crate::desktop) struct WatermarkKeys(Weak<RefCell<Option<WatermarkSheet>>>);

impl WatermarkKeys {
    pub(in crate::desktop) unsafe fn translate(&self, msg: &MSG) -> bool {
        let Some(sheet) = self.0.upgrade() else {
            return false;
        };
        let Ok(mut guard) = sheet.try_borrow_mut() else {
            return false;
        };
        guard
            .as_mut()
            .is_some_and(|sheet| !sheet.is_done() && sheet.translate(msg))
    }
}

#[cfg(test)]
#[test]
fn export_watermark_detached_preview_never_publishes_or_resolves_unneeded_context() {
    let mut mark = Mark {
        pattern: "{sourceApp}".into(),
        ..Mark::default()
    };
    let mut context = WatermarkContext {
        preview: Preview::new(super::Source {
            image: Image {
                width: 2,
                height: 2,
                pixels: vec![255; 16].into(),
            },
            editor: Default::default(),
            opacity: 1.,
            style: Default::default(),
        }),
        shared: Rc::default(),
        root: None,
        baseline: mark.clone(),
        deferred: None,
    };
    context.update(&mark, false);
    assert!(!context.shared.requested.get());
    mark.enabled = true;
    context.update(&mark, false);
    assert!(context.shared.requested.get());
    assert!(context.image(false).is_none());
    assert!(context.save_default(&mark).is_err());
    assert!(context.shared.save.borrow().is_none());
    assert!(!context.baseline.enabled);
    mark.enabled = false;
    context.update(&mark, false);
    assert!(context.deferred.is_none());
    assert!(!context.shared.requested.get());
}
