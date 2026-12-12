//! Process-wide counters for pin measurements; includes COM and allocator caches, not VRAM.
use windows::Win32::{Foundation::HANDLE, System::Threading::GetCurrentProcess};

// PROCESS_MEMORY_COUNTERS_EX: two DWORDs followed by the nine SIZE_T counters.
#[derive(Default)]
#[repr(C)]
pub(super) struct Memory {
    cb: u32,
    faults: u32,
    pub peak_ws: usize,
    ws_and_quotas: [usize; 5],
    pagefile: usize,
    pub peak_commit: usize,
    pub private: usize,
}

pub(super) fn memory() -> Memory {
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(process: HANDLE, counters: *mut Memory, cb: u32) -> i32;
    }
    let cb = std::mem::size_of::<Memory>() as u32;
    let mut counters = Memory {
        cb,
        ..Default::default()
    };
    assert_ne!(
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, cb) },
        0
    );
    counters
}
