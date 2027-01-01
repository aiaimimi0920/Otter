//! Draw native GDI surfaces offscreen before a single commit; the using window owner holds the thread-cached session.
use windows::core::{Error, Result};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::UI::Controls::{
    BeginBufferedPaint, BufferedPaintInit, BufferedPaintUnInit, EndBufferedPaint,
    BPBF_COMPATIBLEBITMAP,
};

pub struct Session;
impl Session {
    pub fn new() -> Result<Self> {
        unsafe { BufferedPaintInit()? };
        Ok(Self)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = unsafe { BufferedPaintUnInit() } {
            eprintln!("native-buffer-cleanup: {error}");
        }
    }
}

pub struct Frame {
    handle: isize,
    pub dc: HDC,
}
impl Frame {
    // rect comes from BeginPaint already constrained by the window pixel budget; do not cache a full-screen bitmap per node.
    pub unsafe fn begin(target: HDC, rect: &RECT) -> Result<Option<Self>> {
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return Ok(None);
        }
        let mut dc = HDC::default();
        let handle = BeginBufferedPaint(target, rect, BPBF_COMPATIBLEBITMAP, None, &mut dc);
        if handle == 0 {
            return Err(Error::from_win32());
        }
        Ok(Some(Self { handle, dc }))
    }
    pub unsafe fn commit(mut self) -> Result<()> {
        let handle = std::mem::replace(&mut self.handle, 0);
        EndBufferedPaint(handle, true)
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        if self.handle != 0 {
            // Discard incomplete frames on panic/drawing failure; never publish a partially cleared overlay to the desktop.
            if let Err(error) = unsafe { EndBufferedPaint(self.handle, false) } {
                eprintln!("native-buffer-discard: {error}");
            }
        }
    }
}

#[cfg(test)]
#[path = "buffered_paint_tests.rs"]
mod tests;
