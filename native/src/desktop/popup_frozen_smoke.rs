//! Verify real menu models/background indexing/bottom-scroll appending without entering the system clipboard or borrowing the application model.
use super::*;
use windows::{
    core::Error,
    Win32::Foundation::{E_FAIL, HWND, POINT},
};
pub(in crate::desktop) fn select(hwnd: HWND, source: Source, library: usize) -> Result<Choice> {
    select_action(hwnd, source, library, false)
}
pub(in crate::desktop) fn select_action(
    hwnd: HWND,
    source: Source,
    library: usize,
    remove: bool,
) -> Result<Choice> {
    let mut tree = Vec::new();
    let mut model = LibraryMenu::attach(&mut tree, Some(source), Workers::default());
    let mut menu = Cascade::open(hwnd, tree, POINT { x: 30, y: 30 })?;
    model.update(&mut menu)?;
    for _ in 0..=library {
        menu.key(0x28)?;
    }
    menu.key(0x0d)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while model.data.is_none() {
        model.update(&mut menu)?;
        if std::time::Instant::now() >= deadline {
            return Err(Error::new(E_FAIL, "Frozen menu index timed out"));
        }
        crate::desktop::smoke_timing::sleep(std::time::Duration::from_millis(1));
    }
    if model
        .entries(library)
        .is_none_or(|entries| entries.len() != 65)
    {
        return Err(Error::new(E_FAIL, "Frozen menu fixture index mismatch"));
    }
    // With no focus, move upward to the current last card; reaching the viewport bottom automatically appends the final entry.
    menu.key(0x26)?;
    if menu.closed() || menu.take_command().is_some() {
        return Err(Error::new(E_FAIL, "Gallery scrolling closed menu"));
    }
    model.update(&mut menu)?;
    if model.loaded[library] != 65 || !menu.submenu_open(model.roots[library]) {
        return Err(Error::new(E_FAIL, "Frozen trailing entry not loaded"));
    }
    menu.key(0x27)?;
    menu.key(0x0d)?;
    // Move right to select the appended final entry; Enter expands and focuses its first action, then one more downward move selects delete.
    if remove {
        menu.key(0x28)?;
    }
    menu.key(0x0d)?;
    if !menu.closed() {
        return Err(Error::new(E_FAIL, "Frozen leaf did not close menu"));
    }
    let choice = menu
        .take_command()
        .and_then(|command| model.take(command))
        .ok_or_else(|| Error::new(E_FAIL, "Frozen selection lost painted identity"))?;
    if choice.entry_id != ["entry-0", "entry-64"][library] || choice.remove != remove {
        return Err(Error::new(
            E_FAIL,
            "Frozen scrolling selected wrong identity",
        ));
    }
    Ok(choice)
}
