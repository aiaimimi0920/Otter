//! Seekable COM view over an exclusive, caller-owned staging file. All clones
//! share one quota, but have independent logical positions. No path fallback.
use std::{
    ffi::c_void,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    sync::{Arc, Mutex},
};
use windows::{
    core::{implement, Error, Ref, Result, HRESULT},
    Storage::Streams::IRandomAccessStream,
    Win32::{
        Foundation::*,
        Media::MediaFoundation::*,
        System::{Com::*, WinRT::*},
    },
};
fn io(e: std::io::Error) -> Error {
    Error::new(
        e.raw_os_error()
            .map_or(E_FAIL, |n| HRESULT::from_win32(n as u32)),
        e.to_string(),
    )
}
#[implement(IStream)]
struct Disk {
    file: Arc<Mutex<File>>,
    pos: Mutex<u64>,
    limit: u64,
}
pub(super) fn stream(file: &File, limit: u64) -> Result<IMFByteStream> {
    if !(1..=crate::record_webp::MAX_RECORD_BYTES).contains(&limit)
        || file.metadata().map_err(io)?.len() != 0
    {
        return Err(E_INVALIDARG.into());
    }
    let s: IStream = Disk {
        file: Arc::new(Mutex::new(file.try_clone().map_err(io)?)),
        pos: Mutex::new(0),
        limit,
    }
    .into();
    unsafe {
        let random: IRandomAccessStream = CreateRandomAccessStreamOverStream(&s, BSOS_DEFAULT)?;
        MFCreateMFByteStreamOnStreamEx(&random)
    }
}
impl Disk_Impl {
    fn access<T>(&self, f: impl FnOnce(&mut File, &mut u64) -> Result<T>) -> Result<T> {
        let mut pos = self.pos.lock().map_err(|_| Error::from(E_FAIL))?;
        let mut file = self.file.lock().map_err(|_| Error::from(E_FAIL))?;
        f(&mut file, &mut pos)
    }
}
impl ISequentialStream_Impl for Disk_Impl {
    fn Read(&self, p: *mut c_void, n: u32, count: *mut u32) -> HRESULT {
        unsafe {
            if !count.is_null() {
                *count = 0;
            }
        }
        if n == 0 {
            return S_OK;
        }
        if p.is_null() {
            return E_POINTER;
        }
        match self.access(|file, pos| {
            let buf = unsafe { std::slice::from_raw_parts_mut(p.cast::<u8>(), n as usize) };
            file.seek(SeekFrom::Start(*pos)).map_err(io)?;
            let k = file.read(buf).map_err(io)?;
            *pos += k as u64;
            Ok(k as u32)
        }) {
            Ok(k) => {
                unsafe {
                    if !count.is_null() {
                        *count = k
                    }
                };
                if k == n {
                    S_OK
                } else {
                    S_FALSE
                }
            }
            Err(e) => e.code(),
        }
    }
    fn Write(&self, p: *const c_void, n: u32, count: *mut u32) -> HRESULT {
        unsafe {
            if !count.is_null() {
                *count = 0;
            }
        }
        if n == 0 {
            return S_OK;
        }
        if p.is_null() {
            return E_POINTER;
        }
        match self.access(|file, pos| {
            if u64::from(n) > self.limit - *pos {
                return Err(STG_E_MEDIUMFULL.into());
            }
            let buf = unsafe { std::slice::from_raw_parts(p.cast::<u8>(), n as usize) };
            file.seek(SeekFrom::Start(*pos)).map_err(io)?;
            file.write_all(buf).map_err(io)?;
            *pos += u64::from(n);
            Ok(())
        }) {
            Ok(()) => {
                unsafe {
                    if !count.is_null() {
                        *count = n
                    }
                };
                S_OK
            }
            Err(e) => e.code(),
        }
    }
}
impl IStream_Impl for Disk_Impl {
    fn Seek(&self, offset: i64, origin: STREAM_SEEK, out: *mut u64) -> Result<()> {
        self.access(|f, pos| {
            let base = match origin {
                STREAM_SEEK_SET => 0,
                STREAM_SEEK_CUR => *pos,
                STREAM_SEEK_END => f.metadata().map_err(io)?.len(),
                _ => return Err(E_INVALIDARG.into()),
            };
            *pos = base
                .checked_add_signed(offset)
                .filter(|&v| v <= self.limit)
                .ok_or(STG_E_INVALIDFUNCTION)?;
            unsafe {
                if !out.is_null() {
                    *out = *pos
                }
            }
            Ok(())
        })
    }
    fn SetSize(&self, n: u64) -> Result<()> {
        if n > self.limit {
            return Err(STG_E_MEDIUMFULL.into());
        }
        self.access(|f, _| f.set_len(n).map_err(io))
    }
    fn Stat(&self, out: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        self.access(|f, _| {
            unsafe {
                out.write(STATSTG {
                    r#type: STGTY_STREAM.0 as u32,
                    grfMode: STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                    cbSize: f.metadata().map_err(io)?.len(),
                    ..Default::default()
                })
            };
            Ok(())
        })
    }
    fn Clone(&self) -> Result<IStream> {
        Ok(Disk {
            file: self.file.clone(),
            limit: self.limit,
            pos: Mutex::new(*self.pos.lock().map_err(|_| Error::from(E_FAIL))?),
        }
        .into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        self.access(|f, _| f.flush().map_err(io))
    }
    fn Revert(&self) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn CopyTo(&self, _: Ref<'_, IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
