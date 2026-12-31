//! Actual Job-child fault responses pass through the production receive chain without user-configuration reads or fabricated success.
use super::*;
use std::os::windows::io::{AsHandle, AsRawHandle};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;

#[test]
fn surface_webp_bad_wire_and_failed_child_never_publish_and_always_reap() {
    for mode in 0..=8u8 {
        let mut bytes = Image::webp_for_test();
        // Bounded unknown RIFF chunks carry only fixture modes without extending production launch arguments or protocols.
        bytes.extend_from_slice(b"TEST\x02\0\0\0");
        bytes.extend_from_slice(&[mode, 0]);
        let len = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&len.to_le_bytes());
        let mut process_handle = None;
        let result = run_with(&bytes, &|| false, |endpoint, deadline| {
            let child = process::start(
                endpoint,
                deadline,
                &|| false,
                " --exact image_decode::surface::webp::wire_tests::webp_fault_child --ignored --nocapture",
            )?;
            process_handle = Some(child.handle().try_clone_to_owned()?);
            Ok(child)
        });
        assert_eq!(result.is_ok(), mode == 0, "fault mode {mode}");
        if mode == 2 {
            let error = result.as_ref().err().expect("wrong dimensions rejected");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(error.to_string(), "Invalid image worker response");
        }
        if let Ok(image) = result {
            assert_eq!(&*image.pixels, &[0, 0, 255, 255, 0, 128, 0, 128]);
        }
        let handle = process_handle.expect("child was launched");
        assert_eq!(
            unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) },
            WAIT_OBJECT_0,
            "unreaped child for fault mode {mode}"
        );
    }
}

#[test]
#[ignore = "private malformed wire peer invoked by bounded parent test"]
fn webp_fault_child() {
    std::process::exit(fault_reply().unwrap_or(1));
}

fn fault_reply() -> io::Result<i32> {
    let mut pipe = Pipe::adopt(std::io::stdin().as_handle().try_clone_to_owned()?)?;
    let mut channel = pipe.io(Some(Instant::now() + Duration::from_secs(5)), None);
    let mut request = [0; 8];
    channel.read_exact(&mut request)?;
    let len = u32::from_le_bytes(request[4..].try_into().unwrap()) as usize;
    if &request[..4] != b"OWI1" || !(2..=1024).contains(&len) {
        return Err(invalid());
    }
    let mut bytes = vec![0; len];
    channel.read_exact(&mut bytes)?;
    let mode = bytes[len - 2];
    if mode == 8 {
        // Abnormal exit after consuming the request but before sending a response.
        return Ok(9);
    }
    let mut response = b"OWP1".to_vec();
    for n in [2u32, 1, 8] {
        response.extend_from_slice(&n.to_le_bytes());
    }
    response.extend_from_slice(&[0, 0, 255, 255, 0, 128, 0, 128]);
    match mode {
        1 => response[0] = b'X',
        2 => {
            // Valid framing with all 12 bytes; only the preflight dimensions disagree.
            response[4..8].copy_from_slice(&3u32.to_le_bytes());
            response[12..16].copy_from_slice(&12u32.to_le_bytes());
            response.extend_from_slice(&[0; 4]);
        }
        3 => response[12..16].copy_from_slice(&12u32.to_le_bytes()),
        4 => response.truncate(7),
        5 => response.truncate(20),
        6 => response.push(0),
        _ => {}
    }
    channel.write_all(&response)?;
    // Complete valid output still cannot hide a child's nonzero exit.
    Ok(if mode == 7 { 9 } else { 0 })
}
