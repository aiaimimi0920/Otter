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
    sheet: Cell<grid::Sheet>,
    error: Cell<Option<Error>>,
}
#[path = "extension_structured_layout.rs"]
mod layout;
use layout::{refresh, template};
#[path = "extension_structured_grid.rs"]
mod grid;
impl Dialog<'_> {
    fn discard(&self) {
        let mut s = self.sheet.get();
        s.discard();
        self.sheet.set(s);
    }
}
unsafe fn protected(h: HWND) -> Result<()> {
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::new(E_ACCESSDENIED, text("ocr-structured-stale")));
    }
    Ok(())
}
unsafe fn owned_enabled(h: HWND, id: usize, lp: LPARAM) -> bool {
    GetDlgItem(Some(h), id as i32).is_ok_and(|b| {
        b.0 as isize == lp.0
            && windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(b).as_bool()
    })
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
        if msg == WM_CLOSE
            || (msg == WM_COMMAND
                && (wp.0 == 2 || (wp.0 & 0xffff) == crate::desktop::modal_shell::CLOSE_ID as usize))
        {
            d.discard();
            EndDialog(h, 0)?;
            return Ok(1);
        }
        if msg != WM_INITDIALOG {
            if let Some(handled) = layout::handle_theme(h, d, msg, wp, lp) {
                return Ok(handled);
            }
        }
        if !matches!(msg, WM_INITDIALOG | WM_COMMAND | WM_TIMER) {
            return Ok(0);
        }
        if !(d.current)() {
            return Err(stale());
        }
        // Navigation changes which attachment or cells the next export will use.
        // Accept the same owned button notifications as export itself; Esc is handled above.
        if msg == WM_COMMAND {
            if !owned_enabled(h, wp.0, lp) {
                return Ok(1);
            }
            protected(h)?;
        }
        match msg {
            WM_INITDIALOG => {
                SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
                protected(h)?;
                layout::install_theme(h)?;
                if SetTimer(Some(h), 1, 250, None) == 0 {
                    return Err(Error::from_win32());
                }
                grid::install(h, d)?;
                refresh(h, d)?;
            }
            WM_TIMER => protected(h)?,
            WM_COMMAND if matches!(wp.0, 19 | 20) => {
                let count = d.blocks.len();
                let delta = if wp.0 == 19 { count - 1 } else { 1 };
                d.index.set((d.index.get() + delta) % count);
                d.sheet.set(Default::default());
                refresh(h, d)?;
            }
            WM_COMMAND if matches!(wp.0, 21..=23 | 26 | 27) => {
                if let Block::Table(g) = &d.blocks[d.index.get()] {
                    let mut s = d.sheet.get();
                    if wp.0 == 23 {
                        s = Default::default()
                    } else {
                        let (r, c) = g.size();
                        s.page([r, c], usize::from(matches!(wp.0, 22 | 27)), wp.0 >= 26);
                    }
                    d.sheet.set(s);
                    refresh(h, d)?;
                }
            }
            WM_COMMAND if wp.0 == 24 => {
                if let Block::Formula(source) = &d.blocks[d.index.get()] {
                    crate::desktop::clipboard::copy_extension_text_checked(h, source, d.current)?;
                    EndDialog(h, 0)?;
                }
            }
            WM_COMMAND if (40..40 + grid::PAGE).contains(&wp.0) => {
                if let Block::Table(g) = &d.blocks[d.index.get()] {
                    let mut s = d.sheet.get();
                    let col = s.offset[1] + wp.0 - 40;
                    let (rows, cols) = g.size();
                    if col < cols {
                        s.select_column(rows, col);
                        d.sheet.set(s);
                        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                            Some(GetDlgItem(Some(h), 33)?),
                            None,
                            false,
                        );
                        layout::status(h, d)?;
                    }
                }
            }
            WM_COMMAND if wp.0 == 25 => {
                let mut s = d.sheet.get();
                if matches!(d.blocks[d.index.get()], Block::Table(_)) {
                    if let Some(cell) = s.start_cell() {
                        s.corner = Some(cell);
                        d.sheet.set(s);
                        layout::status(h, d)?;
                    }
                }
            }
            WM_COMMAND if (10..14).contains(&wp.0) => {
                if d.sheet.get().ready()
                    && (wp.0 == 10 || matches!(d.blocks[d.index.get()], Block::Table(_)))
                {
                    EndDialog(h, wp.0 as isize)?;
                }
            }
            _ => {}
        }
        Ok(1)
    })();
    result.unwrap_or_else(|e| {
        d.discard();
        d.error.set(Some(e));
        let _ = EndDialog(h, 0);
        1
    })
}
pub(super) unsafe fn choose(
    owner: HWND,
    blocks: &[Block],
    current: &dyn Fn() -> bool,
) -> Result<Option<(usize, Format, Option<[usize; 4]>)>> {
    let d = Dialog {
        blocks,
        current,
        index: Cell::new(0),
        sheet: Default::default(),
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
        10..=13 => Ok(Some((
            d.index.get(),
            FORMATS[code as usize - 10],
            d.sheet.get().range,
        ))),
        _ => Ok(None),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "extension_structured_grid_tests.rs"]
mod tests;
