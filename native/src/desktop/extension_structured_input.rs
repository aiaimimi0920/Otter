//! Inspect only visible, currently declared attachments on a settled static pin.
//! Never start recognition, open a URL, or derive an export path from OCR text.
use super::{export_image_autosave, extension_document, State};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    extension_visual::structured::{self, Block},
    structured_ocr_export::Format,
    ui_text::text,
};
use std::{path::Path, sync::Arc};
use windows::core::{Error, Result, HSTRING};
#[path = "extension_structured_dialog.rs"]
mod dialog;
pub(super) const COMMAND: usize = 0x230d;
fn size(state: &State) -> Option<[u32; 2]> {
    let c = state.canvas.borrow();
    if !c.pinned
        || c.live_pin
        || c.minified.is_some()
        || state.group_locked.get()
        || c.editor.draft().is_some()
        || state.resolved_display.borrow().is_some()
        || !super::display_snapshot::ready(state)
    {
        return None;
    }
    let image = c.image.as_ref()?;
    Some([image.width, image.height])
}
pub(super) unsafe fn append(menu: HMENU, state: &State) -> Result<()> {
    if size(state).is_some()
        && state
            .extension_document
            .borrow()
            .store
            .items()
            .iter()
            .any(|i| {
                i.is_visible()
                    && i.attachment.plugin() == crate::extension_visual::OCR
                    && structured::reserved(i.attachment.type_id())
            })
    {
        AppendMenuW(
            menu,
            MF_STRING,
            COMMAND,
            &HSTRING::from(text("ocr-structured-title")),
        )?;
    }
    Ok(())
}
struct Session {
    stamp: extension_document::Stamp,
    catalog: Arc<crate::loom_extension_snapshot::Snapshot>,
    blocks: Vec<Block>,
}
impl Session {
    fn collect(state: &State) -> Option<Self> {
        let size = size(state)?;
        extension_document::observe(state);
        let doc = state.extension_document.borrow();
        let catalog = state.extensions.borrow().snapshot.clone()?;
        let rev = doc.revision()?;
        let blocks = doc
            .store
            .items()
            .iter()
            .filter_map(|i| structured::read(&catalog, i, rev, size))
            .take(32)
            .collect::<Vec<_>>();
        (!blocks.is_empty()).then(|| Self {
            stamp: doc.stamp(),
            catalog,
            blocks,
        })
    }
    fn current(&self, state: &State) -> bool {
        if size(state).is_none() {
            return false;
        }
        extension_document::observe(state);
        self.stamp.matches(&state.extension_document.borrow())
            && state
                .extensions
                .borrow()
                .snapshot
                .as_ref()
                .is_some_and(|v| Arc::ptr_eq(v, &self.catalog))
    }
}
fn stale() -> Error {
    Error::new(E_ABORT, text("ocr-structured-stale"))
}
fn publish(
    block: &Block,
    format: Format,
    range: Option<[usize; 4]>,
    path: &Path,
    current: impl Fn() -> bool,
) -> Result<()> {
    if !current() {
        return Err(stale());
    }
    let output = match (block, range) {
        (Block::Table(g), Some(bounds)) => g.render(format, bounds),
        (_, None) => block.export(format),
        _ => None,
    }
    .ok_or_else(stale)?;
    let dir = export_image_autosave::grant(path)
        .map_err(|_| Error::new(E_ACCESSDENIED, text("ocr-structured-save-error")))?;
    if !current() {
        return Err(stale());
    }
    dir.structured_text(&output, format)
        .map_err(|_| Error::new(E_FAIL, text("ocr-structured-save-error")))
}
pub(super) unsafe fn open(hwnd: HWND, state: &State) -> Result<()> {
    let Some(_guard) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(());
    };
    let session = Session::collect(state).ok_or_else(stale)?;
    let current = || state.lifetime.owns(hwnd) && session.current(state);
    let Some((index, format, range)) = dialog::choose(hwnd, &session.blocks, &current)? else {
        return Ok(());
    };
    if !current() {
        return Err(stale());
    }
    let Some(path) = super::session_asset_dialog::choose_path(hwnd, text("ocr-structured-folder"))?
    else {
        return Ok(());
    };
    publish(&session.blocks[index], format, range, &path, current)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests {
    use super::*;
    #[test]
    fn consented_directory_writes_only_inert_selected_bytes_and_preserves_prior_output() {
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let root = project.join(".tmp").join(format!(
            "f14-{:?}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        assert!(root
            .canonicalize()
            .unwrap()
            .starts_with(project.canonicalize().unwrap()));
        let mut grid = crate::structured_ocr_export::Grid::new(2, 2).unwrap();
        grid.place(1, 0, 1, 1, "outside").unwrap();
        grid.place(0, 0, 1, 1, "+1").unwrap();
        grid.place(0, 1, 1, 1, "合成").unwrap();
        let block = Block::Table(grid);
        let range = Some([0, 0, 1, 2]);
        publish(&block, Format::Csv, range, &root, || true).unwrap();
        publish(&block, Format::Csv, range, &root, || true).unwrap();
        let authorized = std::cell::Cell::new(true);
        assert!(publish(&block, Format::Tsv, range, &root, || authorized
            .replace(false))
        .is_err());
        let entries = std::fs::read_dir(&root)
            .unwrap()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(entries.len(), 2);
        for e in entries {
            assert_eq!(e.path().extension().unwrap(), "csv");
            assert_eq!(
                std::fs::read(e.path()).unwrap(),
                "\"'+1\",\"合成\"".as_bytes()
            );
            std::fs::remove_file(e.path()).unwrap();
        }
        let plain = Block::Plain("=合成\nA&B".into());
        for fmt in [Format::Csv, Format::Tsv, Format::Markdown] {
            assert!(publish(&plain, fmt, None, &root, || true).is_err());
        }
        assert!(publish(&plain, Format::Text, range, &root, || true).is_err());
        assert!(publish(&plain, Format::Text, None, &root, || false).is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        publish(&plain, Format::Text, None, &root, || true).unwrap();
        let entries = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].extension().unwrap(), "txt");
        assert_eq!(std::fs::read(&entries[0]).unwrap(), "=合成\nA&B".as_bytes());
        std::fs::remove_file(&entries[0]).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
