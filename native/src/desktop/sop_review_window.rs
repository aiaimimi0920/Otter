//! Two-pane dark-obsidian Tutorial Capture review window (`Otter.Native.SopReviewWindow`).
//! Zero declarative prose; owns session temp directory cleanup unconditionally on close/shutdown.
use super::{
    sop_review_export as export,
    sop_review_icons::ReviewAction,
    sop_review_paint::{self as paint, ReviewLayout, BOTTOM_H, LIST_W, ROW_H, TOP_H},
};
use otter_core::sop_document::SopDocument;
use std::{cell::RefCell, path::PathBuf};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::Gdi::InvalidateRect,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_MENU, VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    },
};

pub(super) const CLASS_NAME: PCWSTR = w!("Otter.Native.SopReviewWindow");
const ID_DOC_TITLE: usize = 201;
const ID_STEP_TITLE: usize = 202;
const ID_STEP_NOTE: usize = 203;

struct ReviewState {
    hwnd: HWND,
    doc_edit: HWND,
    step_edit: HWND,
    note_edit: HWND,
    doc: SopDocument,
    temp_dir: PathBuf,
    selected: usize,
    scroll: f32,
    preview: Option<(u32, u32, Vec<u8>)>,
}

impl Drop for ReviewState {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

thread_local! {
    static CLASS_REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REVIEW: RefCell<Option<ReviewState>> = const { RefCell::new(None) };
    static DRAG: std::cell::Cell<Option<usize>> = const {std::cell::Cell::new(None)};
    static SYNCING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PENDING_PIN: RefCell<Option<super::image::Image>> = const { RefCell::new(None) };
}

pub(super) fn take_pending_pin() -> Option<super::image::Image> {
    PENDING_PIN.with(|p| p.borrow_mut().take())
}

pub(super) unsafe fn activate() -> bool {
    let Some(hwnd) = REVIEW.with_borrow(|s| s.as_ref().map(|s| s.hwnd)) else {
        return false;
    };
    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    let _ = SetForegroundWindow(hwnd);
    true
}
pub(super) unsafe fn translate(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN
        || msg.wParam.0 != b'E' as usize
        || GetKeyState(VK_CONTROL.0 as i32) >= 0
        || GetKeyState(VK_MENU.0 as i32) < 0
        || GetKeyState(VK_SHIFT.0 as i32) < 0
    {
        return false;
    }
    let Some(hwnd) = REVIEW.with_borrow(|s| s.as_ref().map(|s| s.hwnd)) else {
        return false;
    };
    if msg.hwnd != hwnd && !IsChild(hwnd, msg.hwnd).as_bool() {
        return false;
    }
    if msg.lParam.0 & (1 << 30) == 0 {
        open_pin();
    }
    true
}
pub(super) unsafe fn open(doc: SopDocument, temp_dir: PathBuf) -> Option<HWND> {
    if activate() {
        return None;
    }
    let instance = HINSTANCE(GetModuleHandleW(None).ok()?.0);
    if !CLASS_REGISTERED.with(|c| c.get()) {
        let atom = RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            lpfnWndProc: Some(wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            ..Default::default()
        });
        if atom != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS {
            CLASS_REGISTERED.with(|c| c.set(true));
        }
    }
    let dpi = 96;
    let w_px = (920 * dpi) / 96;
    let h_px = (620 * dpi) / 96;
    let hwnd = CreateWindowExW(
        WS_EX_APPWINDOW,
        CLASS_NAME,
        &HSTRING::from(crate::ui_text::text("sop-review-title")),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        w_px,
        h_px,
        None,
        None,
        Some(instance),
        None,
    )
    .ok()?;
    let doc_edit = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        w!("EDIT"),
        &HSTRING::from(doc.title.as_str()),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        14,
        10,
        360,
        28,
        Some(hwnd),
        Some(HMENU(ID_DOC_TITLE as *mut _)),
        Some(instance),
        None,
    )
    .unwrap_or_default();
    let step_edit = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        w!("EDIT"),
        w!(""),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        LIST_W as i32 + 16,
        620 - BOTTOM_H as i32 - 72,
        620,
        26,
        Some(hwnd),
        Some(HMENU(ID_STEP_TITLE as *mut _)),
        Some(instance),
        None,
    )
    .unwrap_or_default();
    let note_edit = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        w!("EDIT"),
        w!(""),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        LIST_W as i32 + 16,
        620 - BOTTOM_H as i32 - 38,
        620,
        26,
        Some(hwnd),
        Some(HMENU(ID_STEP_NOTE as *mut _)),
        Some(instance),
        None,
    )
    .unwrap_or_default();

    if [doc_edit, step_edit, note_edit]
        .iter()
        .any(|e| e.is_invalid())
    {
        let _ = DestroyWindow(hwnd);
        return None;
    }
    for edit in [doc_edit, step_edit, note_edit] {
        SendMessageW(
            edit,
            windows::Win32::UI::Controls::EM_SETLIMITTEXT,
            Some(WPARAM(2048)),
            None,
        );
    }
    let preview = doc
        .steps
        .first()
        .and_then(|s| export::render_step_image(&temp_dir, s, 1));
    REVIEW.with(|r| {
        *r.borrow_mut() = Some(ReviewState {
            hwnd,
            doc_edit,
            step_edit,
            note_edit,
            doc,
            temp_dir,
            selected: 0,
            scroll: 0.0,
            preview,
        });
    });
    sync_edits();
    let _ = ShowWindow(hwnd, SW_SHOW);
    Some(hwnd)
}

pub(super) fn shutdown() {
    let existing = REVIEW.with(|r| r.borrow_mut().take());
    if let Some(st) = existing {
        unsafe {
            if !st.hwnd.is_invalid() && IsWindow(Some(st.hwnd)).as_bool() {
                let _ = DestroyWindow(st.hwnd);
            }
        }
        drop(st);
    }
}

#[path = "sop_review_fields.rs"]
mod fields;
use fields::{get_edit_text, refresh_preview, sync_edits};

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            let dpi = GetDpiForWindow(hwnd).clamp(96, 384) as i32;
            let sc = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
            let edits = REVIEW.with(|r| {
                r.borrow()
                    .as_ref()
                    .map(|st| (st.doc_edit, st.step_edit, st.note_edit))
            });
            if let Some((doc_edit, step_edit, note_edit)) = edits {
                let _ = MoveWindow(
                    doc_edit,
                    sc(14.0),
                    sc(10.0),
                    (w - sc(220.0)).max(120),
                    sc(28.0),
                    true,
                );
                let rx = sc(LIST_W + 16.0);
                let rw = (w - rx - sc(16.0)).max(120);
                let _ = MoveWindow(step_edit, rx, h - sc(BOTTOM_H + 72.0), rw, sc(26.0), true);
                let _ = MoveWindow(note_edit, rx, h - sc(BOTTOM_H + 38.0), rw, sc(26.0), true);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xFFFF) as usize;
            let code = ((wp.0 >> 16) & 0xFFFF) as u32;
            if code == EN_CHANGE && !SYNCING.with(std::cell::Cell::get) {
                let edit_hwnd = REVIEW.with(|r| {
                    r.borrow().as_ref().and_then(|st| match id {
                        ID_DOC_TITLE => Some(st.doc_edit),
                        ID_STEP_TITLE => Some(st.step_edit),
                        ID_STEP_NOTE => Some(st.note_edit),
                        _ => None,
                    })
                });
                if let Some(eh) = edit_hwnd {
                    let text = get_edit_text(eh);
                    REVIEW.with(|r| {
                        if let Some(st) = r.borrow_mut().as_mut() {
                            match id {
                                ID_DOC_TITLE => st.doc.title = text,
                                ID_STEP_TITLE => {
                                    if let Some(s) = st.doc.steps.get_mut(st.selected) {
                                        s.title = text;
                                    }
                                }
                                ID_STEP_NOTE => {
                                    if let Some(s) = st.doc.steps.get_mut(st.selected) {
                                        s.note = text;
                                    }
                                }
                                _ => {}
                            }
                        }
                    });
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32;
            REVIEW.with(|r| {
                if let Some(st) = r.borrow_mut().as_mut() {
                    let max_scroll = (st.doc.steps.len() as f32 * ROW_H - 200.0).max(0.0);
                    st.scroll = (st.scroll - delta * 0.35).clamp(0.0, max_scroll);
                }
            });
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            DRAG.set(None);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let dpi = GetDpiForWindow(hwnd).clamp(96, 384) as f32;
            let x = (lp.0 as i16 as f32) * 96.0 / dpi;
            let y = ((lp.0 >> 16) as i16 as f32) * 96.0 / dpi;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let layout = ReviewLayout::new(
                (rc.right - rc.left) as f32 * 96.0 / dpi,
                (rc.bottom - rc.top) as f32 * 96.0 / dpi,
            );
            if msg == WM_LBUTTONDOWN {
                handle_click(hwnd, x, y, &layout);
            } else if let Some(from) = DRAG.take() {
                let _ = ReleaseCapture();
                if (0.0..LIST_W).contains(&x) && (TOP_H..layout.h - BOTTOM_H).contains(&y) {
                    REVIEW.with_borrow_mut(|s| {
                        if let Some(st) = s {
                            let to = ((y - TOP_H - 8.0 + st.scroll) / ROW_H).floor() as usize;
                            if to != from && st.doc.move_step(from, to) {
                                st.selected = to;
                            }
                        }
                    });
                    sync_edits();
                    refresh_preview();
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            REVIEW.with(|r| {
                if let Some(st) = r.borrow().as_ref() {
                    paint::paint(hwnd, &st.doc, st.selected, st.scroll, st.preview.as_ref());
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            DRAG.set(None);
            REVIEW.with(|r| {
                r.borrow_mut().take();
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn open_pin() {
    let img = REVIEW.with(|r| {
        r.borrow().as_ref().and_then(|st| {
            let step = st.doc.steps.get(st.selected)?;
            let (w, h, bgra) = export::load_step_bgra(&st.temp_dir, step)?;
            let lease = otter_core::pixels::reserve(bgra.len())?;
            Some(super::image::Image {
                width: w,
                height: h,
                pixels: otter_core::pixels::Pixels::from_reserved(bgra, lease),
            })
        })
    });
    if let Some(img) = img {
        PENDING_PIN.with(|p| *p.borrow_mut() = Some(img));
        let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
    }
}

unsafe fn handle_click(hwnd: HWND, x: f32, y: f32, layout: &ReviewLayout) {
    let hit = |r: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F| {
        x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
    };
    if let Some((act, _)) = layout.top_btns.into_iter().find(|&(_, r)| hit(r)) {
        match act {
            ReviewAction::ToggleCrop => {
                REVIEW.with(|r| {
                    if let Some(st) = r.borrow_mut().as_mut() {
                        if let Some(s) = st.doc.steps.get_mut(st.selected) {
                            s.crop_mode = s.crop_mode.toggle();
                        }
                    }
                });
                refresh_preview();
            }
            ReviewAction::AutoRedact => {
                let ok = REVIEW.with_borrow_mut(|r| {
                    r.as_mut().is_some_and(|st| {
                        st.doc
                            .steps
                            .get_mut(st.selected)
                            .is_some_and(|s| export::auto_redact_step(&st.temp_dir, s))
                    })
                });
                sync_edits();
                refresh_preview();
                if !ok {
                    export::warn(hwnd, "sop-redact-failed");
                }
            }
            ReviewAction::OpenInPin => open_pin(),
            ReviewAction::MergePrev => {
                REVIEW.with(|r| {
                    if let Some(st) = r.borrow_mut().as_mut() {
                        if st.doc.merge_into_previous(st.selected) {
                            st.selected = st.selected.saturating_sub(1);
                        }
                    }
                });
                sync_edits();
                refresh_preview();
            }
            ReviewAction::DeleteStep => {
                REVIEW.with(|r| {
                    if let Some(st) = r.borrow_mut().as_mut() {
                        if st.doc.delete(st.selected).is_some() && !st.doc.steps.is_empty() {
                            st.selected = st.selected.min(st.doc.steps.len() - 1);
                        }
                    }
                });
                sync_edits();
                refresh_preview();
            }
            _ => {}
        }
        return;
    }

    if let Some((act, _)) = layout.export_btns.into_iter().find(|&(_, r)| hit(r)) {
        let snapshot = REVIEW.with(|r| {
            r.borrow()
                .as_ref()
                .map(|st| (st.doc.clone(), st.temp_dir.clone()))
        });
        if let Some((doc, dir)) = snapshot {
            let result = match act {
                ReviewAction::ExportLongPng => export::export_long_png(hwnd, &doc, &dir),
                ReviewAction::ExportMarkdown => export::export_markdown_dir(hwnd, &doc, &dir),
                ReviewAction::ExportHtml => export::export_html_file(hwnd, &doc, &dir),
                ReviewAction::ExportPrint => export::export_print_pdf(hwnd, &doc, &dir),
                _ => return,
            };
            if result.is_err() {
                export::warn(hwnd, "sop-export-failed");
            }
        }
        return;
    }

    if x < LIST_W && y > TOP_H && y < layout.h - BOTTOM_H {
        let changed = REVIEW.with(|r| {
            let mut g = r.borrow_mut();
            let Some(st) = g.as_mut() else {
                return false;
            };
            let idx = ((y - TOP_H - 8.0 + st.scroll) / ROW_H).floor() as isize;
            if idx < 0 || idx as usize >= st.doc.steps.len() {
                return false;
            }
            let idx = idx as usize;
            let ry = TOP_H + 8.0 + idx as f32 * ROW_H - st.scroll;
            if x >= LIST_W - 44.0 {
                if y < ry + (ROW_H - 6.0) * 0.5 && idx > 0 {
                    st.doc.move_step(idx, idx - 1);
                    st.selected = idx - 1;
                } else if y >= ry + (ROW_H - 6.0) * 0.5 && idx + 1 < st.doc.steps.len() {
                    st.doc.move_step(idx, idx + 1);
                    st.selected = idx + 1;
                }
            } else {
                st.selected = idx;
                DRAG.set(Some(idx));
            }
            true
        });
        if changed {
            if DRAG.get().is_some() {
                SetCapture(hwnd);
            }
            sync_edits();
            refresh_preview();
        }
    }
}
