//! Smoke/test oracle. Compare both public representations against an independent
//! pixel map, not against each other: both encodings could be stale together.
use crate::desktop::{clipboard_dib, image::Image};
use windows::core::{w, Error, Result};
use windows::Win32::Foundation::{E_FAIL, E_OUTOFMEMORY, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) enum Sample {
    A,
    B,
}
impl Sample {
    fn pixel(self, x: usize, y: usize) -> [u8; 4] {
        match self {
            Self::A => [x as u8 * 3, y as u8 * 2, 197, 255],
            Self::B if (10..=30).contains(&x) && (10..=30).contains(&y) => [64, 64, 64, 255],
            Self::B => [31, 77, 95, 255],
        }
    }
    pub(in crate::desktop) fn image(self) -> Result<Image> {
        let data: Vec<_> = (0..4096).flat_map(|i| self.pixel(i % 64, i / 64)).collect();
        let lease =
            crate::pixels::reserve(data.capacity()).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
        Ok(Image {
            width: 64,
            height: 64,
            pixels: crate::pixels::Pixels::from_reserved(data, lease),
        })
    }
    pub(in crate::desktop) fn verify(self, im: &Image) -> Result<()> {
        if (im.width, im.height, im.pixels.len()) != (64, 64, 16384) {
            return Err(Error::new(E_FAIL, "Unexpected fixture dimensions"));
        }
        for (i, p) in im.pixels.chunks_exact(4).enumerate() {
            if p != self.pixel(i % 64, i / 64) {
                return Err(Error::new(
                    E_FAIL,
                    format!("Wrong {self:?} fixture pixel at ({}, {})", i % 64, i / 64),
                ));
            }
        }
        Ok(())
    }
}
pub(in crate::desktop) fn pair(expected: Sample, png: &[u8], dib: &[u8]) -> Result<()> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(Error::new(E_FAIL, "Missing PNG signature"));
    }
    expected
        .verify(&Image::from_encoded(png)?)
        .map_err(|e| Error::new(E_FAIL, format!("PNG: {e}")))?;
    if !dib.starts_with(&124u32.to_le_bytes()) {
        return Err(Error::new(E_FAIL, "Missing DIBV5 header"));
    }
    expected
        .verify(&clipboard_dib::decode_with_cancel(dib, || false)?)
        .map_err(|e| Error::new(E_FAIL, format!("DIBV5: {e}")))
}
/// Caller owns an open, verified private station clipboard. The offline
/// oracle never calls this function or registers a system format.
pub(in crate::desktop) unsafe fn verify_locked(expected: Sample) -> Result<()> {
    let png = RegisterClipboardFormatW(w!("PNG"));
    if png == 0 {
        return Err(Error::from_win32());
    }
    pair(expected, &read_locked(png)?, &read_locked(17)?)
}
pub(in crate::desktop) unsafe fn read_locked(format: u32) -> Result<Vec<u8>> {
    let handle = HGLOBAL(GetClipboardData(format)?.0);
    let len = GlobalSize(handle);
    if !(1..=1024 * 1024).contains(&len) {
        return Err(Error::new(E_FAIL, "Invalid fixture allocation"));
    }
    let mut data = vec![0; len];
    let ptr = GlobalLock(handle).cast::<u8>();
    if ptr.is_null() {
        return Err(Error::from_win32());
    }
    data.copy_from_slice(std::slice::from_raw_parts(ptr, len));
    let _ = GlobalUnlock(handle);
    Ok(data)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{export, Apartment};
    #[test]
    fn equal_size_snapshots_reject_stale_png_or_dibv5_independently() {
        let _apt = Apartment::new().unwrap();
        let encode = |s: Sample| {
            export::clipboard_payload(&s.image().unwrap(), &Default::default()).unwrap()
        };
        let a = encode(Sample::A);
        let b = encode(Sample::B);
        pair(Sample::A, &a.png, &a.dibv5).unwrap();
        pair(Sample::B, &b.png, &b.dibv5).unwrap();
        for (png, dib, failed) in [
            (&a.png, &b.dibv5, "PNG:"),
            (&b.png, &a.dibv5, "DIBV5:"),
            (&a.png, &a.dibv5, "PNG:"),
        ] {
            assert!(pair(Sample::B, png, dib)
                .unwrap_err()
                .message()
                .starts_with(failed));
        }
        let mut changed = b.dibv5.to_vec();
        *changed.last_mut().unwrap() ^= 127;
        assert!(pair(Sample::B, &b.png, &changed).is_err());
    }
}
