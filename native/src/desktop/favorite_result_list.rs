//! Native virtual report list: only matched indices are rebuilt on edit.
//! The control requests text (including for accessibility) by displayed row.
use super::*;
use std::cell::RefCell;
use windows::Win32::UI::Controls::*;

pub(super) struct Picker<'a> {
    pub entries: &'a [Entry],
    rows: RefCell<Vec<usize>>,
}
impl<'a> Picker<'a> {
    pub fn new(entries: &'a [Entry]) -> Self {
        Self {
            entries,
            rows: RefCell::new(Vec::with_capacity(entries.len())),
        }
    }
    pub unsafe fn refresh(&self, h: HWND) -> Result<()> {
        let mut text = [0u16; 257];
        let len = GetDlgItemTextW(h, EDIT, &mut text) as usize;
        let q = Query::new(&String::from_utf16_lossy(&text[..len]));
        let list = GetDlgItem(Some(h), LIST)?;
        let count = {
            let mut rows = self.rows.borrow_mut();
            rows.clear();
            rows.extend(
                self.entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| e.keywords.matches(&q).then_some(i)),
            );
            rows.len()
        }; // Never hold a mutable borrow across a synchronous HWND callback.
        let _hold = neuro_mini_ui::paint_batch::Hold::new(list);
        if SendMessageW(list, LVM_SETITEMCOUNT, Some(WPARAM(count)), None).0 == 0 {
            return Err(Error::new(E_FAIL, "Favorite result count rejected"));
        }
        let mut item = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
            ..Default::default()
        };
        SendMessageW(
            list,
            LVM_SETITEMSTATE,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(&item as *const _ as isize)),
        );
        if count != 0 {
            item.state = item.stateMask;
            SendMessageW(
                list,
                LVM_SETITEMSTATE,
                Some(WPARAM(0)),
                Some(LPARAM(&item as *const _ as isize)),
            );
            SendMessageW(list, LVM_ENSUREVISIBLE, Some(WPARAM(0)), None);
        }
        Ok(())
    }
    pub unsafe fn selected(&self, h: HWND) -> Option<usize> {
        let list = GetDlgItem(Some(h), LIST).ok()?;
        let row = SendMessageW(
            list,
            LVM_GETNEXTITEM,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(LVNI_SELECTED as isize)),
        )
        .0;
        self.rows.borrow().get(usize::try_from(row).ok()?).copied()
    }
    pub unsafe fn display(&self, notification: &mut NMLVDISPINFOW) {
        let item = &mut notification.item;
        if !item.mask.contains(LVIF_TEXT) || item.pszText.is_null() || item.cchTextMax <= 0 {
            return;
        }
        let rows = self.rows.borrow();
        let label = rows
            .get(item.iItem as usize)
            .map_or("", |i| self.entries[*i].label.as_str());
        let output = std::slice::from_raw_parts_mut(item.pszText.0, item.cchTextMax as usize);
        let mut n = 0;
        for ch in label.chars() {
            if n + ch.len_utf16() >= output.len() {
                break;
            }
            n += ch.encode_utf16(&mut output[n..]).len();
        }
        output[n] = 0;
    }
}
pub(super) unsafe fn init() -> Result<()> {
    InitCommonControlsEx(&INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES,
    })
    .ok()
}
pub(super) unsafe fn column(list: HWND, width: i32) -> Result<()> {
    let column = LVCOLUMNW {
        mask: LVCF_WIDTH,
        cx: width,
        ..Default::default()
    };
    if SendMessageW(
        list,
        LVM_INSERTCOLUMNW,
        Some(WPARAM(0)),
        Some(LPARAM(&column as *const _ as isize)),
    )
    .0 == -1
    {
        return Err(Error::new(E_FAIL, "Favorite list column unavailable"));
    }
    Ok(())
}
