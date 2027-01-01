//! Strict PNG decoding for traditional delivery; reuse the WIC pixel owner without changing Relay's JPEG contract.
use super::*;

pub const MAX_PNG: usize = 4 * 1024 * 1024;
pub const MAX_PIXELS: u64 = 16_777_216;

impl Image {
    pub fn from_projection_png(
        bytes: &[u8],
        width: u32,
        height: u32,
        stopped: &impl Fn() -> bool,
    ) -> Result<Self> {
        if bytes.len() > MAX_PNG
            || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || u64::from(width) * u64::from(height) > MAX_PIXELS
            || stopped()
        {
            return Err(Error::new(
                E_INVALIDARG,
                "Invalid projection PNG representation",
            ));
        }
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = factory.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            if decoder.GetContainerFormat()? != GUID_ContainerFormatPng
                || decoder.GetFrameCount()? != 1
            {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Projection container is not a single PNG",
                ));
            }
            Self::decode_source(
                &factory,
                &decoder.GetFrame(0)?.cast()?,
                super::SizePolicy::Exact(width, height),
                64 * 1024 * 1024,
                stopped,
            )
        }
    }
}
