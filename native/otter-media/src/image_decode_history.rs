//! Old history.json may contain original-image fallbacks; bound containers/declared dimensions before WIC scales to 240.
use super::*;

pub const MAX_BYTES: usize = 24 * 1024 * 1024;
pub const EDGE: u32 = 240;

pub fn size(width: u32, height: u32) -> Option<(u32, u32)> {
    scaled_size(width, height, EDGE)
}

pub fn scaled_size(width: u32, height: u32, edge: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let longest = width.max(height).max(edge) as u64;
    let scale =
        |value: u32| ((u64::from(value) * u64::from(edge) + longest / 2) / longest).max(1) as u32;
    Some((scale(width), scale(height)))
}

impl Image {
    pub fn from_capture_history(bytes: &[u8], declared_png: bool) -> Result<(Self, bool)> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(Error::new(
                E_INVALIDARG,
                "History image exceeds input budget",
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
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            crate::viewport::checked_image_bytes(width, height).ok_or_else(|| {
                Error::new(E_INVALIDARG, "History source dimensions exceed policy")
            })?;
            let (w, h) = size(width, height)
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid history dimensions"))?;
            let unscaled = (w, h) == (width, height);
            let source = if unscaled {
                frame.cast::<IWICBitmapSource>()?
            } else {
                let scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
                scaler.cast()?
            };
            let image = Self::decode_source(
                &factory,
                &source,
                super::SizePolicy::Any,
                (EDGE.pow(2) * 4) as usize,
                &crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
            )?;
            let reusable_png = unscaled
                && declared_png
                && decoder
                    .GetContainerFormat()
                    .is_ok_and(|format| format == GUID_ContainerFormatPng)
                && decoder.GetFrameCount().is_ok_and(|count| count == 1);
            Ok((image, reusable_png))
        }
    }
}
