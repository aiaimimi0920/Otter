//! Cancellable offline guide writers. Publication is the last fallible operation. A failed
//! export owns only its private staging files and never recursively removes a user directory.
use super::*;
use crate::session_file_write::Staged;
use otter_core::sop_export_text::{export_markdown, write_single_html};
use std::io::{self, Write};
use windows::Win32::{
    Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH},
    System::Com::CoCreateGuid,
};

fn io_error(err: io::Error, cancel: &AtomicBool) -> Error {
    if cancel.load(Ordering::Acquire) {
        return HRESULT::from_win32(ERROR_CANCELLED.0).into();
    }
    if err.kind() == io::ErrorKind::OutOfMemory {
        return E_OUTOFMEMORY.into();
    }
    err.raw_os_error()
        .map(|n| HRESULT::from_win32(n as u32))
        .unwrap_or(E_FAIL)
        .into()
}

fn publish(src: &Path, dest: &Path, replace: bool, cancel: &AtomicBool) -> Result<()> {
    let src = HSTRING::from(src.as_os_str());
    let dest = HSTRING::from(dest.as_os_str());
    let mut flags = MOVEFILE_WRITE_THROUGH;
    if replace {
        flags |= MOVEFILE_REPLACE_EXISTING;
    }
    check(cancel)?;
    unsafe { MoveFileExW(&src, &dest, flags) }
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

/// Hold all staged files until the UI thread has rechecked the live sharing policy.
/// Dropping a cancelled or outdated result rolls back the staged files without publishing.
pub(in crate::desktop) struct Pending(Box<dyn FnOnce(&AtomicBool) -> Result<()> + Send>);
impl Pending {
    pub(in crate::desktop) fn commit(self, cancel: &AtomicBool) -> Result<()> {
        (self.0)(cancel)
    }
}

/// Only confirmed file destinations and the private capture being redacted may be replaced.
pub(super) fn write(
    dest: &Path,
    cancel: &AtomicBool,
    encode: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> Result<Pending> {
    check(cancel)?;
    let parent = dest.parent().ok_or(E_INVALIDARG)?;
    let path = parent.join(format!(".otter-{:?}.tmp", unsafe { CoCreateGuid()? }));
    let file = fs::File::create_new(&path).map_err(|e| io_error(e, cancel))?;
    let mut owned = Temporary(path);
    let mut file = file;
    encode(&mut file)
        .and_then(|_| file.sync_all())
        .map_err(|e| io_error(e, cancel))?;
    drop(file);
    check(cancel)?;
    let dest = dest.to_owned();
    Ok(Pending(Box::new(move |stop| {
        publish(&owned.0, &dest, true, stop)?;
        owned.0.clear();
        Ok(())
    })))
}

pub(super) fn png(dest: &Path, image: &Image, cancel: &AtomicBool) -> Result<Pending> {
    if otter_core::viewport::checked_image_bytes(image.width, image.height)
        != Some(image.pixels.len())
    {
        return Err(E_INVALIDARG.into());
    }
    let stride = image.width as usize * 4;
    let _lease = pixels::reserve(stride).ok_or(E_OUTOFMEMORY)?;
    write(dest, cancel, |file| {
        let mut encoder = png::Encoder::new(file, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        let mut stream = writer.stream_writer().map_err(io::Error::other)?;
        let mut rgba = vec![0; stride];
        for row in image.pixels.chunks_exact(stride) {
            if cancel.load(Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            otter_core::pixel_alpha::unpremultiply_pbgra_to_rgba_row(row, &mut rgba);
            stream.write_all(&rgba)?;
        }
        stream.finish().map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)
    })
}

pub(super) fn html(
    dest: &Path,
    doc: &SopDocument,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Pending> {
    let mut remaining = 64usize << 20;
    write(dest, cancel, |file| {
        write_single_html(file, doc, crate::ui_text::current_language(), |i| {
            let image = render(dir, &doc.steps[i], i + 1, None, cancel)
                .ok_or(io::ErrorKind::InvalidData)?;
            let png =
                crate::capture_history::originals::encode_png(&image).map_err(io::Error::other)?;
            remaining = remaining
                .checked_sub(png.len())
                .ok_or(io::ErrorKind::OutOfMemory)?;
            Ok(png)
        })
    })
}

// Never open, merge into or replace an existing `assets` tree. The final guide is staged
// separately, so publishing the directory and then the .md leaves no visible broken links.
struct Assets {
    dir: PathBuf,
    count: usize,
    committed: bool,
}
impl Assets {
    fn path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("step-{n:02}.png"))
    }
    fn commit(mut self, assets: PathBuf, guide: Staged, stop: &AtomicBool) -> Result<()> {
        publish(&self.dir, &assets, false, stop)?;
        // Until the guide is visible, rollback owns the directory at its new path.
        self.dir = assets;
        guide.commit_new(stop).map_err(|e| io_error(e, stop))?;
        self.committed = true;
        Ok(())
    }
}
impl Drop for Assets {
    fn drop(&mut self) {
        if self.committed
            || !fs::symlink_metadata(&self.dir).is_ok_and(|m| {
                m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
            })
        {
            return;
        }
        for n in 1..=self.count {
            let _ = fs::remove_file(self.path(n));
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

pub(super) fn markdown(
    folder: &Path,
    doc: &SopDocument,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Pending> {
    let guide = folder.join("guide.md");
    let assets = folder.join("assets");
    for path in [&guide, &assets] {
        match fs::symlink_metadata(path) {
            Ok(_) => return Err(HRESULT::from_win32(ERROR_ALREADY_EXISTS.0).into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(io_error(e, cancel)),
        }
    }
    let guide = Staged::prepare_stream(&guide, cancel, |file, _| {
        file.write_all(export_markdown(doc).as_bytes())
    })
    .map_err(|e| io_error(e, cancel))?;
    let work = folder.join(format!(".otter-assets-{:?}", unsafe { CoCreateGuid()? }));
    fs::create_dir(&work).map_err(|e| io_error(e, cancel))?;
    let mut staged = Assets {
        dir: work,
        count: 0,
        committed: false,
    };
    for (idx, step) in doc.steps.iter().enumerate() {
        check(cancel)?;
        let Some(image) = render(dir, step, idx + 1, None, cancel) else {
            check(cancel)?;
            return Err(E_FAIL.into());
        };
        let bytes = crate::capture_history::originals::encode_png(&image).map_err(|_| E_FAIL)?;
        Staged::prepare_bytes(&staged.path(idx + 1), bytes, cancel)
            .and_then(|file| file.commit_new(cancel))
            .map_err(|e| io_error(e, cancel))?;
        staged.count += 1;
    }
    Ok(Pending(Box::new(move |stop| {
        staged.commit(assets, guide, stop)
    })))
}
