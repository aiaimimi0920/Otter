//! One-shot SDR readback: retain only the selected, tightly packed, opaque BGRA pixels.
use super::*;
use crate::{capture_color::SdrFrame, pixels::Pixels};

pub unsafe fn region(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    area: Region,
    cancel: &AtomicBool,
) -> Result<SdrFrame, Error> {
    read(context, source, area, cancel, false)
}
/// HWND frames may have transparent pixels carrying unrelated RGB. Never
/// turn those bytes into visible content when flattening for a recording.
pub unsafe fn window(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    area: Region,
    cancel: &AtomicBool,
) -> Result<SdrFrame, Error> {
    read(context, source, area, cancel, true)
}
/// Read a captured HWND texture preserving premultiplied BGRA8 alpha (clamping RGB <= alpha)
/// so clean transparent rounded window captures keep transparent corners intact.
pub unsafe fn window_pbgra(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    area: Region,
    cancel: &AtomicBool,
) -> Result<SdrFrame, Error> {
    read_mapped(
        context,
        source,
        Some(area),
        Format::Bgra8,
        cancel,
        crate::pixels::reserve,
        |data, width, height, stride| {
            copy_pbgra(data, width, height, stride, cancel, crate::pixels::reserve)
        },
    )
}
unsafe fn read(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    area: Region,
    cancel: &AtomicBool,
    window: bool,
) -> Result<SdrFrame, Error> {
    read_mapped(
        context,
        source,
        Some(area),
        Format::Bgra8,
        cancel,
        crate::pixels::reserve,
        |data, width, height, stride| {
            copy(
                data,
                width,
                height,
                stride,
                cancel,
                window,
                crate::pixels::reserve,
            )
        },
    )
}

fn copy(
    data: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    cancel: &AtomicBool,
    window: bool,
    reserve: impl FnOnce(usize) -> Option<crate::byte_budget::Lease>,
) -> Result<SdrFrame, Error> {
    check(cancel)?;
    // read_mapped already established a non-empty crop, stride and mapped length.
    let row_bytes = width as usize * 4;
    let length = row_bytes * height as usize;
    let mut lease = reserve(length).ok_or(Error::Budget)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| Error::Budget)?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(Error::Budget);
    }
    // Single-pass opaque alpha force (`| 0xff00_0000` in little-endian BGRA): avoids copying 33 MB and then
    // re-dirtying every cache line in a second strided `step_by(4)` pass.
    for row in data.chunks_exact(stride).take(height as usize) {
        check(cancel)?;
        for px in row[..row_bytes].chunks_exact(4) {
            if window && px[3] != 255 {
                bytes.extend_from_slice(&[0, 0, 0, 255]);
            } else {
                bytes.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
    }
    check(cancel)?;
    Ok(SdrFrame {
        width,
        height,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

fn copy_pbgra(
    data: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    cancel: &AtomicBool,
    reserve: impl FnOnce(usize) -> Option<crate::byte_budget::Lease>,
) -> Result<SdrFrame, Error> {
    check(cancel)?;
    let row_bytes = width as usize * 4;
    let length = row_bytes * height as usize;
    let mut lease = reserve(length).ok_or(Error::Budget)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| Error::Budget)?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(Error::Budget);
    }
    let mut any_alpha = false;
    let mut any_rgb = false;
    for row in data.chunks_exact(stride).take(height as usize) {
        check(cancel)?;
        for px in row[..row_bytes].chunks_exact(4) {
            if px[3] != 0 {
                any_alpha = true;
            }
            if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                any_rgb = true;
            }
        }
    }
    let opaque_fallback = !any_alpha && any_rgb;
    for row in data.chunks_exact(stride).take(height as usize) {
        check(cancel)?;
        for px in row[..row_bytes].chunks_exact(4) {
            if opaque_fallback {
                bytes.extend_from_slice(&[px[0], px[1], px[2], 255]);
            } else {
                let a = px[3];
                if a == 0 {
                    bytes.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    bytes.extend_from_slice(&[px[0].min(a), px[1].min(a), px[2].min(a), a]);
                }
            }
        }
    }
    check(cancel)?;
    Ok(SdrFrame {
        width,
        height,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_rows_preserve_sdr_color_and_normalize_alpha_without_retaining_padding() {
        let budget = crate::byte_budget::Budget::new(8);
        let data = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 128, 9, 9, 9, 9];
        let cancel = AtomicBool::new(false);
        let output = copy(&data, 1, 2, 8, &cancel, false, |n| budget.reserve(n)).unwrap();
        assert_eq!((output.width, output.height), (1, 2));
        assert_eq!(&*output.pixels, &[1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(budget.used(), 8);
        drop(output);
        assert!(matches!(
            copy(&data, 1, 2, 8, &cancel, false, |n| {
                cancel.store(true, Ordering::Release);
                budget.reserve(n)
            }),
            Err(Error::Cancelled)
        ));
        assert_eq!(budget.used(), 0);
    }
    #[test]
    fn window_recording_never_exposes_rgb_hidden_by_alpha() {
        let out = copy(
            &[1, 2, 3, 0, 4, 5, 6, 128, 7, 8, 9, 255],
            3,
            1,
            12,
            &AtomicBool::new(false),
            true,
            crate::pixels::reserve,
        )
        .unwrap();
        assert_eq!(&*out.pixels, &[0, 0, 0, 255, 0, 0, 0, 255, 7, 8, 9, 255]);
    }
}
