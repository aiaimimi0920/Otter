//! Stack-only type-erased `catch_unwind` boundaries and shared OS thread-spawn shells so workers
//! share a single SEH `$cppxdata` / `libstd` thread-entry landing pad without duplicating per-closure wrappers.
use std::{
    any::Any,
    io,
    marker::PhantomData,
    panic::{catch_unwind, AssertUnwindSafe},
    thread,
};

pub type AnyResult = Box<dyn Any + Send>;

#[inline(never)]
pub fn catch_mut(run: &mut dyn FnMut()) -> Result<(), AnyResult> {
    catch_unwind(AssertUnwindSafe(run))
}

#[cold]
#[inline(never)]
fn catch_incomplete() -> ! {
    panic!("completed without panic")
}

#[cold]
#[inline(never)]
fn downcast_failed(_unexpected: AnyResult) -> ! {
    panic!("typed thread output")
}

#[inline]
pub fn catch_once<R>(f: impl FnOnce() -> R) -> Result<R, AnyResult> {
    let mut out = None;
    let mut f = Some(f);
    catch_mut(&mut || {
        if let Some(f) = f.take() {
            out = Some(f());
        }
    })?;
    match out {
        Some(value) => Ok(value),
        None => catch_incomplete(),
    }
}

#[inline(never)]
pub fn catch_notify(notify: &(dyn Fn() + Send + Sync)) {
    let _ = catch_unwind(AssertUnwindSafe(notify));
}

#[inline(never)]
pub fn catch_bool(run: &dyn Fn() -> bool) -> bool {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or(false)
}

#[inline(never)]
pub fn spawn_named_boxed(
    name: &str,
    work: Box<dyn FnOnce() + Send + 'static>,
) -> io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || work())
}

#[inline]
pub fn spawn_named(
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> io::Result<thread::JoinHandle<()>> {
    spawn_named_boxed(name, Box::new(work))
}

#[inline(never)]
pub fn spawn_unnamed_boxed(work: Box<dyn FnOnce() + Send + 'static>) -> thread::JoinHandle<()> {
    thread::spawn(move || work())
}

#[inline]
pub fn spawn_unnamed(work: impl FnOnce() + Send + 'static) -> thread::JoinHandle<()> {
    spawn_unnamed_boxed(Box::new(work))
}

pub struct AnyThread(thread::JoinHandle<AnyResult>);

impl AnyThread {
    #[inline(never)]
    pub fn spawn_named(
        name: &str,
        work: Box<dyn FnOnce() -> AnyResult + Send + 'static>,
    ) -> io::Result<Self> {
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || work())
            .map(Self)
    }

    #[inline(never)]
    pub fn spawn_unnamed(work: Box<dyn FnOnce() -> AnyResult + Send + 'static>) -> Self {
        Self(thread::spawn(move || work()))
    }

    #[inline(never)]
    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    #[inline(never)]
    pub fn join(self) -> thread::Result<AnyResult> {
        self.0.join()
    }

    #[cfg(windows)]
    #[inline]
    pub fn as_handle(&self) -> std::os::windows::io::BorrowedHandle<'_> {
        std::os::windows::io::AsHandle::as_handle(&self.0)
    }

    #[cfg(windows)]
    #[inline]
    pub fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        std::os::windows::io::AsRawHandle::as_raw_handle(&self.0)
    }
}

pub struct JoinHandle<T = ()> {
    inner: AnyThread,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> JoinHandle<T> {
    #[inline]
    pub fn from_any(inner: AnyThread) -> Self {
        Self {
            inner,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn join(self) -> thread::Result<T> {
        self.inner.join().map(|boxed| match boxed.downcast::<T>() {
            Ok(value) => *value,
            Err(unexpected) => downcast_failed(unexpected),
        })
    }
}

impl<T> JoinHandle<T> {
    #[inline]
    pub fn join_any(self) -> thread::Result<AnyResult> {
        self.inner.join()
    }
    #[inline]
    pub fn is_finished(&self) -> bool {
        self.inner.is_finished()
    }

    #[cfg(windows)]
    #[inline]
    pub fn as_handle(&self) -> std::os::windows::io::BorrowedHandle<'_> {
        self.inner.as_handle()
    }

    #[cfg(windows)]
    #[inline]
    pub fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.inner.as_raw_handle()
    }
}

#[cfg(windows)]
impl<T> std::os::windows::io::AsHandle for JoinHandle<T> {
    #[inline]
    fn as_handle(&self) -> std::os::windows::io::BorrowedHandle<'_> {
        self.inner.as_handle()
    }
}

#[cfg(windows)]
impl<T> std::os::windows::io::AsRawHandle for JoinHandle<T> {
    #[inline]
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.inner.as_raw_handle()
    }
}

#[inline]
pub fn spawn_typed<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    AnyThread::spawn_named(name, Box::new(move || Box::new(work()) as AnyResult))
        .map(JoinHandle::from_any)
}

#[inline]
pub fn spawn_typed_unnamed<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
    JoinHandle::from_any(AnyThread::spawn_unnamed(Box::new(move || {
        Box::new(work()) as AnyResult
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn catch_and_typed_spawners_preserve_values_thread_names_and_panics() {
        let mut x = 5usize;
        assert_eq!(
            catch_once(|| {
                x += 7;
                x
            })
            .unwrap(),
            12
        );
        assert!(catch_once::<()>(|| panic!("boom")).is_err());
        assert!(catch_bool(&|| true));
        assert!(!catch_bool(&|| panic!("wake boom")));

        let hits = AtomicUsize::new(0);
        catch_notify(&|| {
            hits.fetch_add(1, Ordering::Relaxed);
            panic!("notify boom");
        });
        assert_eq!(hits.load(Ordering::Relaxed), 1);

        let named = spawn_typed("otter-test-typed", || {
            (
                std::thread::current().name().unwrap_or("").to_owned(),
                42u32,
            )
        })
        .unwrap();
        assert_eq!(named.join().unwrap(), ("otter-test-typed".to_owned(), 42));

        let failed = spawn_typed::<u32>("otter-test-panic", || panic!("worker panic")).unwrap();
        assert!(failed.join().is_err());
    }
}
