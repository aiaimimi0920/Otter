//! Transactional modal. Edits belong to this dialog until OK; the outer
//! export still owns the final file/preference commit.
use super::{label, read_field, Mark, USER};
use crate::desktop::dialog_controls;
use crate::ui_text::text;
use windows::{
    core::{Result, HSTRING},
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

const POSITIONS: [&str; 6] = [
    "watermark-tile",
    "watermark-tl",
    "watermark-tr",
    "watermark-bl",
    "watermark-br",
    "watermark-bc",
];
fn template() -> Vec<u32> {
    let mut v = Vec::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(
        &mut v,
        WS_POPUP.0 | WS_BORDER.0 | WS_SYSMENU.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    dw(&mut v, 0);
    v.extend([24, 0, 0, 432, 249, 0, 0]);
    string(&mut v, text("watermark-title"));
    v.push(9);
    string(&mut v, "Microsoft YaHei UI");
    let mut item = |id, class, style, x, y, w, h, s: &str| {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        dw(&mut v, style | WS_CHILD.0 | WS_VISIBLE.0);
        dw(&mut v, 0);
        v.extend([
            x,
            if id == 350 { y } else { y + 20 },
            w,
            h,
            id,
            0xffff,
            class,
        ]);
        string(&mut v, s);
        v.push(0);
    };
    item(350, 0x82, 0x000d, 0, 0, 432, 20, text("watermark-title"));
    item(
        10,
        0x80,
        WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        8,
        6,
        184,
        16,
        text("watermark-enable"),
    );
    // Keep stable control IDs for validation. Tab order follows the visible
    // form: content/appearance first, tiling-only fields last.
    for (row, (i, key)) in [
        (0, "watermark-pattern"),
        (1, "watermark-position"),
        (5, "watermark-size"),
        (7, "watermark-opacity"),
        (6, "watermark-color"),
        (2, "watermark-angle"),
        (3, "watermark-step-x"),
        (4, "watermark-step-y"),
    ]
    .into_iter()
    .enumerate()
    {
        // Leave a visual break before the three tile-only parameters.
        let y = 26 + row as u16 * 19 + if row >= 5 { 7 } else { 0 };
        item(40 + i as u16, 0x82, 0, 8, y + 2, 82, 15, text(key));
        if i == 1 {
            item(
                12,
                0x85,
                WS_TABSTOP.0
                    | WS_VSCROLL.0
                    | CBS_DROPDOWNLIST as u32
                    | CBS_OWNERDRAWFIXED as u32
                    | CBS_HASSTRINGS as u32,
                94,
                y,
                98,
                100,
                "",
            );
        } else {
            item(
                11 + i as u16,
                0x81,
                WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
                94,
                y,
                98,
                17,
                "",
            );
        }
    }
    item(19, 0x82, 0, 8, 187, 416, 18, "");
    item(22, 0x82, 0, 202, 6, 222, 14, text("watermark-preview"));
    item(21, 0x82, 0x000D, 202, 23, 222, 160, "");
    item(
        20,
        0x80,
        WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        8,
        208,
        124,
        18,
        text("watermark-set-default"),
    );
    item(
        1,
        0x80,
        WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        262,
        208,
        88,
        18,
        text("common-ok"),
    );
    item(
        2,
        0x80,
        WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        359,
        208,
        65,
        18,
        text("common-cancel"),
    );
    v.push(0);
    v.chunks_exact(2)
        .map(|p| p[0] as u32 | ((p[1] as u32) << 16))
        .collect()
}
unsafe fn init(h: HWND, s: &Mark) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    dialog_controls::skin::install(h, &[12])?;
    for id in [1, 2, 10, 20] {
        dialog_controls::button(GetDlgItem(Some(h), id)?)?;
    }
    label(
        h,
        10,
        text(if s.enabled {
            "watermark-active"
        } else {
            "watermark-inactive"
        }),
    )?;
    for key in POSITIONS {
        let label = HSTRING::from(text(key));
        if SendDlgItemMessageW(
            h,
            12,
            CB_ADDSTRING,
            WPARAM(0),
            LPARAM(label.as_ptr() as isize),
        )
        .0 < 0
        {
            return Err(windows::core::Error::new(
                E_FAIL,
                "Watermark layout control",
            ));
        }
    }
    SendDlgItemMessageW(h, 12, CB_SETCURSEL, WPARAM(s.position as usize), LPARAM(0));
    for (id, val) in [
        (11, s.pattern.clone()),
        (13, s.angle.to_string()),
        (14, s.step[0].to_string()),
        (15, s.step[1].to_string()),
        (16, s.size.to_string()),
        (17, format!("#{:06X}", s.rgb)),
        (18, s.opacity.to_string()),
    ] {
        dialog_controls::edit(GetDlgItem(Some(h), id)?)?;
        SendDlgItemMessageW(
            h,
            id,
            0x00c5,
            WPARAM(if id == 11 { 256 } else { 12 }),
            LPARAM(0),
        );
        label(h, id, &val)?;
    }
    Ok(())
}
unsafe fn read(h: HWND, enabled: bool) -> Option<Mark> {
    let color = read_field(h, 17);
    let hex = color.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let s = Mark {
        enabled,
        pattern: read_field(h, 11),
        position: SendDlgItemMessageW(h, 12, CB_GETCURSEL, WPARAM(0), LPARAM(0))
            .0
            .try_into()
            .ok()?,
        angle: read_field(h, 13).parse().ok()?,
        step: [
            read_field(h, 14).parse().ok()?,
            read_field(h, 15).parse().ok()?,
        ],
        size: read_field(h, 16).parse().ok()?,
        rgb: u32::from_str_radix(hex, 16).ok()?,
        opacity: read_field(h, 18).parse().ok()?,
    };
    s.valid().then_some(s)
}
struct Session<'a> {
    preview: super::worker::Preview,
    resolve: &'a dyn Fn() -> Option<String>,
    ready: bool,
    valid: bool,
    preference: &'a super::preference::Preference,
    value: Mark,
    error: Option<windows::core::Error>,
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(result) = dialog_controls::skin::message(h, msg, wp, lp) {
        return result;
    }
    if let Some(bg) = dialog_controls::background_for(h, msg, wp, lp) {
        return bg;
    }
    let ptr = GetWindowLongPtrW(h, USER) as *mut Session;
    if msg == WM_DRAWITEM && matches!(wp.0, 1 | 2 | 10 | 20) {
        let item = &*(lp.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT);
        dialog_controls::skin::button::draw(
            item,
            wp.0 == 1 || (wp.0 == 10 && !ptr.is_null() && (*ptr).value.enabled),
        );
        return 1;
    }
    if msg == WM_DRAWITEM && wp.0 == 21 && !ptr.is_null() {
        let s = &*ptr;
        let item = &*(lp.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT);
        use windows::Win32::Graphics::Gdi::{GetStockObject, SetDCBrushColor, DC_BRUSH, HBRUSH};
        SetDCBrushColor(
            item.hDC,
            dialog_controls::color(dialog_controls::skin::palette(h).surface),
        );
        crate::desktop::thumbnail_display::paint_on(
            item,
            s.preview.thumbnail.as_ref().filter(|_| s.valid),
            HBRUSH(GetStockObject(DC_BRUSH).0),
        );
        return 1;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
        let session = &mut *(lp.0 as *mut Session);
        if let Err(e) = init(h, &session.value) {
            session.error = Some(e);
            let _ = EndDialog(h, 0);
        } else {
            session.ready = true;
            let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(10), LPARAM(0));
        }
        return 1;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, USER, 0);
        return 0;
    }
    let id = (wp.0 & 0xffff) as i32;
    if !ptr.is_null()
        && (*ptr).ready
        && ((msg == WM_COMMAND && (10..=18).contains(&id)) || (msg == WM_TIMER && wp.0 == 33))
    {
        let s = &mut *ptr;
        if msg == WM_COMMAND {
            if id == 10 && lp.0 != 0 && GetDlgItem(Some(h), 10).is_ok_and(|b| b.0 as isize == lp.0)
            {
                s.value.enabled = !s.value.enabled;
                let _ = label(
                    h,
                    10,
                    text(if s.value.enabled {
                        "watermark-active"
                    } else {
                        "watermark-inactive"
                    }),
                );
            }
            let mark = read(h, s.value.enabled);
            s.valid = mark.is_some();
            if let Some(value) = mark {
                let _ = label(h, 19, "");
                s.preview.mark(&value, s.resolve);
                for id in [13, 14, 15, 42, 43, 44] {
                    if let Ok(child) = GetDlgItem(Some(h), id) {
                        let _ = ShowWindow(
                            child,
                            if value.position == 0 {
                                SW_SHOW
                            } else {
                                SW_HIDE
                            },
                        );
                    }
                }
            }
        }
        if s.preview.poll() {
            SetTimer(Some(h), 33, 30, None);
        } else {
            let _ = KillTimer(Some(h), 33);
        }
        if let Ok(view) = GetDlgItem(Some(h), 21) {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(view), None, false);
        }
        return 1;
    }
    if msg == WM_CLOSE || (msg == WM_COMMAND && id == 2) {
        let _ = EndDialog(h, 0);
        return 1;
    }
    if msg == WM_COMMAND && matches!(id, 1 | 20) {
        if let Some(value) = ptr.as_ref().and_then(|s| read(h, s.value.enabled)) {
            let ptr = GetWindowLongPtrW(h, USER) as *mut Session;
            if !ptr.is_null() {
                if id == 20 {
                    let result = (*ptr).preference.save_template(&value);
                    let _ = label(
                        h,
                        19,
                        result
                            .as_ref()
                            .err()
                            .map(String::as_str)
                            .unwrap_or(text("watermark-default-saved")),
                    );
                    return 1;
                }
                (*ptr).value = value;
                let _ = EndDialog(h, 1);
            }
        } else {
            let _ = label(h, 19, text("watermark-invalid"));
        }
        return 1;
    }
    0
}
pub(super) unsafe fn choose(
    owner: HWND,
    current: &Mark,
    preference: &super::preference::Preference,
    preview: super::worker::Preview,
    resolve: &dyn Fn() -> Option<String>,
) -> Result<Option<Mark>> {
    let mut session = Session {
        preview,
        resolve,
        ready: false,
        valid: true,
        preference,
        value: current.clone(),
        error: None,
    };
    let result = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&mut session as *mut _ as isize),
    );
    if let Some(e) = session.error {
        return Err(e);
    }
    match result {
        -1 => Err(windows::core::Error::from_win32()),
        1 => Ok(Some(session.value)),
        _ => Ok(None),
    }
}
