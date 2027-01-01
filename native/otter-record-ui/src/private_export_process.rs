//! Some native codec/control helpers live until process exit. Keep their entire
//! lifetime on a private desktop; the parent owns the desktop until child exit.
use std::mem::size_of;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

const BODY_COMPLETED: i32 = 73;

pub fn run(body: impl FnOnce()) {
    let thread = std::thread::current();
    let test = thread.name().unwrap();
    assert!(
        (test.starts_with("record_entry::export_dialog::tests::")
            || test.starts_with("desktop::record_entry::"))
            && test
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b':'))
    );
    unsafe {
        let current = GetThreadDesktop(GetCurrentThreadId()).unwrap();
        let mut name = [0u16; 128];
        GetUserObjectInformationW(
            HANDLE(current.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
        .unwrap();
        let name = String::from_utf16(&name[..name.iter().position(|&x| x == 0).unwrap()]).unwrap();
        let prefix = "Otter.RecordExport.Fixture.";
        if let Some(pid) = name.strip_prefix(prefix) {
            assert!(pid.parse::<u32>().is_ok());
            body();
            // Return a receipt only after the body (including its locals'
            // cleanup) succeeds. libtest itself exits 0 even for zero matches.
            std::process::exit(BODY_COMPLETED);
        }
        let label = format!("{prefix}{}", std::process::id());
        let desktop = CreateDesktopW(
            &HSTRING::from(&label),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            DESKTOP_CREATEWINDOW.0
                | DESKTOP_CREATEMENU.0
                | DESKTOP_READOBJECTS.0
                | DESKTOP_WRITEOBJECTS.0,
            None,
        )
        .unwrap();
        let result = child(label, test);
        CloseDesktop(desktop).expect("close private desktop after child exits");
        assert_eq!(
            result.unwrap(),
            BODY_COMPLETED as u32,
            "private export process did not complete {test}"
        );
    }
}

unsafe fn child(label: String, test: &str) -> windows::core::Result<u32> {
    let exe = HSTRING::from(std::env::current_exe().unwrap().as_os_str());
    let mut command: Vec<u16> =
        format!("\"{}\" --exact {test} --nocapture\0", exe.to_string_lossy())
            .encode_utf16()
            .collect();
    let mut desktop: Vec<u16> = label.encode_utf16().chain([0]).collect();
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        ..Default::default()
    };
    let mut p = PROCESS_INFORMATION::default();
    CreateProcessW(
        &exe,
        Some(PWSTR(command.as_mut_ptr())),
        None,
        None,
        false,
        CREATE_NO_WINDOW,
        None,
        None,
        &si,
        &mut p,
    )?;
    let wait = WaitForSingleObject(p.hProcess, 45_000);
    if wait != WAIT_OBJECT_0 {
        TerminateProcess(p.hProcess, 1)?;
        assert_eq!(WaitForSingleObject(p.hProcess, 5_000), WAIT_OBJECT_0);
    }
    let mut code = 1;
    let result = GetExitCodeProcess(p.hProcess, &mut code);
    CloseHandle(p.hThread)?;
    CloseHandle(p.hProcess)?;
    result.map(|_| code)
}
