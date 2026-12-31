//! Modal capture waiting UI; set capture exclusion before starting workers, and keep pumping after cancellation until background resources are released.
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    capture_dynamic::{Mode, Outcome},
    capture_job::{CaptureJob, PreparedCapture, RawCaptureJob},
    desktop::{
        modal_shell::{self, controls::Style},
        strip_theme,
    },
};
use otter_core::unwind::AnyResult;
use std::cell::{Cell, RefCell};
use windows::core::HSTRING;
#[cfg(test)]
use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, RECT, WAIT_FAILED, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
#[path = "capture_wait_hidden.rs"]
mod hidden;
#[path = "capture_wait_layout.rs"]
mod layout;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const TIMER: usize = 0x4f66;
type Factory<T> = Box<dyn FnOnce() -> std::io::Result<CaptureJob<T>>>;
type RawFactory = Box<dyn FnOnce() -> std::io::Result<RawCaptureJob>>;

pub(super) struct Common {
    result: RefCell<Option<Result<Option<AnyResult>, String>>>,
    cancelling: Cell<bool>,
    terminal: RefCell<Option<String>>,
    protect: bool,
    quiet: bool,
    cancellable: bool,
    anchor: Option<RECT>,
    scene: layout::Scene,
    factory: RefCell<Option<RawFactory>>,
    job: RefCell<Option<RawCaptureJob>>,
}

#[repr(transparent)]
struct Input<T = Outcome>(Common, std::marker::PhantomData<fn() -> T>);
impl<T> std::ops::Deref for Input<T> {
    type Target = Common;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T> std::ops::DerefMut for Input<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl<T: Send + 'static> Input<T> {
    fn new(factory: Factory<T>, protect: bool) -> Self {
        Self(
            Common {
                result: RefCell::new(None),
                cancelling: Cell::new(false),
                terminal: RefCell::new(None),
                protect,
                quiet: false,
                cancellable: true,
                anchor: None,
                scene: layout::Scene::Capture,
                factory: RefCell::new(Some(Box::new(move || factory().map(CaptureJob::into_raw)))),
                job: RefCell::new(None),
            },
            std::marker::PhantomData,
        )
    }
    fn into_result(self) -> Result<Option<T>, String> {
        Self::downcast_result(self.0.result.into_inner()).unwrap_or(Ok(None))
    }
    #[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
    fn take_result(&self) -> Option<Result<Option<T>, String>> {
        Self::downcast_result(self.0.result.borrow_mut().take())
    }
    fn downcast_result(
        raw: Option<Result<Option<AnyResult>, String>>,
    ) -> Option<Result<Option<T>, String>> {
        raw.map(|res| {
            res.map(|opt| opt.map(|any| *any.downcast::<T>().expect("capture modal output")))
        })
    }
}

impl Common {
    pub(super) fn has_result(&self) -> bool {
        self.result.borrow().is_some()
    }
    fn start(&self) -> Option<Result<(), String>> {
        let factory = self.factory.borrow_mut().take()?;
        Some(match factory() {
            Ok(job) => {
                self.job.replace(Some(job));
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        })
    }
    fn poll_ready(&self) -> bool {
        let ready = self
            .job
            .borrow_mut()
            .as_mut()
            .and_then(RawCaptureJob::take_ready);
        let Some(result) = ready else {
            return false;
        };
        let result = if let Some(error) = self.terminal.borrow_mut().take() {
            Err(error)
        } else if self.cancelling.get() {
            Ok(None)
        } else {
            result.map(Some)
        };
        self.result.replace(Some(result));
        self.job.borrow_mut().take();
        true
    }
    fn fail(&self, error: String) {
        self.result.replace(Some(Err(error)));
        self.job.borrow_mut().take();
    }
    fn cancel_job(&self) {
        if let Some(job) = self.job.borrow().as_ref() {
            job.cancel();
        }
    }
    pub(super) fn drop_job(&self) {
        self.job.borrow_mut().take();
    }
    pub(super) fn completion_handle(&self) -> Option<HANDLE> {
        use std::os::windows::io::AsRawHandle;
        self.job
            .borrow()
            .as_ref()
            .and_then(|job| job.completion_handle().map(|h| HANDLE(h.as_raw_handle())))
    }
}

/// The caller ensures one active request, hides original windows, and revalidates document/window generations on return; this function publishes no screenshots.
///
/// # Safety
/// owner must be live and belong to the calling thread; call on its UI thread and never destroy stack-allocated modal state during the call.
pub unsafe fn show(
    owner: HWND,
    screen: RECT,
    mode: Mode,
    standard_region: bool,
    gain: f32,
) -> Result<Option<Outcome>, String> {
    run(owner, raw_input(screen, mode, standard_region, gain))
}
fn raw_input(screen: RECT, mode: Mode, standard_region: bool, gain: f32) -> Input {
    let mut input = Input::new(
        Box::new(move || CaptureJob::start(screen, mode, standard_region, gain)),
        true,
    );
    input.anchor = Some(screen);
    input
}
/// Ordinary direct outputs share the protected quiet wait, but never start a cache job.
pub(in crate::desktop) unsafe fn show_quick(
    owner: HWND,
    screen: RECT,
    mode: Mode,
) -> Result<Option<Outcome>, String> {
    let mut input = raw_input(screen, mode, true, 1.0);
    input.quiet = true;
    run(owner, input)
}
/// Snapshot one capture and cache destination; never read mutable settings during modal-message reentrancy.
pub struct CachedRequest {
    pub screen: RECT,
    pub mode: Mode,
    pub standard_region: bool,
    pub gain: f32,
    pub profile: std::path::PathBuf,
    pub stem: String,
    pub policy: crate::cache_policy::Policy,
}
/// Wait for capture and original-image encoding without publishing cache files; callers must revalidate owner after return before commit.
///
/// # Safety
/// As with show: owner is live on the current UI thread, and modal state must not be destroyed during the call.
pub unsafe fn show_cached(
    owner: HWND,
    request: CachedRequest,
) -> Result<Option<PreparedCapture>, String> {
    let quiet = request.standard_region;
    let anchor = request.screen;
    let mut input = Input::new(
        Box::new(move || {
            CaptureJob::start_cached(
                request.screen,
                request.mode,
                request.standard_region,
                request.gain,
                request.profile,
                request.stem,
                request.policy,
            )
        }),
        true,
    );
    input.quiet = quiet;
    input.anchor = Some(anchor);
    run(owner, input)
}
pub(in crate::desktop) unsafe fn stage_video_near<T: Send + 'static>(
    owner: HWND,
    anchor: Option<RECT>,
    cancellable: bool,
    work: impl FnOnce(&std::sync::atomic::AtomicBool) -> Result<T, String> + Send + 'static,
) -> Result<Option<T>, String> {
    let mut input = Input::new(Box::new(move || CaptureJob::spawn(work)), true);
    input.anchor = anchor;
    input.scene = layout::Scene::Video;
    input.cancellable = cancellable;
    run(owner, input)
}
/// Unlike a prepared capture, a committed recording cannot be discarded by a late
/// cancel/display-change message. Work must check cancellation before its commit
/// and return success only after publication; callers still revalidate their HWND.
pub(in crate::desktop) unsafe fn publish_video_near<T: Send + 'static>(
    owner: HWND,
    anchor: Option<RECT>,
    work: impl FnOnce(&std::sync::atomic::AtomicBool) -> Result<T, String> + Send + 'static,
) -> Result<Option<T>, String> {
    let published = std::sync::Arc::new(std::sync::Mutex::new(None));
    let receipt = published.clone();
    let result = stage_video_near::<()>(owner, anchor, true, move |cancel| {
        let output = work(cancel)?;
        *receipt.lock().map_err(|error| error.to_string())? = Some(output);
        Ok(())
    });
    // The modal has joined the worker even on failure. Inspect its durable
    // outcome before propagating a wait error or cancellation.
    let committed = published.lock().map_err(|error| error.to_string())?.take();
    match committed {
        Some(output) => Ok(Some(output)),
        None => result.map(|_| None),
    }
}
pub(in crate::desktop) unsafe fn run_quiet<T: Send + 'static>(
    owner: HWND,
    anchor: RECT,
    work: impl FnOnce(&std::sync::atomic::AtomicBool) -> Result<T, String> + Send + 'static,
) -> Result<Option<T>, String> {
    let mut input = Input::new(Box::new(move || CaptureJob::spawn(work)), true);
    input.quiet = true;
    input.anchor = Some(anchor);
    run(owner, input)
}
unsafe fn run<T: Send + 'static>(owner: HWND, input: Input<T>) -> Result<Option<T>, String> {
    run_common(owner, &input.0)?;
    input.into_result()
}
#[inline(never)]
unsafe fn run_common(owner: HWND, input: &Common) -> Result<(), String> {
    if input.quiet {
        let res = hidden::run(owner, input);
        input.drop_job();
        return res;
    }
    let template = layout::template_for(input.scene);
    let result = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(raw_procedure),
        LPARAM(input as *const _ as isize),
    );
    // The task owner still cancels and joins on dialog-creation failure, external destruction, and similar paths.
    input.drop_job();
    if result == -1 {
        return Err(windows::core::Error::from_win32().to_string());
    }
    Ok(())
}
unsafe fn finish_error(hwnd: HWND, input: &Common, error: String) {
    let _ = KillTimer(Some(hwnd), TIMER);
    input.fail(error);
    if !input.quiet {
        let _ = EndDialog(hwnd, 1);
    }
}
pub(super) unsafe fn poll(hwnd: HWND, input: &Common) {
    if input.poll_ready() {
        let _ = KillTimer(Some(hwnd), TIMER);
        if !input.quiet {
            let _ = EndDialog(hwnd, 1);
        }
    }
}
pub(super) unsafe fn cancel(hwnd: HWND, input: &Common, error: Option<&str>) {
    if !input.cancellable || input.has_result() {
        return;
    }
    let first = !input.cancelling.replace(true);
    if let Some(error) = error {
        input.terminal.replace(Some(error.to_owned()));
    }
    input.cancel_job();
    // A late display change still wins, but repeated Escape/Close cannot repaint or re-enable Cancel.
    if first && !input.quiet {
        show_cancelling(hwnd);
    }
    poll(hwnd, input);
}
unsafe fn show_cancelling(hwnd: HWND) {
    let _ = SetDlgItemTextW(
        hwnd,
        103,
        &HSTRING::from(crate::ui_text::text("capture-cancelling")),
    );
    if let Ok(button) = GetDlgItem(Some(hwnd), 2) {
        let _ = EnableWindow(button, false);
    }
    modal_shell::present_atomic(hwnd);
}
// No task borrow may span a window call. Exclusion must be verified before
// the caller takes the factory, even for an initially hidden dialog.
unsafe fn initialize(hwnd: HWND, input: &Common) -> Result<(), String> {
    if input.protect {
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
            .map_err(|error| format!("Cannot exclude capture dialog: {error}"))?;
        let mut affinity = 0;
        if GetWindowDisplayAffinity(hwnd, &mut affinity).is_err()
            || affinity != WDA_EXCLUDEFROMCAPTURE.0
        {
            return Err("Capture dialog exclusion was not applied".into());
        }
    }
    if input.quiet {
        return Ok(());
    }
    strip_theme::modeless::attach(hwnd)
        .and_then(|()| modal_shell::install(hwnd, &[], &[], &[2]))
        .map_err(|error| error.to_string())?;
    layout::place_dialog(hwnd, input.anchor);
    if !input.cancellable {
        if let Ok(button) = GetDlgItem(Some(hwnd), 2) {
            let _ = EnableWindow(button, false);
        }
    }
    Ok(())
}
unsafe fn draw_item(hwnd: HWND, item: &DRAWITEMSTRUCT, cancelling: bool) -> isize {
    match item.CtlID {
        103 => layout::draw_status(hwnd, item, cancelling),
        2 => modal_shell::controls::draw(item, Style::Ghost, strip_theme::current().colors().panel),
        _ => return 0,
    }
    1
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
unsafe extern "system" fn procedure<T>(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    raw_procedure(hwnd, message, wp, lp)
}
pub(super) unsafe extern "system" fn raw_procedure(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> isize {
    if let Some(res) = modal_shell::handle_chrome(hwnd, message, wp, lp, &[], Some(24)) {
        return res;
    }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
    }
    let pointer = GetWindowLongPtrW(hwnd, USER) as *const Common;
    let Some(input) = pointer.as_ref() else {
        return 0;
    };
    match message {
        WM_DRAWITEM if lp.0 != 0 => draw_item(
            hwnd,
            &*(lp.0 as *const DRAWITEMSTRUCT),
            input.cancelling.get(),
        ),
        WM_INITDIALOG => {
            if let Err(error) = initialize(hwnd, input) {
                finish_error(hwnd, input, error);
                return 1;
            }
            let Some(started) = input.start() else {
                return 1;
            };
            if let Err(error) = started {
                finish_error(hwnd, input, error);
                return 1;
            }
            // Visible waiting dialogs retain their original timer; ordinary region captures wait directly for the original worker thread.
            if !input.quiet && SetTimer(Some(hwnd), TIMER, 25, None) == 0 {
                finish_error(hwnd, input, "Cannot create capture completion timer".into());
            }
            1
        }
        WM_TIMER if wp.0 == TIMER => {
            poll(hwnd, input);
            1
        }
        WM_COMMAND if wp.0 & 0xffff == 2 => {
            cancel(hwnd, input, None);
            1
        }
        WM_CLOSE => {
            cancel(hwnd, input, None);
            1
        }
        WM_DISPLAYCHANGE => {
            cancel(hwnd, input, Some("Display layout changed during capture"));
            1
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER);
            input.drop_job();
            SetWindowLongPtrW(hwnd, USER, 0);
            1
        }
        _ => 0,
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_wait_tests.rs"]
mod tests;
