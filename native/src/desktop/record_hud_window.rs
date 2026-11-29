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
    work: RECT,
    flags: Arc<Controls>,
    fps: Cell<u32>,
    closing: Cell<bool>,
    job: RefCell<Option<CaptureJob<Recording>>>,
    output: RefCell<Option<Result<Option<Recording>>>>,
}
fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let text = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(&mut v, WS_POPUP.0 | WS_BORDER.0 | DS_SETFONT as u32);
    dw(&mut v, WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);
    v.extend([5, 0, 0, 232, 48, 0, 0]);
    text(&mut v, ui_text::text("record-title"));
    v.push(9);
    text(&mut v, "Segoe UI");
    for (id, class, x, y, width, label) in [
        (10, 0x82, 4, 3, 224, ""),
        (11, 0x80, 4, 23, 55, "30 fps"),
        (12, 0x80, 61, 23, 55, ui_text::text("record-start")),
        (13, 0x80, 118, 23, 54, ui_text::text("record-stop")),
        (2, 0x80, 174, 23, 54, ui_text::text("common-cancel")),
    ] {
        if v.len() % 2 != 0 {
            v.push(0)
        }
        dw(
            &mut v,
            WS_CHILD.0 | WS_VISIBLE.0 | if class == 0x80 { WS_TABSTOP.0 } else { 0 },
        );
        dw(&mut v, 0);
        v.extend([x, y, width, 18, id, 0xffff, class]);
        text(&mut v, label);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0)
    }
    v.chunks_exact(2)
        .map(|w| u32::from(w[0]) | (u32::from(w[1]) << 16))
        .collect()
}
fn outside(r: RECT, b: RECT, w: i32, h: i32) -> Option<(i32, i32)> {
    let [x, y, right, bottom] = [r.left, r.top, r.right, r.bottom].map(i64::from);
    let [l, t, rr, bb] = [b.left, b.top, b.right, b.bottom].map(i64::from);
    let (w, h) = (i64::from(w), i64::from(h));
    if w <= 0 || h <= 0 || w > rr - l || h > bb - t || x >= right || y >= bottom {
        return None;
    }
    let ax = x.clamp(l, rr - w);
    let ay = y.clamp(t, bb - h);
    [(ax, y - h), (ax, bottom), (x - w, ay), (right, ay)]
        .into_iter()
        .find(|&(x, y)| x >= l && y >= t && x + w <= rr && y + h <= bb)
        .map(|(x, y)| (x as i32, y as i32))
}
unsafe fn init(h: HWND, s: &Hud) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    let mut bounds = RECT::default();
    GetWindowRect(h, &mut bounds)?;
    let (x, y) = outside(
        s.rect,
        s.work,
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
    )
    .ok_or_else(|| fail(ui_text::text("record-no-space")))?;
    SetWindowPos(
        h,
        None,
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
    )?;
    let _ = EnableWindow(GetDlgItem(Some(h), 13)?, false);
    if SetTimer(Some(h), TIMER, 100, None) == 0 {
        return Err(Error::from_win32());
    }
    status(h, s)
}
unsafe fn status(h: HWND, s: &Hud) -> Result<()> {
    SetDlgItemTextW(
        h,
        10,
        &HSTRING::from(ui_text::format(
            "record-status",
            &[
                (
                    "seconds",
                    (s.flags.elapsed.load(Ordering::Acquire) / 1000)
                        .to_string()
                        .into(),
                ),
                ("fps", s.fps.get().to_string().into()),
            ],
        )),
    )
}
unsafe fn command(h: HWND, s: &Hud, id: usize) -> Result<()> {
    if s.closing.get() {
        return Ok(());
    }
    match id {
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
            let _ = EnableWindow(GetDlgItem(Some(h), 11)?, false);
            let _ = EnableWindow(GetDlgItem(Some(h), 13)?, true);
            SetDlgItemTextW(h, 12, &HSTRING::from(ui_text::text("record-pause")))?;
            s.job.replace(Some(
                (s.launch)(s.rect, s.fps.get(), s.flags.clone()).map_err(fail)?,
            ));
        }
        12 => {
            let prev = s.flags.pause.fetch_xor(true, Ordering::AcqRel);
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
        WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => command(h, s, 2),
        WM_COMMAND => command(h, s, wp.0 & 0xffff),
        WM_TIMER if wp.0 == TIMER => {
            let result = s.job.borrow_mut().as_mut().and_then(CaptureJob::take_ready);
            if let Some(out) = result {
                s.output.replace(Some(if s.closing.get() {
                    Ok(None)
                } else {
                    out.map(Some).map_err(fail)
                }));
                EndDialog(h, 1)
            } else {
                status(h, s)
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
        let _ = EndDialog(h, 0);
    }
    1
}
pub(super) unsafe fn show(owner: HWND, rect: RECT, work: RECT) -> Result<Option<Recording>> {
    let hud = Hud {
        launch: Box::new(worker),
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
