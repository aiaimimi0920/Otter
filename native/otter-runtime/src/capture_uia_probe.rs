//! Private geometry-only pipe. A warm child owns COM; the selector never
//! waits for startup, provider calls, pipe I/O or Job teardown.
use crate::{
    bounded_worker_process as bounded,
    live_recovery_pipe::Pipe,
    rect_hierarchy::{Rect, MAX_DEPTH},
};
use std::{
    io::{self, Read, Write},
    os::windows::io::AsHandle,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
#[path = "capture_uia_geometry.rs"]
mod geometry;
#[cfg(any(test, feature = "test-support"))]
pub use geometry::physical_pixels_for_test;
pub const FLAG: &str = "--native-capture-geometry-worker";
pub const SOP_FLAG: &str = "--native-sop-geometry-worker";
pub const BUDGET: Duration = Duration::from_millis(40);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SopProbeOutcome {
    Allowed(Vec<Rect>),
    Denied,
}
const LIMIT: usize = 128 * 1024 * 1024;
static CAPACITY: LazyLock<Arc<crate::byte_budget::Budget>> =
    LazyLock::new(|| crate::byte_budget::Budget::new(LIMIT));
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub hwnd: usize,
    pub pid: u32,
    pub point: [i32; 2],
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid capture geometry frame")
}
impl Request {
    fn encode(self) -> [u8; 20] {
        let mut bytes = [0; 20];
        bytes[..8].copy_from_slice(&(self.hwnd as u64).to_le_bytes());
        bytes[8..12].copy_from_slice(&self.pid.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.point[0].to_le_bytes());
        bytes[16..].copy_from_slice(&self.point[1].to_le_bytes());
        bytes
    }
    fn decode(bytes: [u8; 20]) -> io::Result<Self> {
        let hwnd = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap()))
            .map_err(|_| invalid())?;
        let pid = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        if hwnd == 0 || pid == 0 {
            return Err(invalid());
        }
        Ok(Self {
            hwnd,
            pid,
            point: [
                i32::from_le_bytes(bytes[12..16].try_into().unwrap()),
                i32::from_le_bytes(bytes[16..].try_into().unwrap()),
            ],
        })
    }
}
fn receive(reader: &mut impl Read) -> io::Result<Vec<Rect>> {
    let mut count = [0];
    reader.read_exact(&mut count)?;
    if count[0] as usize > MAX_DEPTH {
        return Err(invalid());
    }
    let mut rects = Vec::with_capacity(count[0] as usize);
    for _ in 0..count[0] {
        let mut rect = [0; 4];
        for value in &mut rect {
            let mut bytes = [0; 4];
            reader.read_exact(&mut bytes)?;
            *value = i32::from_le_bytes(bytes);
        }
        rects.push(rect)
    }
    Ok(rects)
}
pub struct Worker {
    pipe: Pipe,
    child: bounded::Child,
}
impl Worker {
    /// Background owner only. The startup handshake is separate from hit latency.
    pub fn start(stopped: &impl Fn() -> bool) -> io::Result<Self> {
        Self::start_with(" --native-capture-geometry-worker", stopped)
    }
    fn start_with(suffix: &'static str, stopped: &impl Fn() -> bool) -> io::Result<Self> {
        Self::start_at(&std::env::current_exe()?, suffix, stopped)
    }
    #[cfg(feature = "test-support")]
    pub fn start_selector_fixture_for_test() -> io::Result<Self> {
        Self::start_with(" --exact desktop::capture_region::release::element::provider_tests::worker_entry --ignored --nocapture", &|| false)
    }
    #[cfg(feature = "test-support")]
    pub fn start_product_for_test(exe: &std::path::Path) -> io::Result<Self> {
        Self::start_at(exe, " --native-capture-geometry-worker", &|| false)
    }
    fn start_at(
        exe: &std::path::Path,
        suffix: &'static str,
        stopped: &impl Fn() -> bool,
    ) -> io::Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let (mut pipe, endpoint) = Pipe::pair()?;
        let child = bounded::start_at(
            endpoint.into_handle(),
            deadline,
            stopped,
            bounded::Policy {
                suffix,
                maximum: LIMIT,
                pool: &CAPACITY,
                environment: bounded::Environment::SystemRoot,
            },
            exe,
        )?;
        let mut ready = [0; 4];
        pipe.cancellable_io(deadline, child.handle(), stopped)
            .read_exact(&mut ready)?;
        if ready != *b"OCG1" {
            return Err(io::Error::other(windows::core::Error::from_hresult(
                windows::core::HRESULT(i32::from_le_bytes(ready)),
            )));
        }
        Ok(Self { pipe, child })
    }
    pub fn start_sop(stopped: &impl Fn() -> bool) -> io::Result<Self> {
        Self::start_sop_at(
            &std::env::current_exe()?,
            " --native-sop-geometry-worker",
            stopped,
        )
    }
    fn start_sop_at(
        exe: &std::path::Path,
        suffix: &'static str,
        stopped: &impl Fn() -> bool,
    ) -> io::Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let (mut pipe, endpoint) = Pipe::pair()?;
        let child = bounded::start_at(
            endpoint.into_handle(),
            deadline,
            stopped,
            bounded::Policy {
                suffix,
                maximum: LIMIT,
                pool: &CAPACITY,
                environment: bounded::Environment::SystemRoot,
            },
            exe,
        )?;
        let mut ready = [0; 4];
        pipe.cancellable_io(deadline, child.handle(), stopped)
            .read_exact(&mut ready)?;
        if ready != *b"OCS1" {
            return Err(io::Error::other(windows::core::Error::from_hresult(
                windows::core::HRESULT(i32::from_le_bytes(ready)),
            )));
        }
        Ok(Self { pipe, child })
    }
    pub fn sample_sop(
        &mut self,
        request: Request,
        deadline: Instant,
        stopped: &impl Fn() -> bool,
    ) -> io::Result<SopProbeOutcome> {
        let mut channel = self
            .pipe
            .cancellable_io(deadline, self.child.handle(), stopped);
        channel.write_all(&request.encode())?;
        let mut status = [0u8; 1];
        channel.read_exact(&mut status)?;
        if status[0] == 1 {
            return Ok(SopProbeOutcome::Denied);
        }
        if status[0] != 0 {
            return Err(invalid());
        }
        Ok(SopProbeOutcome::Allowed(receive(&mut channel)?))
    }
    pub fn sample(
        &mut self,
        request: Request,
        deadline: Instant,
        stopped: &impl Fn() -> bool,
    ) -> io::Result<Vec<Rect>> {
        let mut channel = self
            .pipe
            .cancellable_io(deadline, self.child.handle(), stopped);
        channel.write_all(&request.encode())?;
        receive(&mut channel)
    }
}
pub fn run_inherited() -> io::Result<()> {
    bounded::require_limits(LIMIT)?;
    let mut pipe = Pipe::adopt(std::io::stdin().as_handle().try_clone_to_owned()?)?;
    let scanner = geometry::Scanner::new().map_err(|e| {
        let _ = pipe
            .io(Some(Instant::now() + BUDGET), None)
            .write_all(&e.code().0.to_le_bytes());
        io::Error::other(e)
    })?;
    pipe.io(Some(Instant::now() + Duration::from_secs(2)), None)
        .write_all(b"OCG1")?;
    loop {
        let mut bytes = [0; 20];
        pipe.io(None, None).read_exact(&mut bytes)?;
        let request = Request::decode(bytes)?;
        let result = scanner.scan(request).unwrap_or_default();
        let mut frame = Vec::with_capacity(1 + 16 * MAX_DEPTH);
        frame.push(result.len() as u8);
        for rect in result {
            for n in rect {
                frame.extend(n.to_le_bytes())
            }
        }
        pipe.io(Some(Instant::now() + BUDGET), None)
            .write_all(&frame)?;
    }
}
/// SOP privacy-strict geometry-only worker: distinguishes `E_ACCESSDENIED`
/// (password control or protected window display affinity) from empty hits.
/// NEVER reads UIA text, name, or value properties.
pub fn run_sop_inherited() -> io::Result<()> {
    bounded::require_limits(LIMIT)?;
    let mut pipe = Pipe::adopt(std::io::stdin().as_handle().try_clone_to_owned()?)?;
    let scanner = geometry::Scanner::new().map_err(|e| {
        let _ = pipe
            .io(Some(Instant::now() + BUDGET), None)
            .write_all(&e.code().0.to_le_bytes());
        io::Error::other(e)
    })?;
    pipe.io(Some(Instant::now() + Duration::from_secs(2)), None)
        .write_all(b"OCS1")?;
    loop {
        let mut bytes = [0; 20];
        pipe.io(None, None).read_exact(&mut bytes)?;
        let request = Request::decode(bytes)?;
        let mut frame = Vec::with_capacity(2 + 16 * MAX_DEPTH);
        match scanner.scan(request) {
            Ok(result) => {
                frame.push(0);
                frame.push(result.len() as u8);
                for rect in result {
                    for n in rect {
                        frame.extend(n.to_le_bytes())
                    }
                }
            }
            // A failed scan is not evidence of a non-password control.
            Err(_) => frame.push(1),
        }
        pipe.io(Some(Instant::now() + BUDGET), None)
            .write_all(&frame)?;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "private geometry worker fixture"]
    fn worker_entry() {
        run_inherited().unwrap();
    }
    #[test]
    #[ignore = "private stalled geometry child"]
    fn stalled_entry() {
        bounded::require_limits(LIMIT).unwrap();
        let mut pipe =
            Pipe::adopt(std::io::stdin().as_handle().try_clone_to_owned().unwrap()).unwrap();
        pipe.io(Some(Instant::now() + Duration::from_secs(2)), None)
            .write_all(b"OCG1")
            .unwrap();
        std::thread::park();
    }
    #[test]
    fn stalled_geometry_child_times_out_and_releases_job_capacity() {
        let mut worker = Worker::start_with(
            " --exact capture_uia_probe::tests::stalled_entry --ignored --nocapture",
            &|| false,
        )
        .unwrap();
        let probe = worker.child.probe().unwrap();
        let deadline = Instant::now() + BUDGET;
        let error = worker
            .sample(
                Request {
                    hwnd: 1,
                    pid: 1,
                    point: [0, 0],
                },
                deadline,
                &|| false,
            )
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        drop(worker);
        assert!(probe.exited());
        assert_eq!(CAPACITY.used(), 0);
    }
    #[test]
    fn owned_offscreen_control_returns_geometry_not_content() {
        use crate::live_source_uia_test_window::Window;
        use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
        let _physical = physical_pixels_for_test();
        let window = Window::new();
        let mut r = RECT::default();
        unsafe { GetWindowRect(GetDlgItem(Some(window.hwnd), 101).unwrap(), &mut r).unwrap() };
        let req = Request {
            hwnd: window.hwnd.0 as usize,
            pid: std::process::id(),
            point: [r.left + 4, r.top + 4],
        };
        let job = std::thread::spawn(move || {
            let mut worker = Worker::start_with(
                " --exact capture_uia_probe::tests::worker_entry --ignored --nocapture",
                &|| false,
            )
            .unwrap();
            // Validate the real geometry protocol independently of the UI deadline.
            let first = worker
                .sample(req, Instant::now() + Duration::from_secs(2), &|| false)
                .unwrap();
            assert!(first.contains(&[r.left, r.top, r.right, r.bottom]));
            worker
                .sample(req, Instant::now() + BUDGET, &|| false)
                .unwrap()
        });
        let watchdog = Instant::now() + Duration::from_secs(6);
        while !job.is_finished() {
            Window::pump();
            assert!(Instant::now() < watchdog);
            std::thread::yield_now();
        }
        assert!(job
            .join()
            .unwrap()
            .contains(&[r.left, r.top, r.right, r.bottom]));
    }
    #[test]
    fn wire_admits_only_bounded_geometry_and_nonzero_target() {
        let q = Request {
            hwnd: 17,
            pid: 7,
            point: [-24, 30],
        };
        assert_eq!(Request::decode(q.encode()).unwrap(), q);
        assert!(Request::decode([0; 20]).is_err());
        assert!(receive(&mut &[17u8][..]).is_err());
        assert!(receive(&mut &[2u8, 0][..]).is_err());
        assert!(receive(&mut &[0u8][..]).unwrap().is_empty());
    }
}
