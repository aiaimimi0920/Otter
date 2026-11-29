//! Protected, non-editable local preview. JSON never controls window styles, labels or commands.
use super::*;
use std::cell::Cell;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const FORMATS: [Format; 4] = [Format::Text, Format::Csv, Format::Tsv, Format::Markdown];
struct Dialog<'a> {
    blocks: &'a [Block],
    current: &'a dyn Fn() -> bool,
    index: Cell<usize>,
    error: Cell<Option<Error>>,
}
fn template() -> Vec<u32> {
    let mut v = Vec::new();
    let word = |v: &mut Vec<u16>, x: u32| v.extend([x as u16, (x >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    word(
        &mut v,
        WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    word(&mut v, 0);
    v.extend([8, 0, 0, 350, 183, 0, 0]);
    string(&mut v, text("ocr-structured-title"));
    v.push(9);
    string(&mut v, "Segoe UI");
    let mut item = |id, class, style, x, y, w, h, label: &str| {
        if v.len() % 2 != 0 {
            v.push(0)
        }
        word(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style);
        word(&mut v, 0);
        v.extend([x, y, w, h, id, 0xffff, class]);
        string(&mut v, label);
        v.push(0);
    };
    const SS_NOPREFIX: u32 = 0x80; // WinUser.h: render '&' literally.
    item(31, 0x82, SS_NOPREFIX, 7, 6, 335, 12, "");
    item(32, 0x82, SS_NOPREFIX, 7, 22, 335, 110, "");
    for (i, label) in [
        "ocr-structured-txt",
        "ocr-structured-csv",
        "ocr-structured-tsv",
        "ocr-structured-md",
    ]
    .into_iter()
    .enumerate()
    {
        item(
            10 + i as u16,
            0x80,
            WS_TABSTOP.0,
            6 + 85 * i as u16,
            138,
            82,
            16,
            text(label),
        );
    }
    item(
        20,
        0x80,
        WS_TABSTOP.0,
        6,
        160,
        100,
        16,
        text("ocr-structured-next"),
    );
    item(
        2,
        0x80,
        WS_TABSTOP.0,
        255,
        160,
        88,
        16,
        text("common-cancel"),
    );
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
unsafe fn refresh(h: HWND, d: &Dialog<'_>) -> Result<()> {
    let i = d.index.get();
    let b = &d.blocks[i];
    SetDlgItemTextW(
        h,
        31,
        &HSTRING::from(crate::ui_text::format(
            "ocr-structured-page",
            &[
                ("index", ((i + 1) as i64).into()),
                ("count", (d.blocks.len() as i64).into()),
            ],
        )),
    )?;
    SetDlgItemTextW(h, 32, &HSTRING::from(b.preview()))?;
    for cmd in 11..=13 {
        let _ = EnableWindow(GetDlgItem(Some(h), cmd)?, matches!(b, Block::Table(_)));
    }
    let _ = EnableWindow(GetDlgItem(Some(h), 20)?, d.blocks.len() > 1);
    Ok(())
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(d) = (GetWindowLongPtrW(h, USER) as *const Dialog).as_ref() else {
        return 0;
    };
    let result = (|| -> Result<isize> {
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(h, USER, 0);
            return Ok(0);
        }
        if msg == WM_CLOSE || msg == WM_COMMAND && wp.0 == 2 {
            EndDialog(h, 0)?;
            return Ok(1);
        }
        if !matches!(msg, WM_INITDIALOG | WM_COMMAND | WM_TIMER) {
            return Ok(0);
        }
        if !(d.current)() {
            return Err(stale());
        }
        match msg {
            WM_INITDIALOG => {
                SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
                let mut affinity = 0;
                GetWindowDisplayAffinity(h, &mut affinity)?;
                if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
                    return Err(Error::new(E_ACCESSDENIED, text("ocr-structured-stale")));
                }
                if SetTimer(Some(h), 1, 250, None) == 0 {
                    return Err(Error::from_win32());
                }
                refresh(h, d)?;
            }
            WM_COMMAND if wp.0 == 20 => {
                d.index.set((d.index.get() + 1) % d.blocks.len());
                refresh(h, d)?;
            }
            WM_COMMAND if (10..14).contains(&wp.0) => {
                if wp.0 == 10 || matches!(d.blocks[d.index.get()], Block::Table(_)) {
                    EndDialog(h, wp.0 as isize)?;
                }
            }
            _ => {}
        }
        Ok(1)
    })();
    result.unwrap_or_else(|e| {
        d.error.set(Some(e));
        let _ = EndDialog(h, 0);
        1
    })
}
pub(super) unsafe fn choose(
    owner: HWND,
    blocks: &[Block],
    current: &dyn Fn() -> bool,
) -> Result<Option<(usize, Format)>> {
    let d = Dialog {
        blocks,
        current,
        index: Cell::new(0),
        error: Default::default(),
    };
    let code = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&d as *const _ as isize),
    );
    if let Some(e) = d.error.take() {
        return Err(e);
    }
    match code {
        -1 => Err(Error::from_win32()),
        10..=13 => Ok(Some((d.index.get(), FORMATS[code as usize - 10]))),
        _ => Ok(None),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests {
    use super::*;
    #[test]
    fn protected_private_preview_displays_literal_source_and_rejects_revoked_export() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let block = [Block::Formula("$A&B=合成$".into())];
            let allowed = Cell::new(true);
            let current = || allowed.get();
            let d = Dialog {
                blocks: &block,
                index: Cell::new(0),
                error: Default::default(),
                current: &current,
            };
            let h = CreateDialogIndirectParamW(
                None,
                template().as_ptr().cast(),
                None,
                Some(proc),
                LPARAM(&d as *const _ as isize),
            )
            .unwrap();
            assert!(
                d.error.take().is_none(),
                "private preview must confirm display affinity"
            );
            let mut affinity = 0;
            GetWindowDisplayAffinity(h, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            let mut buf = [0; 64];
            let n = GetDlgItemTextW(h, 32, &mut buf);
            assert_eq!(
                String::from_utf16(&buf[..n as usize]).unwrap(),
                "$A&B=合成$"
            );
            assert!(
                !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                    GetDlgItem(Some(h), 11).unwrap()
                )
                .as_bool()
            );
            allowed.set(false);
            SendMessageW(h, WM_COMMAND, Some(WPARAM(10)), None);
            assert_eq!(d.error.take().unwrap().code(), E_ABORT);
            if IsWindow(Some(h)).as_bool() {
                DestroyWindow(h).unwrap();
            }
        })
    }
}
