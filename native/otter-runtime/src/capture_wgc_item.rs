//! Single-item BGRA/FP16 snapshot and its bounded two-slot GPU lifetime.
use super::*;
pub(super) fn capture_item<T>(
    item: &GraphicsCaptureItem,
    size: SizeInt32,
    region: Option<capture_readback::Region>,
    format: Format,
    cancel: &AtomicBool,
    consume: impl FnOnce(&ID3D11DeviceContext, &ID3D11Texture2D) -> Result<T, capture_readback::Error>,
) -> Result<T, Error> {
    check(cancel)?;
    validate_region(size, region)?;
    let _pool_budget = crate::pixels::reserve(pool_bytes(size, format)?).ok_or(Error::Budget)?;
    check(cancel)?;
    let (device, context, winrt) = device().map_err(Error::Api)?;
    let mut resources = lifetime::Resources::default();
    let pixel_format = match format {
        Format::Fp16 => DirectXPixelFormat::R16G16B16A16Float,
        Format::Bgra8 => DirectXPixelFormat::B8G8R8A8UIntNormalized,
    };
    resources.pool =
        Some(factory::pool(&winrt, pixel_format, POOL_FRAMES, size).map_err(Error::Api)?);
    let pool = resources.pool.as_ref().unwrap();
    resources.session = Some(pool.CreateCaptureSession(item).map_err(Error::Api)?);
    let session = resources.session.as_ref().unwrap();
    session
        .SetIsCursorCaptureEnabled(false)
        .map_err(Error::Api)?;
    check(cancel)?;
    session.StartCapture().map_err(Error::Api)?;
    let frame = lifetime::Frame(wait(cancel, Duration::from_secs(1), || {
        pending(pool.TryGetNextFrame())
    })?);
    check(cancel)?;
    if !same_size(size, frame.0.ContentSize().map_err(Error::Api)?) {
        return Err(Error::Resized);
    }
    let surface = frame.0.Surface().map_err(Error::Api)?;
    let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(Error::Api)?;
    let texture: ID3D11Texture2D = unsafe { access.GetInterface().map_err(Error::Api)? };
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        texture.GetDesc(&mut desc);
    }
    if desc.Width != size.Width as u32 || desc.Height != size.Height as u32 {
        return Err(Error::Resized);
    }
    // Create independent contexts per call without publishing to other threads; frame guards retain pool frames throughout copy/mapping.
    let output = consume(&context, &texture).map_err(Error::Readback)?;
    check(cancel)?;
    drop(texture);
    drop(access);
    drop(surface);
    drop(frame);
    drop(resources);
    drop(winrt);
    drop(context);
    drop(device);
    Ok(output)
}
/// Window-specific WGC acquisition: tolerates `ContentSize != item.Size()` (DWM extended frame vs
/// `GetWindowRect`), suppresses the Win11 yellow capture border best-effort, and passes the actual
/// `ContentSize` alongside the texture so callers can crop invisible Win32 resize borders.
pub(super) fn capture_window_item<T>(
    item: &GraphicsCaptureItem,
    size: SizeInt32,
    format: Format,
    cancel: &AtomicBool,
    consume: impl FnOnce(
        &ID3D11DeviceContext,
        &ID3D11Texture2D,
        SizeInt32,
    ) -> Result<T, capture_readback::Error>,
) -> Result<T, Error> {
    check(cancel)?;
    let _pool_budget = crate::pixels::reserve(pool_bytes(size, format)?).ok_or(Error::Budget)?;
    check(cancel)?;
    let (device, context, winrt) = device().map_err(Error::Api)?;
    let mut resources = lifetime::Resources::default();
    let pixel_format = match format {
        Format::Fp16 => DirectXPixelFormat::R16G16B16A16Float,
        Format::Bgra8 => DirectXPixelFormat::B8G8R8A8UIntNormalized,
    };
    resources.pool =
        Some(factory::pool(&winrt, pixel_format, POOL_FRAMES, size).map_err(Error::Api)?);
    let pool = resources.pool.as_ref().unwrap();
    resources.session = Some(pool.CreateCaptureSession(item).map_err(Error::Api)?);
    let session = resources.session.as_ref().unwrap();
    let _ = session.SetIsBorderRequired(false);
    session
        .SetIsCursorCaptureEnabled(false)
        .map_err(Error::Api)?;
    check(cancel)?;
    session.StartCapture().map_err(Error::Api)?;
    let frame = lifetime::Frame(wait(cancel, Duration::from_secs(1), || {
        pending(pool.TryGetNextFrame())
    })?);
    check(cancel)?;
    let content = frame.0.ContentSize().map_err(Error::Api)?;
    let surface = frame.0.Surface().map_err(Error::Api)?;
    let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(Error::Api)?;
    let texture: ID3D11Texture2D = unsafe { access.GetInterface().map_err(Error::Api)? };
    let output = consume(&context, &texture, content).map_err(Error::Readback)?;
    check(cancel)?;
    drop(texture);
    drop(access);
    drop(surface);
    drop(frame);
    drop(resources);
    drop(winrt);
    drop(context);
    drop(device);
    Ok(output)
}
pub(super) fn device() -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext, IDirect3DDevice)>
{
    unsafe {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.ok_or_else(windows::core::Error::empty)?;
        let context = context.ok_or_else(windows::core::Error::empty)?;
        let multithread: ID3D11Multithread = context.cast()?;
        // The return value is previous state, not success; always enable protection on this independent device.
        let _ = multithread.SetMultithreadProtected(true);
        let dxgi: IDXGIDevice = device.cast()?;
        let winrt = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        Ok((device, context, winrt))
    }
}
pub(super) fn pool_bytes(size: SizeInt32, format: Format) -> Result<usize, Error> {
    if size.Width <= 0 || size.Height <= 0 {
        return Err(Error::Dimensions);
    }
    crate::viewport::checked_image_bytes(size.Width as u32, size.Height as u32)
        .and_then(|bgra| (bgra / 4).checked_mul(format.pixel_bytes() * POOL_FRAMES as usize))
        .ok_or(Error::Dimensions)
}
pub(super) fn validate_region(
    size: SizeInt32,
    region: Option<capture_readback::Region>,
) -> Result<(), Error> {
    if size.Width <= 0 || size.Height <= 0 {
        return Err(Error::Dimensions);
    }
    if let Some(region) = region {
        if region.width == 0
            || region.height == 0
            || region
                .left
                .checked_add(region.width)
                .is_none_or(|right| right > size.Width as u32)
            || region
                .top
                .checked_add(region.height)
                .is_none_or(|bottom| bottom > size.Height as u32)
        {
            return Err(Error::Dimensions);
        }
    }
    Ok(())
}
