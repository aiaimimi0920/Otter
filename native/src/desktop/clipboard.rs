//! Respond only to explicit copy commands; complete allocation/encoding first and transfer ownership to the system after SetClipboardData succeeds.
use super::image::Image;
#[path = "clipboard_html.rs"]
mod clipboard_html;
#[cfg(test)]
pub(super) use clipboard_html::capture_formula_copy;
pub(super) use clipboard_html::{copy_formula, formula_sequence};
#[path = "clipboard_text.rs"]
mod text;
use crate::win_prelude::foundation::*;
#[cfg(test)]
pub(super) use text::capture_extension_copy;
pub(super) use text::copy_checked as copy_text_checked;
pub(super) use text::copy_extension_checked as copy_extension_text_checked;
pub(super) use text::copy_extension_guarded as copy_extension_text_guarded;
pub(super) use text::copy_full_checked as copy_full_text_checked;
pub(super) use text::copy_palette_checked;
use windows::core::{Error, Result};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

struct Clipboard;
impl Clipboard {
    unsafe fn close(self) -> Result<()> {
        let result = CloseClipboard();
        if result.is_ok() {
            std::mem::forget(self);
        }
        result
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
struct Memory(HGLOBAL);
impl Drop for Memory {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}
struct Locked(HGLOBAL);
impl Drop for Locked {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.0);
        }
    }
}

struct Prepared {
    // Field order releases undelivered HGLOBALs before returning the budget.
    memory: Option<Memory>,
    _lease: crate::byte_budget::Lease,
}
impl Prepared {
    unsafe fn transfer(mut self, format: u32) -> Result<()> {
        SetClipboardData(format, Some(HANDLE(self.memory.as_ref().unwrap().0 .0)))?;
        std::mem::forget(self.memory.take().unwrap());
        Ok(())
    }
}

fn dib_size(image: &Image, rect: RECT) -> Result<usize> {
    if rect.left < 0
        || rect.top < 0
        || rect.right <= rect.left
        || rect.bottom <= rect.top
        || rect.right > image.width as i32
        || rect.bottom > image.height as i32
        || crate::viewport::checked_image_bytes(image.width, image.height)
            != Some(image.pixels.len())
    {
        return Err(Error::new(
            E_INVALIDARG,
            "Invalid clipboard image rectangle",
        ));
    }
    let count = crate::viewport::checked_image_bytes(
        (rect.right - rect.left) as u32,
        (rect.bottom - rect.top) as u32,
    )
    .ok_or_else(|| Error::new(E_INVALIDARG, "Clipboard image exceeds budget"))?;
    Ok(count + 40)
}
fn encode_dib(image: &Image, rect: RECT, bytes: &mut [u8]) -> Result<()> {
    let count = dib_size(image, rect)?;
    if bytes.len() != count {
        return Err(Error::new(E_INVALIDARG, "Invalid clipboard buffer size"));
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    bytes[..40].fill(0);
    bytes[..4].copy_from_slice(&40u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&width.to_le_bytes());
    // Top-down BI_RGB DIB; do not create another buffer by flipping the whole image.
    bytes[8..12].copy_from_slice(&(-height).to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&32u16.to_le_bytes());
    bytes[20..24].copy_from_slice(&((count - 40) as u32).to_le_bytes());
    let stride = image.width as usize * 4;
    for (row, destination) in bytes[40..].chunks_exact_mut(width as usize * 4).enumerate() {
        let start = (rect.top as usize + row) * stride + rect.left as usize * 4;
        destination.copy_from_slice(&image.pixels[start..start + destination.len()]);
        for pixel in destination.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    Ok(())
}
unsafe fn prepare(size: usize, fill: impl FnOnce(&mut [u8]) -> Result<()>) -> Result<Prepared> {
    let mut lease = crate::pixels::reserve(size)
        .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Clipboard staging budget exhausted"))?;
    let memory = Memory(GlobalAlloc(GMEM_MOVEABLE, size)?);
    if !lease.grow_to(GlobalSize(memory.0)) {
        return Err(Error::new(
            E_OUTOFMEMORY,
            "Clipboard allocation exceeds budget",
        ));
    }
    let pointer = GlobalLock(memory.0);
    if pointer.is_null() {
        return Err(Error::from_win32());
    }
    let lock = Locked(memory.0);
    fill(std::slice::from_raw_parts_mut(pointer.cast::<u8>(), size))?;
    drop(lock);
    Ok(Prepared {
        memory: Some(memory),
        _lease: lease,
    })
}
unsafe fn publish(
    owner: HWND,
    format: u32,
    size: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<()>,
) -> Result<()> {
    let prepared = prepare(size, fill)?;
    // Do not touch the system clipboard before preparation succeeds. Publication failure after EmptyClipboard cannot restore third-party formats.
    OpenClipboard(Some(owner))?;
    let _clipboard = Clipboard;
    EmptyClipboard()?;
    prepared.transfer(format)
}
unsafe fn publish_prepared_guarded(
    owner: HWND,
    format: u32,
    prepared: Prepared,
    before: impl FnOnce() -> bool,
    after: impl FnOnce() -> bool,
) -> Result<()> {
    OpenClipboard(Some(owner))?;
    let _clipboard = Clipboard;
    transfer_guarded(
        before,
        after,
        || EmptyClipboard(),
        || prepared.transfer(format),
    )
}
pub(super) fn transfer_guarded(
    before: impl FnOnce() -> bool,
    after: impl FnOnce() -> bool,
    clear: impl FnOnce() -> Result<()>,
    transfer: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let require = |allowed: bool| {
        allowed
            .then_some(())
            .ok_or_else(|| Error::new(E_ABORT, "Clipboard publication authority changed"))
    };
    require(before())?;
    clear()?;
    // EmptyClipboard may notify the former owner synchronously. Recheck
    // request authority, not its sequence: our own clear advances that value.
    require(after())?;
    transfer()
}
pub(super) unsafe fn copy_image(owner: HWND, image: &Image, rect: RECT) -> Result<()> {
    let size = dib_size(image, rect)?;
    let full = rect.left == 0
        && rect.top == 0
        && rect.right == image.width as i32
        && rect.bottom == image.height as i32;
    if full && otter_core::window_corner_mask::has_transparency(&image.pixels) {
        let payload = super::export::clipboard_raw(image)?;
        // A failure can happen after EmptyClipboard. Never retry as opaque CF_DIB.
        return match copy_formats_checked(owner, &payload, &[], None, &mut None)? {
            Attempt::Finished(_) => Ok(()),
            Attempt::Busy(error) => Err(error),
        };
    }
    publish(owner, 8, size, |bytes| encode_dib(image, rect, bytes)) // CF_DIB
}
pub(super) unsafe fn copy_region(
    owner: HWND,
    image: &Image,
    rect: RECT,
    origin: POINT,
    release_archive: Option<&super::export_image_autosave::Shared>,
) -> Result<()> {
    copy_image(owner, image, rect)?;
    archive_confirmed_region(
        release_archive,
        || publication_receipt(owner),
        || super::export_image_autosave::frozen(image, rect, origin),
    );
    Ok(())
}
fn archive_confirmed_region(
    release_archive: Option<&super::export_image_autosave::Shared>,
    receipt: impl FnOnce() -> Result<Option<u32>>,
    submit: impl FnOnce(),
) {
    // Frozen selectors still own their scope; post-selector deliveries must
    // rebind to the initiating window, only after clipboard publication.
    let _scope = release_archive.map(super::export_image_autosave::Selector::enter);
    if super::export_image_autosave::frozen_enabled() {
        match receipt() {
            Ok(Some(_)) => submit(),
            Ok(None) => {}
            Err(e) => eprintln!("native-archive-receipt: {e}"),
        }
    }
}
/// Callers must finish writing files and keep them valid; this layer transfers only clipboard memory and does not own disk-file lifetime.
/// Publication after EmptyClipboard may be partial; even on failure, prepared files cannot therefore be deleted immediately.
pub(super) enum Attempt {
    Busy(Error),
    Finished(Option<u32>),
}
pub(super) unsafe fn copy_formats_checked(
    owner: HWND,
    payload: &super::clipboard_bitmap::Payload,
    files: &[std::path::PathBuf],
    expected_sequence: Option<u32>,
    staging: &mut Option<PreparedFormats>,
) -> Result<Attempt> {
    if staging.is_none() {
        *staging = Some(prepare_formats(payload, files)?);
    }
    let format = RegisterClipboardFormatW(windows::core::w!("PNG"));
    if format == 0 {
        return Err(Error::from_win32());
    }
    if let Err(error) = OpenClipboard(Some(owner)) {
        // Only retry an acquisition failure with evidence of a current holder.
        // No mutation has happened; in particular never retry a partial transfer.
        return if error.code() == E_ACCESSDENIED
            && GetOpenClipboardWindow().is_ok_and(|h| !h.is_invalid())
        {
            Ok(Attempt::Busy(error))
        } else {
            Err(error)
        };
    }
    let clipboard = Clipboard;
    let prepared = staging.take().unwrap();
    // Recheck after locking to cover external changes during cache publication and HGLOBAL preparation.
    publish_checked(
        expected_sequence,
        || GetClipboardSequenceNumber(),
        || {
            EmptyClipboard()?;
            prepared.deliver(format, |id, m| m.transfer(id))?;
            // Windows synthesizes additional image formats and advances the sequence on close; do not return a pre-close receipt.
            clipboard.close()
        },
        || publication_receipt(owner),
    )
    .map(Attempt::Finished)
}

unsafe fn publication_receipt(owner: HWND) -> Result<Option<u32>> {
    // Do not reopen the clipboard after CloseClipboard; active listeners or
    // clipboard-history readers can hold the lock briefly after our commit.
    Ok(confirm_receipt(
        owner,
        || GetClipboardSequenceNumber(),
        || GetClipboardOwner().ok(),
    ))
}

fn confirm_receipt(
    owner: HWND,
    sequence: impl Fn() -> u32,
    current_owner: impl Fn() -> Option<HWND>,
) -> Option<u32> {
    let before = sequence();
    if before == 0 || current_owner() != Some(owner) {
        return None;
    }
    let after = sequence();
    (after == before).then_some(after)
}

fn publish_checked(
    expected: Option<u32>,
    sequence: impl Fn() -> u32,
    transfer: impl FnOnce() -> Result<()>,
    receipt: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if !sequence_allows(expected, &sequence) {
        return Ok(None);
    }
    transfer()?;
    receipt()
}

pub(super) struct PreparedFormats {
    png: Prepared,
    dib: Prepared,
    files: Option<Prepared>,
}
impl PreparedFormats {
    fn deliver(self, png_id: u32, mut put: impl FnMut(u32, Prepared) -> Result<()>) -> Result<()> {
        put(png_id, self.png)?;
        put(17, self.dib)?;
        if let Some(files) = self.files {
            put(15, files)?;
        }
        Ok(())
    }
}
#[cfg(test)]
pub(super) unsafe fn isolated_formats(
    payload: &super::clipboard_bitmap::Payload,
    paths: &[std::path::PathBuf],
) -> Result<(Vec<u8>, Vec<u8>, Vec<std::path::PathBuf>)> {
    let sizes = [
        payload.png.len(),
        payload.dibv5.len(),
        super::paste_input::file::encode(paths)?.len(),
    ];
    let mut bytes = Vec::new();
    // Local stand-in for the dynamically registered PNG ID. Lock only
    // HGLOBALs allocated by this request, never the station clipboard.
    prepare_formats(payload, paths)?.deliver(0xc001, |id, m| {
        let i = bytes.len();
        if [0xc001, 17, 15].get(i) != Some(&id) {
            return Err(Error::from(E_INVALIDARG));
        }
        let handle = m.memory.as_ref().unwrap().0;
        let p = GlobalLock(handle);
        if p.is_null() {
            return Err(Error::from_win32());
        }
        let _locked = Locked(handle);
        bytes.push(std::slice::from_raw_parts(p.cast::<u8>(), sizes[i]).to_vec());
        Ok(())
    })?;
    let [png, dib, files]: [Vec<u8>; 3] =
        bytes.try_into().map_err(|_| Error::from(E_INVALIDARG))?;
    Ok((png, dib, super::paste_input::file::parse(&files)?))
}
fn sequence_allows(expected: Option<u32>, current: impl FnOnce() -> u32) -> bool {
    expected.is_none_or(|expected| current() == expected)
}
unsafe fn prepare_formats(
    payload: &super::clipboard_bitmap::Payload,
    files: &[std::path::PathBuf],
) -> Result<PreparedFormats> {
    let png = &payload.png;
    if png.len() < 24
        || png.len() > 257 * 1024 * 1024
        || !png.starts_with(b"\x89PNG\r\n\x1a\n")
        || &png[12..16] != b"IHDR"
    {
        return Err(Error::new(E_INVALIDARG, "Invalid clipboard PNG"));
    }
    let png_w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let png_h = u32::from_be_bytes(png[20..24].try_into().unwrap());
    let dib = &payload.dibv5;
    if dib.len() < 124 || u32::from_le_bytes(dib[0..4].try_into().unwrap()) != 124 {
        return Err(Error::new(E_INVALIDARG, "Invalid clipboard bitmap"));
    }
    let dib_w = u32::from_le_bytes(dib[4..8].try_into().unwrap());
    let dib_h = i32::from_le_bytes(dib[8..12].try_into().unwrap()).unsigned_abs();
    if (dib_w, dib_h) != (png_w, png_h)
        || crate::viewport::checked_image_bytes(dib_w, dib_h).and_then(|n| n.checked_add(124))
            != Some(dib.len())
    {
        return Err(Error::new(E_INVALIDARG, "Invalid clipboard bitmap"));
    }
    let file_bytes = if files.is_empty() {
        None
    } else {
        Some(super::paste_input::file::encode(files)?)
    };
    // Prepare all HGLOBALs first; publish all formats in one Open/Empty cycle, without clearing individually.
    let png_memory = prepare(png.len(), |bytes| {
        bytes.copy_from_slice(png);
        Ok(())
    })?;
    let dib_memory = prepare(payload.dibv5.len(), |bytes| {
        bytes.copy_from_slice(&payload.dibv5);
        Ok(())
    })?;
    let files = file_bytes
        .as_ref()
        .map(|data| {
            prepare(data.len(), |bytes| {
                bytes.copy_from_slice(data);
                Ok(())
            })
        })
        .transpose()?;
    Ok(PreparedFormats {
        png: png_memory,
        dib: dib_memory,
        files,
    })
}
pub(super) unsafe fn copy_files(owner: HWND, paths: &[std::path::PathBuf]) -> Result<()> {
    let bytes = super::paste_input::file::encode(paths)?;
    publish(owner, 15, bytes.len(), |dst| {
        dst.copy_from_slice(&bytes);
        Ok(())
    })
}
pub(super) unsafe fn copy_files_checked(
    owner: HWND,
    paths: &[std::path::PathBuf],
    expected_sequence: u32,
    current: impl Fn() -> bool,
) -> Result<()> {
    let bytes = super::paste_input::file::encode(paths)?;
    let prepared = prepare(bytes.len(), |dst| {
        dst.copy_from_slice(&bytes);
        Ok(())
    })?;
    publish_prepared_guarded(
        owner,
        15,
        prepared,
        || {
            expected_sequence != 0
                && sequence_allows(Some(expected_sequence), || GetClipboardSequenceNumber())
                && current()
        },
        &current,
    )
}
pub(super) unsafe fn copy_color(
    owner: HWND,
    rgb: [u8; 3],
    format: crate::color_format::Format,
) -> Result<()> {
    let text = format.describe(rgb);
    let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    publish(owner, 13, units.len() * 2, |bytes| {
        // CF_UNICODETEXT
        for (output, unit) in bytes.chunks_exact_mut(2).zip(units) {
            output.copy_from_slice(&unit.to_le_bytes());
        }
        Ok(())
    })
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "clipboard_tests.rs"]
mod tests;
