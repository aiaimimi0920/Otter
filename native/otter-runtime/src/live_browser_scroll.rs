//! Chromium local-page scrolling: an independent constrained UIA child, with no replay of completed scrolls or unknown outcomes.
use crate::{
    bounded_worker_process as bounded, live_recovery_pipe::Pipe, live_window_target::Target,
};
use std::{
    io::{self, Read, Write},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
#[path = "live_browser_scroll_process.rs"]
pub mod process;
#[path = "live_browser_scroll_protocol.rs"]
pub mod protocol;
#[path = "live_browser_scroll_provider.rs"]
pub mod provider;
#[path = "live_browser_scroll_refresh.rs"]
pub mod refresh;
#[path = "live_browser_scroll_settle.rs"]
pub mod settle;
const LIMIT: usize = 128 * 1024 * 1024;
const PRODUCT_ENTRY: &str = " --native-browser-scroll-worker";
// Keep queries on a short budget; measured Scroll calls can succeed after about two seconds, so UIA transaction settings are not hard limits.
const QUERY_TIMEOUT_MS: u32 = 750;
const ACTION_TIMEOUT_MS: u32 = 3000;
pub const TIMEOUT_MS: u32 = QUERY_TIMEOUT_MS + ACTION_TIMEOUT_MS;
pub const STARTUP_TIMEOUT_MS: u32 = 2000;
static CAPACITY: LazyLock<Arc<crate::byte_budget::Budget>> =
    LazyLock::new(|| crate::byte_budget::Budget::new(4 * LIMIT));
pub struct Worker {
    pipe: Pipe,
    child: bounded::Child,
    target: Target,
    residual: [i32; 2],
}
pub fn eligible(target: &Target) -> bool {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(target.hwnd(), &mut class) } as usize;
    class[..n]
        .iter()
        .copied()
        .eq("Chrome_WidgetWin_1".encode_utf16())
}
impl Worker {
    pub fn start(target: Target) -> io::Result<Self> {
        Self::start_inner(target, PRODUCT_ENTRY, None).map_err(start_error)
    }
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn start_in_test_harness(target: Target) -> io::Result<Self> {
        Self::start_inner(
            target,
            " --exact runtime_worker_entries::browser_scroll_worker_entry --ignored --nocapture",
            None,
        )
        .map_err(start_error)
    }
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn start_product_for_test(
        target: Target,
        executable: &std::path::Path,
    ) -> io::Result<Self> {
        Self::start_inner(target, PRODUCT_ENTRY, Some(executable)).map_err(start_error)
    }
    fn start_inner(
        target: Target,
        suffix: &'static str,
        executable: Option<&std::path::Path>,
    ) -> io::Result<Self> {
        target.validate().map_err(io::Error::other)?;
        let deadline = Instant::now() + Duration::from_millis(u64::from(STARTUP_TIMEOUT_MS));
        let (mut pipe, endpoint) = Pipe::pair()?;
        let policy = bounded::Policy {
            suffix,
            maximum: LIMIT,
            pool: &CAPACITY,
            environment: bounded::Environment::SystemRoot,
        };
        let never = crate::blur::cancel_check(&crate::blur::NEVER_CANCEL);
        let child = match executable {
            Some(path) => bounded::start_at(endpoint.into_handle(), deadline, &never, policy, path),
            None => bounded::start(endpoint.into_handle(), deadline, &never, policy),
        }?;
        let mut channel = pipe.io(Some(deadline), Some(child.handle()));
        channel.write_all(b"OBS2")?;
        channel.write_all(&(target.hwnd().0 as usize as u64).to_le_bytes())?;
        channel.write_all(&target.process_id().to_le_bytes())?;
        let mut ready = [0; 5];
        channel.read_exact(&mut ready)?;
        if ready[0] != 1 {
            return Err(response_error("initialization", ready));
        }
        Ok(Self {
            pipe,
            child,
            target,
            residual: [0; 2],
        })
    }
    pub fn scroll(
        &mut self,
        point: [i32; 2],
        delta: i32,
        horizontal: bool,
    ) -> io::Result<Option<i32>> {
        self.target.validate().map_err(io::Error::other)?;
        let ticks = accumulate(&mut self.residual[usize::from(horizontal)], delta)?;
        // High-resolution wheels retain sub-notch remainders and do not also send Win32 input, avoiding later duplicate scrolling.
        if ticks == 0 {
            return Ok(None);
        }
        let mut request = [0u8; 13];
        request[..4].copy_from_slice(&point[0].to_le_bytes());
        request[4..8].copy_from_slice(&point[1].to_le_bytes());
        request[8..12].copy_from_slice(&ticks.to_le_bytes());
        request[12] = u8::from(horizontal);
        let reply = protocol::request(&mut self.pipe, Some(self.child.handle()), &request)?;
        match reply[0] {
            0 => Ok(Some(ticks * 120)), // Fall back with the previously accumulated amount; retain the remainder so small deltas are not lost.
            1 => Ok(None),
            _ => Err(response_error("operation", reply)),
        }
    }
}
fn start_error(error: io::Error) -> io::Error {
    // No action has been authorized during startup handshake or query waits; the child can be retired while awaiting new user input.
    // Stop using this conversion once a commit send is attempted; pipe timeouts must remain failures with unknown outcomes.
    if error.kind() == io::ErrorKind::TimedOut {
        io::Error::new(io::ErrorKind::WouldBlock, error)
    } else {
        error
    }
}
fn response_error(stage: &str, reply: [u8; 5]) -> io::Error {
    let code = i32::from_le_bytes(reply[1..].try_into().unwrap());
    let kind = if reply[0] == 3 && process::transient(code) {
        io::ErrorKind::WouldBlock
    } else {
        io::ErrorKind::Other
    };
    io::Error::new(
        kind,
        format!("Browser scroll {stage} failed: 0x{:08x}", code as u32),
    )
}
pub fn physical_point(
    window: windows::Win32::Foundation::HWND,
    screen: [i32; 2],
) -> io::Result<[i32; 2]> {
    use windows::Win32::{Foundation::POINT, UI::HiDpi::*};
    let _dpi = crate::live_window_target::input_coordinates::Dpi::enter(window)
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    let mut point = POINT {
        x: screen[0],
        y: screen[1],
    };
    unsafe {
        if GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(window))
            != DPI_AWARENESS_PER_MONITOR_AWARE
            && !LogicalToPhysicalPointForPerMonitorDPI(Some(window), &mut point).as_bool()
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok([point.x, point.y])
}
fn accumulate(residual: &mut i32, delta: i32) -> io::Result<i32> {
    if delta == 0 || delta.unsigned_abs() > 1200 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid browser wheel delta",
        ));
    }
    let total = *residual + delta;
    *residual = total % 120;
    Ok(total / 120)
}
#[cfg(any(test, feature = "test-support"))]
impl Worker {
    pub fn disconnect_for_test(&mut self) -> bounded::Probe {
        let probe = self.child.probe().unwrap();
        let (pipe, endpoint) = Pipe::pair().unwrap();
        self.pipe = pipe;
        drop(endpoint);
        probe
    }
}
#[cfg(test)]
#[path = "live_browser_scroll_tests.rs"]
mod tests;
