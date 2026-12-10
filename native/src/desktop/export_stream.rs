//! Budgeted PNG stream encoding and bounded stream transfer.
use super::*;
pub(super) fn encode_bitmap(
    wic: &IWICImagingFactory,
    bitmap: &IWICBitmap,
) -> Result<(IStream, u64)> {
    unsafe {
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(|| Error::new(E_FAIL, "PNG frame missing"))?;
        frame.Initialize(None)?;
        let (mut width, mut height) = (0, 0);
        bitmap.GetSize(&mut width, &mut height)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(bitmap, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        if stat.cbSize == 0 || stat.cbSize > 257 * 1024 * 1024 {
            return Err(Error::new(E_FAIL, "PNG output exceeds export budget"));
        }
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        Ok((stream, stat.cbSize))
    }
}

pub(super) fn stream_pixels(stream: IStream, size: u64) -> Result<crate::pixels::Pixels> {
    let size = usize::try_from(size).map_err(|_| Error::new(E_FAIL, "PNG size overflow"))?;
    let mut lease = crate::pixels::reserve(size).ok_or_else(|| {
        Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "PNG clipboard budget exhausted",
        )
    })?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| {
        Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "Cannot allocate PNG clipboard buffer",
        )
    })?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(Error::new(
            windows::Win32::Foundation::E_OUTOFMEMORY,
            "PNG capacity exceeds budget",
        ));
    }
    copy_stream(&stream, size as u64, &mut bytes).map_err(|error| Error::new(E_FAIL, error))?;
    Ok(crate::pixels::Pixels::from_reserved(bytes, lease))
}

pub(super) fn copy_stream(
    stream: &IStream,
    mut remaining: u64,
    output: &mut impl Write,
) -> std::result::Result<(), String> {
    // Retain only a fixed write buffer, without recopying the entire PNG; encoders/composition bitmaps are already released.
    let mut buffer = [0u8; 64 * 1024];
    while remaining != 0 {
        let requested = remaining.min(buffer.len() as u64) as u32;
        let mut read = 0;
        unsafe {
            stream
                .Read(buffer.as_mut_ptr().cast(), requested, Some(&mut read))
                .ok()
        }
        .map_err(|error| error.to_string())?;
        if read == 0 || read > requested {
            return Err("Incomplete PNG stream".into());
        }
        output
            .write_all(&buffer[..read as usize])
            .map_err(|error| error.to_string())?;
        remaining -= u64::from(read);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn encode_stream(image: &Image, editor: &Editor) -> Result<(IStream, u64)> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = compose(image, editor, &wic)?;
        encode_bitmap(&wic, &bitmap.bitmap)
    }
}

#[cfg(test)]
pub(super) fn encode(image: &Image, editor: &Editor) -> Result<Vec<u8>> {
    let (stream, size) = encode_stream(image, editor)?;
    let mut bytes = Vec::new();
    copy_stream(&stream, size, &mut bytes).map_err(|error| Error::new(E_FAIL, error))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_stream_copy_does_not_read_or_write() {
        let _apartment = Apartment::new().unwrap();
        let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true).unwrap() };
        let mut bytes = vec![1, 2, 3];
        copy_stream(&stream, 0, &mut bytes).unwrap();
        assert_eq!(bytes, [1, 2, 3]);
    }
    #[test]
    fn short_stream_is_rejected_without_fabricated_bytes() {
        let _apartment = Apartment::new().unwrap();
        let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true).unwrap() };
        let mut bytes = Vec::new();
        assert_eq!(
            copy_stream(&stream, 1, &mut bytes).unwrap_err(),
            "Incomplete PNG stream"
        );
        assert!(bytes.is_empty());
    }
}
