//! Direct, new-file-only PNG export. The recording worker stages pixels; only
//! the live dialog receiving its own completion can publish the staged file.
use crate::{
    long_capture::{job::Publish, PanoramicSession},
    session_file_write::Staged,
};
use std::{
    ffi::OsString,
    io::{self, Write},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};
use windows::{
    core::{w, PWSTR},
    Win32::{Foundation::HWND, UI::Controls::Dialogs::*},
};

pub(super) unsafe fn choose(owner: HWND) -> io::Result<Option<PathBuf>> {
    let mut name = vec![0u16; 32768];
    for (dst, c) in name.iter_mut().zip("Otter.png".encode_utf16()) {
        *dst = c;
    }
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrFilter: w!("PNG\0*.png\0\0"),
        lpstrDefExt: w!("png"),
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !GetSaveFileNameW(&mut options).as_bool() {
        let code = CommDlgExtendedError();
        if code != COMMON_DLG_ERRORS(0) {
            return Err(io::Error::other(format!("GetSaveFileNameW: {}", code.0)));
        }
        return Ok(None);
    }
    let end = name
        .iter()
        .position(|&c| c == 0)
        .ok_or_else(|| io::Error::other("Invalid PNG path"))?;
    Ok(Some(PathBuf::from(OsString::from_wide(&name[..end]))))
}

pub(super) fn prepare(
    path: &Path,
    session: &PanoramicSession,
    cancel: &Arc<AtomicBool>,
) -> Result<Publish, String> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    {
        return Err("PNG (.png)".into());
    }
    // Avoid expensive rasterization for an occupied name. commit_new remains
    // authoritative if another writer publishes after this worker-side check.
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists).to_string());
    }
    let plan = session.raster(cancel).map_err(|e| format!("{e:?}"))?;
    let (w, h) = plan.dimensions();
    let staged = Staged::prepare_stream(path, cancel, |file, cancel| {
        let mut encoder = png::Encoder::new(file, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        let mut stream = writer.stream_writer().map_err(io::Error::other)?;
        plan.rows(cancel, |line| {
            for p in line.chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            stream.write_all(line)
        })
        .map_err(|e| io::Error::other(format!("{e:?}")))??;
        stream.finish().map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)
    })
    .map_err(|e| e.to_string())?;
    // Keep the recording's cancellation fence even after receipt consumption.
    let cancel = Arc::clone(cancel);
    Ok(Box::new(move || {
        staged
            .commit_new(&cancel)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;
    use crate::long_capture::{Frame, OutputTarget};
    use std::{fs, io::Cursor, sync::atomic::Ordering};

    #[test]
    fn long_capture_png_roundtrip_cancel_and_no_clobber() {
        let root = crate::test_temp_root().join(format!(
            "otter-stream-{:?}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("长截图.png");
        let cancel = Arc::new(AtomicBool::new(false));
        let bytes: Vec<_> = (0..512 * 291)
            .flat_map(|i| [i as u8, (i / 23) as u8, (i / 512) as u8, 0])
            .collect();
        let session = PanoramicSession::new(
            Frame::new(512, 291, bytes.into()).unwrap(),
            Default::default(),
            OutputTarget::Capture,
        )
        .unwrap();
        let mut expected = session.compose(&cancel).unwrap().pixels.to_vec();
        for p in expected.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        assert!(prepare(&path.with_extension("jpg"), &session, &cancel).is_err());
        assert!(prepare(&root.join("missing/x.png"), &session, &cancel).is_err());
        drop(prepare(&path, &session, &cancel).unwrap());
        let late = prepare(&path, &session, &cancel).unwrap();
        cancel.store(true, Ordering::Release);
        assert!(late().is_err());
        assert!(prepare(&path, &session, &cancel).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        cancel.store(false, Ordering::Release);
        let publish = prepare(&path, &session, &cancel).unwrap();
        let race = prepare(&path, &session, &cancel).unwrap();
        assert!(!path.exists());
        publish().unwrap();
        let original = fs::read(&path).unwrap();
        let mut reader = png::Decoder::new(Cursor::new(&original))
            .read_info()
            .unwrap();
        let mut actual = vec![0; expected.len()];
        let info = reader.next_frame(&mut actual).unwrap();
        assert_eq!((info.width, info.height), (512, 291));
        assert_eq!(actual, expected);
        assert!(prepare(&path, &session, &cancel).is_err());
        assert!(race().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
