//! Compact bounded MPSC channel backed by a single non-generic `Mutex` + `Condvar` gate and a
//! fixed ring buffer (`Box<[MaybeUninit<T>]>`). Eliminates `std::sync::mpmc`'s per-type `Array` /
//! `List` / `Zero` rendezvous monomorphizations with zero per-message heap allocations and
//! drop-in `std::sync::mpsc` error types.
use std::{
    cell::{Cell, UnsafeCell},
    marker::PhantomData,
    mem::MaybeUninit,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub use std::sync::mpsc::{RecvError, RecvTimeoutError, SendError, TryRecvError, TrySendError};

struct GateState {
    head: usize,
    tail: usize,
    len: usize,
    cap: usize,
    senders: usize,
    waiting_senders: usize,
    waiting_receivers: bool,
    rx_alive: bool,
}

enum TrySendKind {
    Full,
    Disconnected,
}

struct Gate {
    state: Mutex<GateState>,
    can_send: Condvar,
    can_recv: Condvar,
}

impl Gate {
    #[inline(never)]
    fn new(cap: usize) -> Self {
        assert!(
            cap >= 1,
            "otter_core::channel::sync_channel requires bound >= 1"
        );
        Self {
            state: Mutex::new(GateState {
                head: 0,
                tail: 0,
                len: 0,
                cap,
                senders: 1,
                waiting_senders: 0,
                waiting_receivers: false,
                rx_alive: true,
            }),
            can_send: Condvar::new(),
            can_recv: Condvar::new(),
        }
    }

    #[inline(never)]
    fn lock_send(&self) -> Result<(MutexGuard<'_, GateState>, usize), ()> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if !g.rx_alive {
                return Err(());
            }
            if g.len < g.cap {
                let slot = g.tail;
                return Ok((g, slot));
            }
            g.waiting_senders += 1;
            g = self.can_send.wait(g).unwrap_or_else(|e| e.into_inner());
            g.waiting_senders -= 1;
        }
    }

    #[inline(never)]
    fn try_lock_send(&self) -> Result<(MutexGuard<'_, GateState>, usize), TrySendKind> {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !g.rx_alive {
            return Err(TrySendKind::Disconnected);
        }
        if g.len == g.cap {
            return Err(TrySendKind::Full);
        }
        let slot = g.tail;
        Ok((g, slot))
    }

    #[inline(never)]
    fn finish_send(&self, mut g: MutexGuard<'_, GateState>) {
        let wake = g.waiting_receivers;
        g.tail += 1;
        if g.tail == g.cap {
            g.tail = 0;
        }
        g.len += 1;
        drop(g);
        if wake {
            self.can_recv.notify_one();
        }
    }

    #[inline(never)]
    fn lock_recv(&self) -> Result<(MutexGuard<'_, GateState>, usize), RecvError> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if g.len > 0 {
                let slot = g.head;
                return Ok((g, slot));
            }
            if g.senders == 0 {
                return Err(RecvError);
            }
            g.waiting_receivers = true;
            g = self.can_recv.wait(g).unwrap_or_else(|e| e.into_inner());
            g.waiting_receivers = false;
        }
    }

    #[inline(never)]
    fn try_lock_recv(&self) -> Result<(MutexGuard<'_, GateState>, usize), TryRecvError> {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.len > 0 {
            let slot = g.head;
            return Ok((g, slot));
        }
        if g.senders == 0 {
            return Err(TryRecvError::Disconnected);
        }
        Err(TryRecvError::Empty)
    }

    #[inline(never)]
    fn lock_recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<(MutexGuard<'_, GateState>, usize), RecvTimeoutError> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.len > 0 {
            let slot = g.head;
            return Ok((g, slot));
        }
        if g.senders == 0 {
            return Err(RecvTimeoutError::Disconnected);
        }
        if timeout.is_zero() {
            return Err(RecvTimeoutError::Timeout);
        }
        let Some(deadline) = Instant::now().checked_add(timeout) else {
            loop {
                g.waiting_receivers = true;
                g = self.can_recv.wait(g).unwrap_or_else(|e| e.into_inner());
                g.waiting_receivers = false;
                if g.len > 0 {
                    let slot = g.head;
                    return Ok((g, slot));
                }
                if g.senders == 0 {
                    return Err(RecvTimeoutError::Disconnected);
                }
            }
        };
        loop {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(RecvTimeoutError::Timeout);
            };
            if rem.is_zero() {
                return Err(RecvTimeoutError::Timeout);
            }
            g.waiting_receivers = true;
            let (next, res) = self
                .can_recv
                .wait_timeout(g, rem)
                .unwrap_or_else(|e| e.into_inner());
            g = next;
            g.waiting_receivers = false;
            if g.len > 0 {
                let slot = g.head;
                return Ok((g, slot));
            }
            if g.senders == 0 {
                return Err(RecvTimeoutError::Disconnected);
            }
            if res.timed_out() {
                return Err(RecvTimeoutError::Timeout);
            }
        }
    }

    #[inline(never)]
    fn finish_recv(&self, mut g: MutexGuard<'_, GateState>) {
        let wake = g.waiting_senders > 0;
        g.head += 1;
        if g.head == g.cap {
            g.head = 0;
        }
        g.len -= 1;
        drop(g);
        if wake {
            self.can_send.notify_one();
        }
    }

    #[inline(never)]
    fn clone_sender(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.senders += 1;
    }

    #[inline(never)]
    fn drop_sender(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.senders -= 1;
        let notify = g.senders == 0 && g.waiting_receivers;
        drop(g);
        if notify {
            self.can_recv.notify_all();
        }
    }

    #[inline(never)]
    fn close_receiver(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.rx_alive = false;
        let notify = g.waiting_senders > 0;
        drop(g);
        if notify {
            self.can_send.notify_all();
        }
    }

    #[inline(never)]
    fn lock_pop_closed(&self) -> Option<(MutexGuard<'_, GateState>, usize)> {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if g.len == 0 {
            return None;
        }
        let slot = g.head;
        Some((g, slot))
    }

    #[inline(never)]
    fn finish_pop_closed(&self, mut g: MutexGuard<'_, GateState>) {
        g.head += 1;
        if g.head == g.cap {
            g.head = 0;
        }
        g.len -= 1;
    }
}

struct Inner<T> {
    gate: Gate,
    buf: UnsafeCell<Box<[MaybeUninit<T>]>>,
}

impl<T> Drop for Inner<T> {
    fn drop(&mut self) {
        let g = self.gate.state.get_mut().unwrap_or_else(|e| e.into_inner());
        let buf = self.buf.get_mut();
        let mut idx = g.head;
        let count = g.len;
        let cap = g.cap;
        g.len = 0;
        for _ in 0..count {
            // SAFETY: `count` consecutive slots starting at `head` (mod `cap`) are initialized and
            // `Inner` has exclusive `&mut self` ownership during drop.
            unsafe { buf[idx].assume_init_drop() };
            idx += 1;
            if idx == cap {
                idx = 0;
            }
        }
    }
}

pub struct SyncSender<T> {
    inner: Arc<Inner<T>>,
}

// SAFETY: `Inner<T>` synchronizes all slot accesses through `Gate::state` mutex.
unsafe impl<T: Send> Send for SyncSender<T> {}
unsafe impl<T: Send> Sync for SyncSender<T> {}

pub struct Receiver<T> {
    inner: Arc<Inner<T>>,
    _not_sync: PhantomData<Cell<()>>,
}

// SAFETY: `Receiver<T>` transfers owned `T: Send` values across threads; `!Sync` matches `mpsc::Receiver`.
unsafe impl<T: Send> Send for Receiver<T> {}

/// Creates a bounded synchronous channel with capacity `bound >= 1`.
pub fn sync_channel<T>(bound: usize) -> (SyncSender<T>, Receiver<T>) {
    let gate = Gate::new(bound);
    let inner = Arc::new(Inner {
        gate,
        buf: UnsafeCell::new(Box::new_uninit_slice(bound)),
    });
    (
        SyncSender {
            inner: Arc::clone(&inner),
        },
        Receiver {
            inner,
            _not_sync: PhantomData,
        },
    )
}

impl<T> SyncSender<T> {
    pub fn send(&self, value: T) -> Result<(), SendError<T>> {
        let (guard, slot) = match self.inner.gate.lock_send() {
            Ok(pair) => pair,
            Err(()) => return Err(SendError(value)),
        };
        // SAFETY: Holding `guard` guarantees exclusive buffer access and `len < cap`, so `slot` is uninit.
        unsafe { (*self.inner.buf.get())[slot].write(value) };
        self.inner.gate.finish_send(guard);
        Ok(())
    }

    pub fn try_send(&self, value: T) -> Result<(), TrySendError<T>> {
        let (guard, slot) = match self.inner.gate.try_lock_send() {
            Ok(pair) => pair,
            Err(TrySendKind::Full) => return Err(TrySendError::Full(value)),
            Err(TrySendKind::Disconnected) => return Err(TrySendError::Disconnected(value)),
        };
        // SAFETY: Holding `guard` guarantees exclusive buffer access and `len < cap`, so `slot` is uninit.
        unsafe { (*self.inner.buf.get())[slot].write(value) };
        self.inner.gate.finish_send(guard);
        Ok(())
    }
}

impl<T> Clone for SyncSender<T> {
    fn clone(&self) -> Self {
        self.inner.gate.clone_sender();
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T> Drop for SyncSender<T> {
    fn drop(&mut self) {
        self.inner.gate.drop_sender();
    }
}

impl<T> Receiver<T> {
    pub fn recv(&self) -> Result<T, RecvError> {
        let (guard, slot) = self.inner.gate.lock_recv()?;
        // SAFETY: Holding `guard` guarantees exclusive buffer access and `len > 0`, so `slot` is init.
        let value = unsafe { (*self.inner.buf.get())[slot].assume_init_read() };
        self.inner.gate.finish_recv(guard);
        Ok(value)
    }

    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        let (guard, slot) = self.inner.gate.try_lock_recv()?;
        // SAFETY: Holding `guard` guarantees exclusive buffer access and `len > 0`, so `slot` is init.
        let value = unsafe { (*self.inner.buf.get())[slot].assume_init_read() };
        self.inner.gate.finish_recv(guard);
        Ok(value)
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<T, RecvTimeoutError> {
        let (guard, slot) = self.inner.gate.lock_recv_timeout(timeout)?;
        // SAFETY: Holding `guard` guarantees exclusive buffer access and `len > 0`, so `slot` is init.
        let value = unsafe { (*self.inner.buf.get())[slot].assume_init_read() };
        self.inner.gate.finish_recv(guard);
        Ok(value)
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.inner.gate.close_receiver();
        while let Some((guard, slot)) = self.inner.gate.lock_pop_closed() {
            // SAFETY: Receiver is closed (no concurrent readers/writers) and `len > 0`, so `slot` is init.
            let value = unsafe { (*self.inner.buf.get())[slot].assume_init_read() };
            self.inner.gate.finish_pop_closed(guard);
            drop(value);
        }
    }
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
