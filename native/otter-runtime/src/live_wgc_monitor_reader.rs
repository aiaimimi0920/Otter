//! Prepared (not started) WGC binding. Only this object's pool can supply its
//! frames. There is deliberately no StartCapture, publisher or pixel getter.
use super::{
    observer::Observation,
    route::{self, Route},
    BeforeChoice, Choice, Confirmed, Error, Output, Tile,
};
use crate::{
    capture_wgc::{self, lifetime},
    live_texture::{self, Texture},
};
use std::{
    marker::PhantomData,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{IInspectable, Interface},
    Foundation::TypedEventHandler,
    Graphics::{Capture::GraphicsCaptureItem, DirectX::DirectXPixelFormat},
    Win32::{
        Foundation::HWND,
        Graphics::{Direct3D11::*, Gdi::HMONITOR},
        System::WinRT::{
            Direct3D11::IDirect3DDxgiInterfaceAccess,
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
};

/// Attach to the caller's own top-level picker before displaying choices.
/// The returned observation must outlive the binding, on the HWND thread.
pub struct Picker(BeforeChoice);
impl Picker {
    pub fn begin(hwnd: HWND) -> Option<(Observation, Self)> {
        let (owner, start) = Observation::attach(hwnd)?;
        Some((owner, Self(start)))
    }
    pub fn select(self, monitor: HMONITOR) -> Option<Selected> {
        let route = route::resolve(monitor)?;
        Some(Selected(
            self.0.choose(Some(route.output.clone()))?,
            monitor.0 as usize,
            route,
        ))
    }
}
pub struct Selected(Choice, usize, Route);
impl Selected {
    pub fn confirm(self) -> Option<Binding> {
        let Self(choice, handle, route) = self;
        let observed = route::resolve(HMONITOR(handle as *mut _))?;
        if route != observed {
            return None;
        }
        Some(Binding {
            gate: choice.confirm(Some(&observed.output))?,
            handle,
            route,
        })
    }
}
pub struct Binding {
    gate: Confirmed,
    handle: usize,
    route: Route,
}
impl Binding {
    /// Prepare a session on its own MTA without starting capture. No API is
    /// exposed for extracting pixels until notification ordering is proven.
    pub fn prepare(self) -> Result<Reader, Error> {
        Reader::prepare(self)
    }
    fn observe(handle: usize, expected: &Route) -> Option<Output> {
        route::resolve(HMONITOR(handle as *mut _))
            .filter(|r| r == expected)
            .map(|r| r.output)
    }
    // Same bracket surrounds construction of the item AND the private pool/session.
    fn establish<T>(
        gate: &Confirmed,
        mut observe: impl FnMut() -> Option<Output>,
        build: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let result = super::super::super::snapshot_checked(
            &mut || observe().as_ref() == Some(&gate.output) && gate.valid.load(Ordering::Acquire),
            build,
        );
        if result.is_err() {
            gate.valid.store(false, Ordering::Release)
        }
        result
    }
}
struct Item {
    item: GraphicsCaptureItem,
    closed: i64,
}
impl Drop for Item {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed);
    }
}
pub struct Reader {
    binding: Binding,
    resources: lifetime::Resources,
    _item: Item,
    context: ID3D11DeviceContext,
    _budget: crate::byte_budget::Lease,
    _apt: lifetime::Apartment,
    _thread: PhantomData<Rc<()>>,
}
impl Reader {
    fn prepare(binding: Binding) -> Result<Self, Error> {
        let apt = lifetime::Apartment::new()?;
        let (resources, item, context, budget) = Binding::establish(
            &binding.gate,
            || Binding::observe(binding.handle, &binding.route),
            || {
                let interop =
                    windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
                let item: GraphicsCaptureItem =
                    unsafe { interop.CreateForMonitor(HMONITOR(binding.handle as *mut _))? };
                let flag = binding.gate.valid.clone();
                let closed = item.Closed(
                    &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                        flag.store(false, Ordering::Release);
                        Ok(())
                    }),
                )?;
                let item = Item { item, closed };
                let size = item.item.Size()?;
                let r = binding.route.output.bounds;
                if size.Width != r.right - r.left || size.Height != r.bottom - r.top {
                    return Err(Error::TargetChanged);
                }
                let budget = crate::pixels::reserve(super::super::super::pool_bytes(size)?)
                    .ok_or(Error::Budget)?;
                let (_, context, device) = capture_wgc::device()?;
                let mut resources = lifetime::Resources::default();
                resources.pool = Some(capture_wgc::factory::pool(
                    &device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    size,
                )?);
                resources.session = Some(
                    resources
                        .pool
                        .as_ref()
                        .unwrap()
                        .CreateCaptureSession(&item.item)?,
                );
                Ok((resources, item, context, budget))
            },
        )?;
        Ok(Self {
            binding,
            resources,
            _item: item,
            context,
            _budget: budget,
            _apt: apt,
            _thread: PhantomData,
        })
    }
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<Tile<Texture>>, Error> {
        let result = (|| {
            if !self.binding.gate.valid.load(Ordering::Acquire) || cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let Some(frame) =
                capture_wgc::pending(self.resources.pool.as_ref().unwrap().TryGetNextFrame())?
                    .map(lifetime::Frame)
            else {
                return Ok(None);
            };
            let access: IDirect3DDxgiInterfaceAccess = frame.0.Surface()?.cast()?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            let size = frame.0.ContentSize()?;
            let (handle, route) = (self.binding.handle, &self.binding.route);
            // SAFETY: private pool/context on its owning apartment; the Frame
            // guard keeps this WGC texture alive through the independent copy.
            unsafe {
                copy(
                    &mut self.binding.gate,
                    frame.0.SystemRelativeTime().ok().map(|t| t.Duration),
                    [size.Width, size.Height],
                    &self.context,
                    &texture,
                    cancel,
                    || Binding::observe(handle, route),
                )
            }
            .map(Some)
        })();
        if result.is_err() {
            self.binding.gate.valid.store(false, Ordering::Release)
        }
        result
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        self.binding.gate.valid.store(false, Ordering::Release);
    }
}
// This adapter is private: a texture supplied by an unrelated capture pool
// must never be able to acquire the selected item's provenance.
pub(super) unsafe fn copy(
    gate: &mut Confirmed,
    time: Option<i64>,
    content: [i32; 2],
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    cancel: &AtomicBool,
    mut observe: impl FnMut() -> Option<Output>,
) -> Result<Tile<Texture>, Error> {
    let bounds = gate.output.bounds;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    texture.GetDesc(&mut desc);
    gate.copy(
        time,
        || {
            if cancel.load(Ordering::Acquire)
                || content != [bounds.right - bounds.left, bounds.bottom - bounds.top]
                || content != [desc.Width as i32, desc.Height as i32]
            {
                return None;
            }
            observe()
        },
        || live_texture::snapshot(context, texture, cancel).map_err(Error::Texture),
    )
}
#[cfg(test)]
#[path = "live_wgc_monitor_adapter_tests.rs"]
mod tests;
