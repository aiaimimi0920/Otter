//! WIC decodes each GIF rectangle; the logical screen, frame control and disposal remain ours.
use crate::{
    anim_composite::{over, present},
    anim_encoded::Encoded,
    anim_gif_index::Index,
    anim_sequence::{check_cancel, frame_bytes, invalid, Decoder, Frame, RasterBudget},
};
use otter_core::{byte_budget::Lease, pixels::Pixels};
use std::io;
use windows::Win32::{Graphics::Imaging::*, System::Com::*};

struct Apartment(bool);
impl Apartment {
    fn enter() -> io::Result<Self> {
        unsafe {
            let result = CoInitializeEx(None, COINIT_MULTITHREADED);
            if result == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
                // open_job already owns an STA; do not uninitialize somebody else's apartment.
                return Ok(Self(false));
            }
            result.ok().map_err(io::Error::other)?;
        }
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

pub(crate) struct Gif<'a> {
    factory: IWICImagingFactory,
    _apartment: Apartment,
    input: &'a Encoded,
    canvas: Pixels,
    budget: &'a RasterBudget,
    size: [u32; 2],
    source: &'a Index,
    index: usize,
    background: [u8; 4],
    row: Vec<u8>,
    encoded: Vec<u8>,
    _scratch: (Lease, Lease),
}

impl<'a> Gif<'a> {
    pub fn new(
        input: &'a Encoded,
        source: &'a Index,
        budget: &'a RasterBudget,
    ) -> io::Result<Self> {
        let size = source.size;
        let bytes = frame_bytes(size)?;
        let row_len = size[0] as usize * 4;
        // WIC only sees one rectangle; account for its encoded input and conversion surfaces.
        let work = (row_len + bytes * 2 + (512 << 10))
            .checked_add(source.frame_capacity)
            .ok_or_else(|| invalid("GIF encoded frame exceeds admission"))?;
        let scratch = budget.scratch(work)?;
        let background = source.background;
        let canvas = budget.raster(bytes, |out| {
            for dst in out.chunks_exact_mut(4) {
                dst.copy_from_slice(&background);
            }
            Ok(())
        })?;
        let apartment = Apartment::enter()?;
        let factory = unsafe {
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(io::Error::other)?
        };
        Ok(Self {
            factory,
            _apartment: apartment,
            input,
            canvas,
            budget,
            size,
            source,
            index: 0,
            background,
            row: vec![0; row_len],
            encoded: Vec::with_capacity(source.frame_capacity),
            _scratch: scratch,
        })
    }
}

unsafe fn wic(factory: &IWICImagingFactory, bytes: &[u8]) -> io::Result<IWICBitmapFrameDecode> {
    let stream = factory.CreateStream().map_err(io::Error::other)?;
    stream
        .InitializeFromMemory(bytes)
        .map_err(io::Error::other)?;
    let codec: IWICBitmapDecoder =
        CoCreateInstance(&CLSID_WICGifDecoder, None, CLSCTX_INPROC_SERVER)
            .map_err(io::Error::other)?;
    codec
        .Initialize(&stream, WICDecodeMetadataCacheOnDemand)
        .map_err(io::Error::other)?;
    codec.GetFrame(0).map_err(io::Error::other)
}

impl Decoder for Gif<'_> {
    fn size(&self) -> [u32; 2] {
        self.size
    }
    fn count(&self) -> usize {
        self.source.frames.len()
    }
    fn canvas(&self) -> &Pixels {
        &self.canvas
    }
    fn restore(&mut self, index: usize, canvas: &Pixels) {
        self.canvas.as_mut_unique().unwrap().copy_from_slice(canvas);
        self.index = index;
    }
    fn next(&mut self, keep: bool, stop: &dyn Fn() -> bool) -> io::Result<Option<Frame>> {
        check_cancel(stop)?;
        #[cfg(test)]
        crate::anim_frame_store::trace(self.index);
        let entry = &self.source.frames[self.index];
        let (frame, area) = (entry.control, entry.area);
        self.source
            .read_frame(self.input, self.index, &mut self.encoded, stop)?;
        let source = unsafe {
            let decoded = wic(&self.factory, &self.encoded)?;
            let (mut width, mut height) = (0, 0);
            decoded
                .GetSize(&mut width, &mut height)
                .map_err(io::Error::other)?;
            if [width, height] != area.size {
                return Err(invalid("WIC GIF raster differs from frame rectangle"));
            }
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &decoded)
                .map_err(io::Error::other)?
        };
        let row = &mut self.row[..area.size[0] as usize * 4];
        let pixels = present(
            self.budget,
            &mut self.canvas,
            keep,
            frame.dispose == 3,
            &mut |mut out| {
                for y in 0..area.size[1] as usize {
                    check_cancel(stop)?;
                    let rect = WICRect {
                        X: 0,
                        Y: y as i32,
                        Width: area.size[0] as i32,
                        Height: 1,
                    };
                    unsafe {
                        source
                            .CopyPixels(&rect, row.len() as u32, row)
                            .map_err(io::Error::other)?;
                    }
                    if let Some(out) = out.as_deref_mut() {
                        for (dst, src) in out[area.row(y)]
                            .chunks_exact_mut(4)
                            .zip(row.chunks_exact(4))
                        {
                            over(dst, src);
                        }
                    }
                }
                Ok(())
            },
        )?;
        if frame.dispose == 2 {
            let color = if frame.transparent.is_some() {
                [0; 4]
            } else {
                self.background
            };
            area.fill(self.canvas.as_mut_unique().unwrap(), color);
        }
        self.index += 1;
        Ok(pixels.map(|pixels| Frame {
            pixels,
            delay_ms: frame.delay,
        }))
    }
}
