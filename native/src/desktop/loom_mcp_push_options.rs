//! Consent form fields, destination focus, and the note EDIT's Ctrl+Enter action.
use super::pin_egress_dialog::{self as ui, Item};
use crate::{loom_mcp_context_client::Target, ui_text::text as tr};
use otter_core::mcp_context_policy::{clean_note, ContextLeaseTtl};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, IsWindowEnabled, VK_CONTROL};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, GetDlgItemTextW, PostMessageW, DLGC_WANTMESSAGE, WM_CHAR, WM_COMMAND,
    WM_GETDLGCODE, WM_KEYDOWN, WM_NCDESTROY,
};
use zeroize::Zeroizing;

pub(super) const NODE: u16 = 120;
const TTL: u16 = 121;
const TTL_BURN: u16 = 126;
const TTL_15M: u16 = 127;
const TTL_HOUR: u16 = 128;
const OCR: u16 = 122;
const NOTE: u16 = 123;
const DIGEST: u16 = 124;
const DETAIL: u16 = 125;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_SETREADONLY: u32 = 0x00CF;
const NOTE_SUBCLASS: usize = 0x0e55;

pub(super) fn layout() -> [Item; 12] {
    [
        Item::label(221, [274, 33, 140, 10], tr("pin-mcp-node")),
        Item::combo(NODE, [274, 44, 140, 58]),
        Item::label(DETAIL, [274, 61, 140, 22], ""),
        Item::label(222, [274, 83, 140, 10], tr("pin-mcp-lease")),
        Item::segment(TTL, TTL_BURN, [276, 94, 44, 15], tr("pin-mcp-burn")),
        Item::segment(TTL, TTL_15M, [322, 94, 44, 15], tr("pin-mcp-15m")),
        Item::segment(TTL, TTL_HOUR, [368, 94, 44, 15], tr("pin-mcp-hour")),
        Item::check(OCR, [274, 114, 140, 12], tr("pin-mcp-ocr")),
        Item::label(223, [274, 130, 140, 10], tr("pin-mcp-note")),
        Item::edit(NOTE, [274, 142, 140, 17]),
        Item::label(DIGEST, [274, 165, 140, 13], ""),
        Item::label(224, [10, 214, 228, 16], tr("pin-mcp-cancel-note")),
    ]
}

pub(super) unsafe fn init(hwnd: HWND, ocr: bool) {
    ui::set_segment(hwnd, TTL, 0);
    ui::send(hwnd, NOTE, EM_LIMITTEXT, 1000, 0);
    if let Ok(edit) = GetDlgItem(Some(hwnd), NOTE.into()) {
        let _ = SetWindowSubclass(edit, Some(shortcut), NOTE_SUBCLASS, hwnd.0 as usize);
    }
    ui::enable(hwnd, NODE, false);
    ui::enable(hwnd, OCR, ocr);
    ui::value(hwnd, ui::STATUS, tr("pin-egress-preparing"));
}

unsafe extern "system" fn shortcut(
    edit: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    owner: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(edit, Some(shortcut), id);
    }
    if wp.0 == 13 && GetKeyState(VK_CONTROL.0.into()) < 0 {
        if msg == WM_GETDLGCODE {
            return LRESULT(DLGC_WANTMESSAGE as isize);
        }
        if msg == WM_KEYDOWN {
            if lp.0 & (1 << 30) == 0
                && GetDlgItem(Some(HWND(owner as _)), ui::ACCEPT.into())
                    .is_ok_and(|accept| IsWindowEnabled(accept).as_bool())
            {
                let _ = PostMessageW(
                    Some(HWND(owner as _)),
                    WM_COMMAND,
                    WPARAM(ui::ACCEPT.into()),
                    LPARAM(0),
                );
            }
            return LRESULT(0);
        }
        if msg == WM_CHAR {
            return LRESULT(0);
        }
    }
    DefSubclassProc(edit, msg, wp, lp)
}

pub(super) unsafe fn ready(hwnd: HWND, targets: &[std::sync::Arc<Target>], digest: &str) {
    ui::options(
        hwnd,
        NODE,
        targets.iter().map(|target| {
            format!(
                "{} · {}",
                tr(if target.local() {
                    "pin-mcp-local"
                } else {
                    "pin-mcp-remote"
                }),
                target.loom_id()
            )
        }),
    );
    ui::enable(hwnd, NODE, !targets.is_empty());
    let short_digest = digest.get(..16).unwrap_or(digest);
    ui::value(hwnd, DIGEST, &format!("SHA-256 · {short_digest}"));
    ui::value(
        hwnd,
        ui::STATUS,
        tr(if targets.is_empty() {
            "pin-mcp-no-node"
        } else {
            "pin-mcp-consent"
        }),
    );
}

pub(super) unsafe fn detail(hwnd: HWND, target: Option<&Target>, eligible: bool) {
    ui::value(hwnd, DETAIL, target.map_or("", Target::origin));
    ui::enable(hwnd, ui::ACCEPT, eligible);
}

pub(super) unsafe fn confirm(hwnd: HWND) -> (ContextLeaseTtl, Zeroizing<String>, bool) {
    let mut buffer = Zeroizing::new([0u16; 1001]);
    let count = GetDlgItemTextW(hwnd, NOTE.into(), &mut *buffer) as usize;
    let note = Zeroizing::new(String::from_utf16_lossy(&buffer[..count]));
    let lease = ContextLeaseTtl::ALL[ui::segment(hwnd, TTL).min(2)];
    let include = ui::checked(hwnd, OCR);
    (lease, Zeroizing::new(clean_note(&note)), include)
}

pub(super) unsafe fn disable(hwnd: HWND) {
    for id in [ui::ACCEPT, NODE, TTL_BURN, TTL_15M, TTL_HOUR, OCR, NOTE] {
        ui::enable(hwnd, id, false);
    }
}

pub(super) unsafe fn handle(hwnd: HWND, handle: &str, copied: bool) {
    ui::value(
        hwnd,
        ui::STATUS,
        tr(if copied {
            "pin-mcp-copied"
        } else {
            "pin-mcp-copy-skipped"
        }),
    );
    ui::value(hwnd, NOTE, handle);
    ui::send(hwnd, NOTE, EM_SETREADONLY, 1, 0);
    ui::enable(hwnd, NOTE, true);
}
