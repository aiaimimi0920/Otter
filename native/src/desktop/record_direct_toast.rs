//! Non-blocking bottom-right delivery toast after recording saves (`Copy CF_HDROP` / `Open Folder` / `Save As`).
//! Enforces `WDA_EXCLUDEFROMCAPTURE` readback and `5.5s` hover-hold auto-dismiss.
#[path = "record_direct_toast_paint.rs"]
mod direct_toast_paint;
use direct_toast_paint::{compute_bounds, paint, update_pointer};

use super::*;
use crate::desktop::modal_shell::{self, aa};
use otter_core::record_timecode::format_bytes_human;
use std::{
    cell::RefCell,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::Shell::{Common::ITEMIDLIST, ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems},
    },
};

const TIMER: usize = 0x4454;
const HOLD_MS: u64 = 5_500;

struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ILFree(Some(self.0.cast_const())) };
        }
    }
}

struct ToastState {
    hwnd: HWND,
    owner: HWND,
    path: PathBuf,
    bytes: u64,
    copied: bool,
    remaining_ms: u64,
    last_tick: Instant,
    btns: [RECT; 4],
    animation: bool,
    hover: Option<usize>,
    font_dpi: u32,
    font: HFONT,
}

impl Drop for ToastState {
    fn drop(&mut self) {
        if !self.font.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.font.0));
            }
        }
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Box<ToastState>>> = const { RefCell::new(None) };
}

unsafe fn open_in_explorer(path: &Path) -> std::result::Result<(), String> {
    let canon = export_dialog::deliver::verified_published_file(path)?;
    let _apt = crate::desktop::Apartment::new().map_err(|e| e.to_string())?;
    let display = crate::desktop::silent_quick_save::shell_display_path(&canon);
    let pidl = Pidl(ILCreateFromPathW(&HSTRING::from(&*display)));
    if pidl.0.is_null() {
        return Err("Cannot resolve Shell item".into());
    }
    SHOpenFolderAndSelectItems(pidl.0.cast_const(), None, 0).map_err(|e| e.to_string())
}

unsafe fn dismiss() {
    if let Some(st) = ACTIVE.with_borrow_mut(Option::take) {
        let _ = KillTimer(Some(st.hwnd), TIMER);
        if IsWindow(Some(st.hwnd)).as_bool() {
            let _ = DestroyWindow(st.hwnd);
        }
    }
}

unsafe extern "system" fn toast_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            update_pointer(h, None);
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            update_pointer(h, Some(lp));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pt = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            match ACTIVE.with_borrow(|c| {
                c.as_ref()
                    .and_then(|s| s.btns.iter().position(|b| PtInRect(b, pt).as_bool()))
            }) {
                Some(0) => {
                    let info =
                        ACTIVE.with_borrow(|slot| slot.as_ref().map(|s| (s.owner, s.path.clone())));
                    if let Some((owner, path)) = info {
                        let host = if IsWindow(Some(owner)).as_bool() {
                            owner
                        } else {
                            h
                        };
                        if export_dialog::deliver::copy_published_to_clipboard(host, &path).is_ok()
                        {
                            ACTIVE.with_borrow_mut(|slot| {
                                if let Some(s) = slot.as_mut().filter(|s| s.hwnd == h) {
                                    s.copied = true;
                                    s.remaining_ms = s.remaining_ms.max(2_200);
                                }
                            });
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
                Some(1) => {
                    if let Some(p) = ACTIVE.with_borrow(|c| c.as_ref().map(|s| s.path.clone())) {
                        let _ = open_in_explorer(&p);
                    }
                    dismiss();
                }
                Some(2) => {
                    let info =
                        ACTIVE.with_borrow(|c| c.as_ref().map(|s| (s.owner, s.path.clone())));
                    dismiss();
                    if let Some((owner, p)) = info {
                        let _ = export_dialog::deliver::copy_file_copy_to_folder(owner, &p);
                    }
                }
                Some(3) => {
                    let info = ACTIVE.with_borrow(|slot| {
                        slot.as_ref()
                            .filter(|s| s.animation)
                            .map(|s| (s.owner, s.path.clone()))
                    });
                    if let Some((owner, path)) = info {
                        match crate::desktop::pin_anim_extract::open_recording(owner, path) {
                            Ok(()) => dismiss(),
                            Err(error) => eprintln!("native-recording-pin: {error}"),
                        }
                    }
                }
                _ => dismiss(),
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            dismiss();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER => {
            let expire = ACTIVE.with_borrow_mut(|c| {
                let Some(s) = c.as_mut() else { return true };
                let now = Instant::now();
                let dt = now.saturating_duration_since(s.last_tick).as_millis() as u64;
                s.last_tick = now;
                let (mut cur, mut pt) = (RECT::default(), POINT::default());
                let hovered = GetWindowRect(h, &mut cur).is_ok()
                    && GetCursorPos(&mut pt).is_ok()
                    && PtInRect(&cur, pt).as_bool();
                if !hovered {
                    s.remaining_ms = s.remaining_ms.saturating_sub(dt);
                }
                s.remaining_ms == 0
            });
            if expire {
                dismiss();
            }
            LRESULT(0)
        }
        #[cfg(test)]
        WM_PRINTCLIENT if wp.0 != 0 => {
            ACTIVE.with_borrow_mut(|slot| {
                if let Some(s) = slot.as_mut().filter(|s| s.hwnd == h) {
                    paint(h, HDC(wp.0 as _), s);
                }
            });
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if !dc.is_invalid() {
                ACTIVE.with_borrow_mut(|c| {
                    if let Some(s) = c.as_mut() {
                        paint(h, dc, s);
                    }
                });
            }
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            ACTIVE.with_borrow_mut(|slot| {
                if slot.as_ref().is_some_and(|s| s.hwnd == h) {
                    slot.take();
                }
            });
            DefWindowProcW(h, msg, wp, lp)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
pub(super) fn check_receipt(path: PathBuf) {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let owner = super::ux_tests::hidden_owner();
        show(owner.0, path.clone(), RECT::default()).unwrap();
        let h = ACTIVE.with_borrow(|slot| slot.as_ref().unwrap().hwnd);
        let receipt = crate::desktop::Window(h);
        crate::desktop::modal_bitmap_fixture::recording_pair(h, "record-saved", true);
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        ACTIVE.with_borrow(|slot| {
            let s = slot.as_ref().unwrap();
            assert_eq!(s.path, path);
            assert_eq!(s.remaining_ms, HOLD_MS);
            assert!(!s.copied && s.animation);
            assert!(s.btns.iter().all(|b| b.right > b.left && b.bottom > b.top));
        });
        drop(receipt);
        assert!(!appearance::tracks(h));
        assert!(ACTIVE.with_borrow(Option::is_none));
    });
}

pub(super) unsafe fn show(owner: HWND, path: PathBuf, anchor: RECT) -> Result<()> {
    dismiss();
    static REG: OnceLock<bool> = OnceLock::new();
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    if REG.get().is_none() {
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(toast_proc),
            hInstance: instance,
            lpszClassName: w!("Otter.Record.DirectToast"),
            ..Default::default()
        });
        let _ = REG.set(true);
    }
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let animation = animation_path(&path);
    let (x, y, w, h) = compute_bounds(anchor, owner, animation);
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("Otter.Record.DirectToast"),
        w!("Otter Saved"),
        WS_POPUP,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(instance),
        None,
    )?;
    if let Err(e) = super::appearance::attach(hwnd) {
        let _ = DestroyWindow(hwnd);
        return Err(e);
    }
    modal_shell::apply_dark_frame(hwnd);
    if let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
        let _ = DestroyWindow(hwnd);
        return Err(e);
    }
    let mut aff = 0;
    if GetWindowDisplayAffinity(hwnd, &mut aff).is_err() || aff != WDA_EXCLUDEFROMCAPTURE.0 {
        let _ = DestroyWindow(hwnd);
        return Err(Error::from(E_ACCESSDENIED));
    }
    ACTIVE.with_borrow_mut(|c| {
        *c = Some(Box::new(ToastState {
            hwnd,
            owner,
            path,
            bytes,
            copied: false,
            remaining_ms: HOLD_MS,
            last_tick: Instant::now(),
            btns: [RECT::default(); 4],
            animation,
            hover: None,
            font_dpi: 0,
            font: HFONT::default(),
        }))
    });
    if SetTimer(Some(hwnd), TIMER, 100, None) == 0 {
        let error = Error::from_win32();
        dismiss();
        return Err(error);
    }
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    let _ = InvalidateRect(Some(hwnd), None, false);
    Ok(())
}

fn animation_path(path: &Path) -> bool {
    path.extension().and_then(OsStr::to_str).is_some_and(|ext| {
        ["gif", "webp", "png"]
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
    })
}
