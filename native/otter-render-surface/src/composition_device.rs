//! Default presentation devices are weakly shared per UI thread; retain no GPU/COM resources after the final lease is released.
//! Share the D3D11 device and matching D2D device; this owner excludes window swap chains, D2D contexts, composition trees, and Live capture devices.
use super::selection::Backend;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::{Arc, Once, OnceLock},
};
use windows::core::{Error, Interface, Result};
use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3};

pub(super) struct Device {
    device11: ID3D11Device,
    device2d: ID2D1Device,
}
impl Device {
    pub(super) fn get(&self) -> &ID3D11Device {
        &self.device11
    }
    pub(super) fn device2d(&self) -> &ID2D1Device {
        &self.device2d
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        // Window-private swapchains and D2D contexts drop before the last Rc<Device> lease;
        // flush immediate context state and trim DXGI driver caches when returning to zero GPU windows.
        unsafe {
            if let Ok(context) = self.device11.GetImmediateContext() {
                context.ClearState();
                context.Flush();
            }
            if let Ok(dxgi) = self.device11.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
    }
}
thread_local! {
    // Rc/Weak stay on the calling thread; do not share single-threaded D2D resource owners across threads.
    static HARDWARE: RefCell<Weak<Device>> = const { RefCell::new(Weak::new()) };
    static SOFTWARE: RefCell<Weak<Device>> = const { RefCell::new(Weak::new()) };
    static STARTING: RefCell<std::sync::Weak<Hardware>> = const { RefCell::new(std::sync::Weak::new()) };
}
/// Keep only already-selected devices alive across a test matrix on one UI
/// thread. Each row still negotiates its own backend and owns all window state.
#[cfg(any(test, feature = "test-support"))]
pub fn retain_test_devices() -> impl Sized {
    (
        HARDWARE.with(|slot| slot.borrow().upgrade()),
        SOFTWARE.with(|slot| slot.borrow().upgrade()),
    )
}

struct Hardware {
    launch: Once,
    result: OnceLock<Result<ID3D11Device>>,
}

/// One driver startup per UI thread, shared by overlapping cold captures.
/// Only the free-threaded D3D11 device crosses threads. Never capture pixels,
/// create HWND/DComp/D2D objects, or wait for a driver on the UI thread.
pub struct CaptureWarmup(Arc<Hardware>);

impl CaptureWarmup {
    /// Overlap only the free-threaded driver start with independent fixture work.
    /// The scope joins on unwind too. Publish on the UI thread only when requested,
    /// leaving normal hardware validation and fallback to `automatic_device`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn scoped_for_test<'s>(
        scope: &'s std::thread::Scope<'s, '_>,
    ) -> impl FnOnce() -> Self + 's {
        assert!(Self::current().is_none());
        let worker = scope.spawn(|| unsafe { create_device(D3D_DRIVER_TYPE_HARDWARE) });
        move || {
            let result = worker.join().expect("test driver startup panicked");
            assert!(Self::current().is_none());
            let warmup = Self::for_pin().expect("fixture already acquired a device");
            warmup.0.launch.call_once(|| {
                warmup.0.result.set(result).unwrap();
            });
            warmup
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn current() -> Option<Self> {
        STARTING.with(|slot| slot.borrow().upgrade().map(Self))
    }

    pub fn for_pin() -> Option<Self> {
        if HARDWARE.with(|slot| slot.borrow().strong_count() != 0) {
            return None;
        }
        STARTING.with(|slot| {
            if let Some(active) = slot.borrow().upgrade() {
                return Some(Self(active));
            }
            let shared = Arc::new(Hardware {
                launch: Once::new(),
                result: OnceLock::new(),
            });
            *slot.borrow_mut() = Arc::downgrade(&shared);
            Some(Self(shared))
        })
    }

    // Driver startup can serialize even unrelated first-use D2D calls. Launch
    // only after the first software submission, never concurrently with it.
    pub fn submitted(&self) {
        self.0.launch.call_once(|| {
            let worker = self.0.clone();
            if let Err(error) =
                std::thread::Builder::new()
                    .name("pin-device".into())
                    .spawn(move || {
                        let result = crate::smoke_timing::run("capture-device", || unsafe {
                            create_device(D3D_DRIVER_TYPE_HARDWARE)
                        });
                        let _ = worker.result.set(result);
                    })
            {
                eprintln!("native-pin-device: {error}");
                let _ = self.0.result.set(Err(E_FAIL.into()));
            }
        });
    }

    pub fn ready(&self) -> Option<bool> {
        self.0.result.get().map(Result::is_ok)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn stalled() -> Self {
        let warmup = Self::for_pin().unwrap();
        warmup.0.launch.call_once(|| {});
        warmup
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_for_test(&self) {
        self.0.result.set(Err(E_FAIL.into())).unwrap();
    }
}

unsafe fn automatic_device(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    if driver == D3D_DRIVER_TYPE_HARDWARE {
        let starting = STARTING.with(|slot| slot.borrow().upgrade());
        // A failed speculative start must not poison another window's
        // hardware selection, nor let a removed device bypass recovery.
        if let Some(Ok(device)) = starting.as_ref().and_then(|shared| shared.result.get()) {
            if device.GetDeviceRemovedReason().is_ok() {
                return Ok(device.clone());
            }
        }
    }
    create_device(driver)
}

pub(super) fn acquire(backend: Backend) -> Result<Rc<Device>> {
    let (slot, driver) = match backend {
        Backend::D3d11Hardware => (&HARDWARE, D3D_DRIVER_TYPE_HARDWARE),
        Backend::D3d11Warp => (&SOFTWARE, D3D_DRIVER_TYPE_WARP),
    };
    slot.with(|slot| {
        cached(
            slot,
            || unsafe {
                let device11 = automatic_device(driver)?;
                let factory: ID2D1Factory1 =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dxgi: IDXGIDevice = device11.cast()?;
                let device2d = factory.CreateDevice(&dxgi)?;
                Ok(Device { device11, device2d })
            },
            |device| unsafe { device.device11.GetDeviceRemovedReason().is_ok() },
        )
    })
}
fn cached<T, E>(
    slot: &RefCell<Weak<T>>,
    create: impl FnOnce() -> std::result::Result<T, E>,
    healthy: impl FnOnce(&T) -> bool,
) -> std::result::Result<Rc<T>, E> {
    // Hold no RefCell borrows across driver/COM calls; failures publish no new cache and preserve leases still held by old windows.
    let existing = slot.borrow().upgrade();
    if let Some(existing) = existing.filter(|device| healthy(device)) {
        return Ok(existing);
    }
    let created = Rc::new(create()?);
    *slot.borrow_mut() = Rc::downgrade(&created);
    Ok(created)
}
pub(super) unsafe fn create_device(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    D3D11CreateDevice(
        None,
        driver,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )?;
    device.ok_or_else(|| Error::new(E_FAIL, "D3D11 device missing"))
}
#[cfg(test)]
#[path = "composition_device_tests.rs"]
mod tests;
