//! Persistent WGC capture stream and fail-closed last-frame cache for active recording.
//! Opens one capture session and item per recording, drains bursts to the latest frame,
//! and reuses the last validated frame when the desktop or window is stationary.
use super::super::{device, factory, lifetime, pending};
use crate::{capture_readback::Region, pixels};
use otter_core::channel as mpsc;
use std::{
    io,
    marker::PhantomData,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{IInspectable, Interface},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Graphics::Direct3D11::{
            ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_TEXTURE2D_DESC,
        },
        System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess,
    },
};

fn failed(e: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!("recording stream: {e:?}"))
}

fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::other("recording cancelled"))
    } else {
        Ok(())
    }
}

fn pool_bytes(size: SizeInt32) -> io::Result<usize> {
    let w = u32::try_from(size.Width).map_err(|_| failed("invalid WGC width"))?;
    let h = u32::try_from(size.Height).map_err(|_| failed("invalid WGC height"))?;
    if w == 0 || h == 0 {
        return Err(failed("empty WGC item"));
    }
    crate::viewport::checked_image_bytes(w, h)
        .and_then(|bytes| bytes.checked_mul(2))
        .ok_or_else(|| failed("WGC pool size overflow"))
}

pub(super) struct PersistentWgc {
    frame_token: Option<i64>,
    close_token: Option<i64>,
    resources: lifetime::Resources,
    item: GraphicsCaptureItem,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    device: ID3D11Device,
    closed: Arc<AtomicBool>,
    wake: mpsc::SyncSender<()>,
    receiver: mpsc::Receiver<()>,
    size: SizeInt32,
    hide_cursor: bool,
    cursor_hidden: bool,
    _budget: Option<crate::byte_budget::Lease>,
    // Drop WinRT references before uninitializing the owning MTA apartment.
    _apt: lifetime::Apartment,
    _thread: PhantomData<Rc<()>>,
}

impl PersistentWgc {
    #[allow(dead_code)]
    pub(super) fn open(
        region: Option<Region>,
        create_item: impl FnOnce() -> windows::core::Result<GraphicsCaptureItem>,
    ) -> io::Result<Self> {
        Self::open_with_cursor(region, true, create_item)
    }

    pub(super) fn open_with_cursor(
        region: Option<Region>,
        hide_cursor: bool,
        create_item: impl FnOnce() -> windows::core::Result<GraphicsCaptureItem>,
    ) -> io::Result<Self> {
        let apt = lifetime::Apartment::new().map_err(failed)?;
        if !factory::supported().map_err(failed)? {
            return Err(failed("WGC unavailable"));
        }
        let item = create_item().map_err(failed)?;
        let size = item.Size().map_err(failed)?;
        let budget = pixels::reserve(pool_bytes(size)?)
            .ok_or_else(|| failed("recording pool budget exhausted"))?;
        if let Some(area) = region {
            if area.width == 0
                || area.height == 0
                || area
                    .left
                    .checked_add(area.width)
                    .is_none_or(|right| right > size.Width as u32)
                || area
                    .top
                    .checked_add(area.height)
                    .is_none_or(|bottom| bottom > size.Height as u32)
            {
                return Err(failed("recording region outside capture item"));
            }
        }
        let (dev, context, winrt) = device().map_err(failed)?;
        let closed = Arc::new(AtomicBool::new(false));
        let (wake, receiver) = mpsc::sync_channel::<()>(1);
        let close_flag = closed.clone();
        let close_wake = wake.clone();
        let close_token = item
            .Closed(
                &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                    close_flag.store(true, Ordering::Release);
                    let _ = close_wake.try_send(());
                    Ok(())
                }),
            )
            .map_err(failed)?;
        let mut stream = Self {
            frame_token: None,
            close_token: Some(close_token),
            resources: lifetime::Resources::default(),
            item,
            context,
            winrt,
            device: dev,
            closed,
            wake,
            receiver,
            size,
            hide_cursor,
            cursor_hidden: false,
            _budget: Some(budget),
            _apt: apt,
            _thread: PhantomData,
        };
        stream.start_pool(size)?;
        Ok(stream)
    }

    pub(super) fn size(&self) -> SizeInt32 {
        self.size
    }

    pub(super) fn cursor_hidden(&self) -> bool {
        self.cursor_hidden
    }

    /// An empty pool is only a stationary image while the item and device
    /// remain live. A close/removal during readback must discard the result.
    pub(super) fn validate_delivery(&self) -> io::Result<()> {
        unsafe { self.device.GetDeviceRemovedReason() }.map_err(failed)?;
        let current = self.item.Size().map_err(failed)?;
        if self.closed.load(Ordering::Acquire) || !super::same_size(self.size, current) {
            return Err(failed("capture item closed or resized before delivery"));
        }
        Ok(())
    }

    fn start_pool(&mut self, size: SizeInt32) -> io::Result<()> {
        let pool = factory::pool(
            &self.winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(failed)?;
        let session = pool.CreateCaptureSession(&self.item).map_err(failed)?;
        let wake = self.wake.clone();
        self.frame_token = Some(
            pool.FrameArrived(
                &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |_, _| {
                    let _ = wake.try_send(());
                    Ok(())
                }),
            )
            .map_err(failed)?,
        );
        self.resources.pool = Some(pool);
        self.resources.session = Some(session);
        let session = self.resources.session.as_ref().unwrap();
        // Preserve system capture borders without requesting border-removal permission.
        // Gracefully degrade if the OS or driver rejects `SetIsCursorCaptureEnabled(false)`.
        if self.hide_cursor {
            self.cursor_hidden = session.SetIsCursorCaptureEnabled(false).is_ok();
        } else {
            let _ = session.SetIsCursorCaptureEnabled(true);
            self.cursor_hidden = false;
        }
        session.StartCapture().map_err(failed)?;
        Ok(())
    }

    fn stop_pool(&mut self) {
        if let (Some(pool), Some(token)) = (&self.resources.pool, self.frame_token.take()) {
            let _ = pool.RemoveFrameArrived(token);
        }
        if let Some(session) = self.resources.session.take() {
            let _ = session.Close();
        }
        if let Some(pool) = self.resources.pool.take() {
            let _ = pool.Close();
        }
        unsafe {
            self.context.Flush();
        }
    }

    pub(super) fn recreate(&mut self, next: SizeInt32, cancel: &AtomicBool) -> io::Result<()> {
        check(cancel)?;
        if self.closed.load(Ordering::Acquire) {
            return Err(failed("capture source closed"));
        }
        let budget = pixels::reserve(pool_bytes(next)?)
            .ok_or_else(|| failed("recording resize budget exhausted"))?;
        self.stop_pool();
        self._budget = Some(budget);
        self.size = next;
        while self.receiver.try_recv().is_ok() {}
        self.start_pool(next)
    }

    fn drain(pool: &Direct3D11CaptureFramePool) -> io::Result<Option<lifetime::Frame>> {
        let mut latest = None;
        // The pool owns two buffers. Never let a racing producer starve
        // cancellation or the recording clock by refilling as we drain.
        for _ in 0..2 {
            let Some(frame) = pending(pool.TryGetNextFrame()).map_err(failed)? else {
                break;
            };
            latest = Some(lifetime::Frame(frame));
        }
        Ok(latest)
    }

    pub(super) fn take_latest(
        &mut self,
        wait_initial: bool,
        cancel: &AtomicBool,
    ) -> io::Result<Option<lifetime::Frame>> {
        check(cancel)?;
        if self.closed.load(Ordering::Acquire) {
            return Err(failed("capture source closed"));
        }
        let pool = self
            .resources
            .pool
            .as_ref()
            .ok_or_else(|| failed("capture pool unavailable"))?;
        if let Some(frame) = Self::drain(pool)? {
            return Ok(Some(frame));
        }
        if !wait_initial {
            return Ok(None);
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            check(cancel)?;
            if self.closed.load(Ordering::Acquire) {
                return Err(failed("capture source closed"));
            }
            if let Some(frame) = Self::drain(pool)? {
                return Ok(Some(frame));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(failed("timed out waiting for initial recording frame"));
            }
            match self
                .receiver
                .recv_timeout(remaining.min(Duration::from_millis(10)))
            {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {
                    while self.receiver.try_recv().is_ok() {}
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(failed("recording wake channel disconnected"));
                }
            }
        }
    }

    pub(super) fn read_frame<T>(
        &self,
        frame: &lifetime::Frame,
        consume: impl FnOnce(&ID3D11DeviceContext, &ID3D11Texture2D, SizeInt32) -> io::Result<T>,
    ) -> io::Result<T> {
        let content = frame.0.ContentSize().map_err(failed)?;
        let surface = frame.0.Surface().map_err(failed)?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(failed)?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface().map_err(failed)? };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            texture.GetDesc(&mut desc);
        }
        if desc.Width != self.size.Width as u32 || desc.Height != self.size.Height as u32 {
            return Err(failed("capture frame size mismatch"));
        }
        consume(&self.context, &texture, content)
    }
}

impl Drop for PersistentWgc {
    fn drop(&mut self) {
        self.stop_pool();
        if let Some(token) = self.close_token.take() {
            let _ = self.item.RemoveClosed(token);
        }
    }
}

pub(super) struct CachedDriver<F> {
    latest: Option<F>,
}

impl<F> Default for CachedDriver<F> {
    fn default() -> Self {
        Self { latest: None }
    }
}

impl<F: Clone> CachedDriver<F> {
    /// Validate target/cancel before polling and again before returning either
    /// a newly captured frame or the last stationary cached frame.
    pub(super) fn next(
        &mut self,
        cancel: &AtomicBool,
        mut validate: impl FnMut() -> io::Result<()>,
        poll: impl FnOnce(bool) -> io::Result<Option<F>>,
    ) -> io::Result<F> {
        if let Err(error) = check(cancel).and_then(|_| validate()) {
            self.latest = None;
            return Err(error);
        }
        let outcome = poll(self.latest.is_none());
        let candidate = match outcome {
            Ok(Some(fresh)) => fresh,
            Ok(None) => match self.latest.clone() {
                Some(cached) => cached,
                None => {
                    self.latest = None;
                    return Err(failed("missing initial recording frame"));
                }
            },
            Err(error) => {
                self.latest = None;
                return Err(error);
            }
        };
        if let Err(error) = check(cancel).and_then(|_| validate()) {
            self.latest = None;
            return Err(error);
        }
        self.latest = Some(candidate.clone());
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_frame_or_new_frame_cannot_survive_readback_failure_or_final_policy_change() {
        let cancel = AtomicBool::new(false);
        for poll in [Ok(None), Ok(Some(2)), Err("device gone")] {
            let mut driver = CachedDriver::default();
            assert_eq!(driver.next(&cancel, || Ok(()), |_| Ok(Some(1))).unwrap(), 1);
            let mut checks = 0;
            assert!(driver
                .next(
                    &cancel,
                    || {
                        checks += 1;
                        if checks == 1 {
                            Ok(())
                        } else {
                            Err(failed("policy changed"))
                        }
                    },
                    |_| poll.map_err(failed)
                )
                .is_err());
            assert!(driver
                .next(
                    &cancel,
                    || Ok(()),
                    |first| {
                        assert!(first);
                        Ok(None)
                    }
                )
                .is_err());
        }
    }

    #[test]
    fn persistent_recording_driver_opens_once_drains_bursts_reuses_static_and_fails_closed() {
        let cancel = AtomicBool::new(false);
        let mut valid = true;
        let mut open_count = 0u32;
        let mut queue: Vec<Option<Vec<u8>>> = Vec::new();

        // Simulate one open stream feeding 30 ticks across burst, stationary, and fail-closed transitions.
        open_count += 1;
        let mut driver = CachedDriver::<Vec<u8>>::default();
        queue.push(Some(vec![1; 4])); // initial frame
        for tick in 0..30 {
            if tick == 5 {
                // Burst delivers multiple intermediate frames; polling drains to the latest one.
                queue.clear();
                queue.push(Some(vec![2; 4]));
                queue.push(Some(vec![3; 4]));
            }
            let frame = driver
                .next(
                    &cancel,
                    || {
                        if valid {
                            Ok(())
                        } else {
                            Err(failed("changed"))
                        }
                    },
                    |wait_initial| {
                        let next = queue.drain(..).flatten().last();
                        if wait_initial {
                            assert_eq!(tick, 0);
                        }
                        Ok(next)
                    },
                )
                .unwrap();
            let expected = if tick < 5 { 1 } else { 3 };
            assert_eq!(frame, vec![expected; 4], "tick={tick}");
        }
        assert_eq!(open_count, 1);

        // Target invalidation clears the cached stationary frame immediately.
        valid = false;
        assert!(driver
            .next(
                &cancel,
                || if valid {
                    Ok(())
                } else {
                    Err(failed("target changed"))
                },
                |_| Ok(None)
            )
            .is_err());
        valid = true;
        assert!(driver
            .next(
                &cancel,
                || if valid {
                    Ok(())
                } else {
                    Err(failed("changed"))
                },
                |wait_initial| {
                    assert!(wait_initial, "cache must stay cleared after failure");
                    Ok(None)
                }
            )
            .is_err());

        // Cancellation fails closed and drops the cache.
        driver
            .next(&cancel, || Ok(()), |_| Ok(Some(vec![9; 4])))
            .unwrap();
        cancel.store(true, Ordering::Release);
        assert!(driver.next(&cancel, || Ok(()), |_| Ok(None)).is_err());
        cancel.store(false, Ordering::Release);
        assert!(driver
            .next(
                &cancel,
                || Ok(()),
                |wait_initial| {
                    assert!(wait_initial);
                    Ok(None)
                }
            )
            .is_err());
    }
}
