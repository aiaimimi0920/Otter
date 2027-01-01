//! Thread-local software Direct2D DC render target and RGB-to-COLORREF helper shared across panels.
use std::cell::RefCell;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub const fn gdi_rgb(hex: u32) -> COLORREF {
    COLORREF(((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff))
}

struct CachedD2D {
    target: ID2D1DCRenderTarget,
}

thread_local! {
    static D2D_PAINTER: RefCell<Option<CachedD2D>> = const { RefCell::new(None) };
}

pub unsafe fn with_d2d(f: impl FnOnce(&ID2D1DCRenderTarget)) -> bool {
    D2D_PAINTER.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            let Ok(factory) =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            else {
                return false;
            };
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let Ok(target) = factory.CreateDCRenderTarget(&props) else {
                return false;
            };
            *guard = Some(CachedD2D { target });
        }
        if let Some(d2d) = guard.as_ref() {
            f(&d2d.target);
            true
        } else {
            false
        }
    })
}
