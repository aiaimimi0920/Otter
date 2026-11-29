//! A non-movable modal button strip. No global hooks: only HWND commands and
//! worker completion polling. Fail closed before enabling any pixel producer.
use super::*;
use std::cell::{Cell, RefCell};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const TIMER: usize = 0x230b;
struct Hud {
    launch: Box<dyn Fn(RECT, u32, Arc<Controls>) -> io::Result<CaptureJob<Recording>>>,
    rect: RECT,
    window: Option<WindowTarget>,
    work: RECT,
    flags: Arc<Controls>,
    fps: Cell<u32>,
    closing: Cell<bool>,
    job: RefCell<Option<CaptureJob<Recording>>>,
    output: RefCell<Option<Result<Option<Recording>>>>,
}
#[path = "record_hud_layout.rs"]
mod layout;
#[cfg(test)]
use layout::outside;
use layout::{init, status, template};
unsafe fn command(h: HWND, s: &Hud, id: usize) -> Result<()> {
    if s.closing.get() {
        return Ok(());
    }
    match id {
        14 if s.job.borrow().is_none() => {
            use otter_runtime::record_session::audio::Source;
            let next = {
                let mut value = s
                    .flags
                    .audio
                    .lock()
                    .map_err(|_| fail("audio control unavailable"))?;
                let (next, key) = match *value {
                    Source::Silent => (Source::Loopback, "record-audio-system"),
                    Source::Loopback => (Source::Microphone, "record-audio-mic"),
                    Source::Microphone => (Source::Silent, "record-audio-off"),
                };
                *value = next;
                key
            };
            SetDlgItemTextW(h, 14, &HSTRING::from(ui_text::text(next)))?;
        }
        2 => {
            s.closing.set(true);
            if let Some(job) = s.job.borrow().as_ref() {
                job.cancel()
            } else {
                EndDialog(h, 0)?;
            }
        }
        11 if s.job.borrow().is_none() => {
            s.fps.set(match s.fps.get() {
                15 => 30,
                30 => 60,
                _ => 15,
            });
            SetDlgItemTextW(h, 11, &HSTRING::from(format!("{} fps", s.fps.get())))?;
            status(h, s)?;
        }
        12 if s.job.borrow().is_none() => {
            let _ = EnableWindow(GetDlgItem(Some(h), 14)?, false);
            let _ = EnableWindow(GetDlgItem(Some(h), 11)?, false);
            let _ = EnableWindow(GetDlgItem(Some(h), 13)?, true);
            SetDlgItemTextW(h, 12, &HSTRING::from(ui_text::text("record-pause")))?;
            s.job.replace(Some(
                (s.launch)(s.rect, s.fps.get(), s.flags.clone()).map_err(fail)?,
            ));
        }
        12 => {
            let prev = s.flags.pause.fetch_xor(true, Ordering::AcqRel);
            s.flags
                .edge(if prev { Edge::Resume } else { Edge::Pause })?;
            SetDlgItemTextW(
                h,
                12,
                &HSTRING::from(ui_text::text(if prev {
                    "record-pause"
                } else {
                    "record-resume"
                })),
            )?;
        }
        13 if s.job.borrow().is_some() => {
            s.flags.edge(Edge::Stop)?;
            s.flags.finish.store(true, Ordering::Release);
            let _ = EnableWindow(GetDlgItem(Some(h), 12)?, false);
        }
        _ => {}
    }
    Ok(())
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Hud).as_ref() else {
        return 0;
    };
    let r = match msg {
        WM_INITDIALOG => init(h, s),
        WM_DPICHANGED if s.window.is_some() => return 0,
        WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => command(h, s, 2),
        WM_COMMAND => command(h, s, wp.0 & 0xffff),
        WM_TIMER if wp.0 == TIMER => {
            let result = s.job.borrow_mut().as_mut().and_then(CaptureJob::take_ready);
            if let Some(out) = result {
                if s.output.borrow().is_none() {
                    s.output.replace(Some(if s.closing.get() {
                        Ok(None)
                    } else {
                        out.map(Some).map_err(fail)
                    }));
                }
                EndDialog(h, 1)
            } else if !s.closing.get() {
                status(h, s)
            } else {
                Ok(())
            }
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(h, USER, 0);
            return 0;
        }
        _ => return 0,
    };
    if let Err(e) = r {
        s.output.replace(Some(Err(e)));
        if let Some(job) = s.job.borrow().as_ref() {
            s.closing.set(true);
            job.cancel();
        } else {
            let _ = EndDialog(h, 0);
        }
    }
    1
}
pub(super) unsafe fn show(
    owner: HWND,
    rect: RECT,
    work: RECT,
    window: Option<WindowTarget>,
) -> Result<Option<Recording>> {
    let source = window.clone();
    let hud = Hud {
        launch: Box::new(move |rect, fps, flags| worker(rect, source.clone(), fps, flags)),
        window,
        rect,
        work,
        flags: Default::default(),
        fps: Cell::new(30),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
    };
    let code = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&hud as *const _ as isize),
    );
    if code == -1 {
        return Err(Error::from_win32());
    }
    hud.output.into_inner().unwrap_or(Ok(None))
}
#[cfg(test)]
#[path = "record_hud_tests.rs"]
mod tests;
