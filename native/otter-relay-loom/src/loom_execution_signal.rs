//! Background-task completion fence; notify after the final local owner drops so early UI polling cannot miss completion.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// Notification precedes thread exit. Owners without Win32 wait slots briefly recheck after notification,
/// joining only exited threads; do not enable polling while work remains unfinished or idle.
pub fn reap_deadline(ready: &AtomicBool) -> Option<std::time::Instant> {
    ready
        .load(Ordering::Acquire)
        .then(|| std::time::Instant::now() + std::time::Duration::from_millis(10))
}

pub struct CompletionSignal {
    ready: Arc<AtomicBool>,
    notify: Notify,
}
impl CompletionSignal {
    /// Declare before task inputs, permits, and network resources so reverse destruction publishes last.
    pub fn new(ready: Arc<AtomicBool>, notify: Notify) -> Self {
        Self { ready, notify }
    }
}
impl Drop for CompletionSignal {
    fn drop(&mut self) {
        self.ready.store(true, Ordering::Release);
        // Notification failures/third-party callback panics must not cause a second panic in unwinding workers.
        otter_core::unwind::catch_notify(&*self.notify);
    }
}

#[cfg(all(windows, any(test, feature = "test-support")))]
pub mod reap_fixture {
    use super::Notify;
    use std::{
        sync::{mpsc, Arc, Mutex},
        time::Duration,
    };
    use windows::Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::Threading::WaitForSingleObject,
    };

    pub const WAIT: Duration = Duration::from_secs(5);

    pub struct Gate {
        pub notify: Notify,
        pub noticed: mpsc::Receiver<()>,
        pub release: mpsc::Sender<()>,
    }
    impl Gate {
        pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
            let (notify, noticed) = mpsc::channel();
            let (release, waiting) = mpsc::channel();
            let waiting = Mutex::new(waiting);
            Self {
                notify: Arc::new(move || {
                    wake();
                    notify.send(()).unwrap();
                    let _ = waiting.lock().unwrap().recv_timeout(WAIT);
                }),
                noticed,
                release,
            }
        }
    }

    pub fn wait_finished(worker: &impl std::os::windows::io::AsRawHandle) {
        assert_eq!(
            unsafe { WaitForSingleObject(HANDLE(worker.as_raw_handle()), 5_000) },
            WAIT_OBJECT_0,
            "execution worker did not exit"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completion_publishes_after_resources_and_before_notification() {
        struct Resource(Arc<AtomicBool>);
        impl Drop for Resource {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        for panic in [false, true] {
            let ready = Arc::new(AtomicBool::new(false));
            let released = Arc::new(AtomicBool::new(false));
            let (tx, rx) = std::sync::mpsc::channel();
            let observed = ready.clone();
            let resource = released.clone();
            let notify = Arc::new(move || {
                tx.send((
                    observed.load(Ordering::Acquire),
                    resource.load(Ordering::Acquire),
                ))
                .unwrap();
            });
            let worker = std::thread::spawn(move || {
                let _signal = CompletionSignal::new(ready, notify);
                let _resource = Resource(released);
                assert!(!panic, "injected worker panic");
            });
            assert_eq!(
                rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(),
                (true, true)
            );
            assert_eq!(worker.join().is_err(), panic);
        }
    }
    #[test]
    fn notification_panic_does_not_escape_drop() {
        let ready = Arc::new(AtomicBool::new(false));
        drop(CompletionSignal::new(
            ready.clone(),
            Arc::new(|| panic!("injected notifier panic")),
        ));
        assert!(ready.load(Ordering::Acquire));
    }
}
