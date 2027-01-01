//! Low-level Win32 clipboard staging, memory-budgeted HGLOBAL allocation, and guarded transfer.
use crate::image_decode_core::Image;
use crate::win_prelude::foundation::*;
use windows::core::{Error, Result};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

pub struct Clipboard;
impl Clipboard {
    pub unsafe fn close(self) -> Result<()> {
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

pub struct Memory(pub HGLOBAL);
impl Drop for Memory {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}

pub struct Locked(pub HGLOBAL);
impl Drop for Locked {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.0);
        }
    }
}

pub struct Prepared {
    // Field order releases undelivered HGLOBALs before returning the budget.
    pub memory: Option<Memory>,
    _lease: crate::byte_budget::Lease,
}
impl Prepared {
    pub unsafe fn transfer(mut self, format: u32) -> Result<()> {
        SetClipboardData(format, Some(HANDLE(self.memory.as_ref().unwrap().0 .0)))?;
        std::mem::forget(self.memory.take().unwrap());
        Ok(())
    }
}

pub fn dib_size(image: &Image, rect: RECT) -> Result<usize> {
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

pub fn encode_dib(image: &Image, rect: RECT, bytes: &mut [u8]) -> Result<()> {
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

pub unsafe fn prepare(size: usize, fill: impl FnOnce(&mut [u8]) -> Result<()>) -> Result<Prepared> {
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

pub unsafe fn publish(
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

pub unsafe fn publish_prepared_guarded(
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

pub fn transfer_guarded(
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

/// Snapshot a borrowed HGLOBAL under an existing clipboard guard, charged to the pixel budget.
pub unsafe fn copy_hglobal(format: u32, max_bytes: usize) -> Option<crate::pixels::Pixels> {
    let g = HGLOBAL(GetClipboardData(format).ok()?.0);
    let size = GlobalSize(g);
    if size == 0 || size > max_bytes {
        return None;
    }
    let mut lease = crate::pixels::reserve(size)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size).ok()?;
    if !lease.grow_to(out.capacity()) {
        return None;
    }
    let ptr = GlobalLock(g);
    if ptr.is_null() {
        return None;
    }
    let _lock = Locked(g);
    out.extend_from_slice(std::slice::from_raw_parts(ptr.cast::<u8>(), size));
    Some(crate::pixels::Pixels::from_reserved(out, lease))
}
