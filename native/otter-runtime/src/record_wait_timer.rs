//! High-resolution waitable timer with safe fallback to `std::thread::sleep`.
use std::time::{Duration, Instant};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        System::Threading::{
            CreateWaitableTimerExW, SetWaitableTimer, WaitForSingleObject,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
        },
    },
};

pub struct WaitTimer(Option<HANDLE>);

impl WaitTimer {
    pub fn new() -> Self {
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .ok()
        .filter(|h| !h.is_invalid());
        Self(handle)
    }

    pub fn wait(&self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        let start = Instant::now();
        if let Some(handle) = self.0 {
            let ticks = duration.as_nanos().div_ceil(100).clamp(1, i64::MAX as u128) as i64;
            let due = -ticks;
            let ok = unsafe {
                SetWaitableTimer(handle, &due, 0, None, None, false).is_ok()
                    && WaitForSingleObject(handle, INFINITE) == WAIT_OBJECT_0
            };
            if ok {
                return;
            }
        }
        std::thread::sleep(duration.saturating_sub(start.elapsed()));
    }
}

impl Default for WaitTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WaitTimer {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_timer_keeps_the_requested_wait_without_an_os_handle() {
        let start = Instant::now();
        let wait = Duration::from_millis(5);
        WaitTimer(None).wait(wait);
        assert!(start.elapsed() >= wait);
    }
}
