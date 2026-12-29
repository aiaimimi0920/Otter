//! Bounded HTTP response framing and per-download, payload-only progress.
use std::{
    io::Read,
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DownloadBytes {
    pub(crate) received: usize,
    pub(crate) total: Option<usize>,
}

/// One writer per ZIP, one timer-driven UI reader. No per-chunk event backlog.
#[derive(Default)]
pub(crate) struct DownloadProgress {
    received: AtomicUsize,
    total: AtomicUsize,
}

impl DownloadProgress {
    pub(crate) fn snapshot(&self) -> DownloadBytes {
        // The immutable length is published before the first payload store.
        let received = self.received.load(Ordering::Acquire);
        let total = self.total.load(Ordering::Acquire);
        DownloadBytes {
            received,
            total: (total != 0).then_some(total),
        }
    }
}

pub(super) fn read(
    reader: &mut impl Read,
    max_bytes: usize,
    len: Option<usize>,
    chunked: bool,
    progress: Option<&DownloadProgress>,
) -> Result<Vec<u8>, String> {
    if let Some(len) = len {
        if len > max_bytes || chunked {
            return Err("Invalid response length".into());
        }
        if let Some(progress) = progress {
            // Only the archive has a meter: its release size is also a mandatory
            // final check, not an invented Content-Length for chunked replies.
            if len != max_bytes {
                return Err("Incomplete or cancelled download".into());
            }
            progress.total.store(len, Ordering::Release);
        }
    }
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let size = if chunked {
            let size = chunk_size(reader)?;
            if size == 0 {
                read_crlf(reader)?;
                return Ok(out);
            }
            Some(size)
        } else {
            len
        };
        if size.is_some_and(|size| size > max_bytes - out.len()) {
            return Err("Response exceeds size limit".into());
        }
        // Do not pre-credit or allocate a declared chunk: even one large chunk
        // must report the partial reads actually accepted before cancellation.
        let end = size.map(|size| out.len() + size);
        while end != Some(out.len()) {
            let wanted = end.map_or(buf.len(), |n| (n - out.len()).min(buf.len()));
            let n = reader
                .read(&mut buf[..wanted])
                .map_err(|e| format!("Read body failed: {e}"))?;
            if n == 0 {
                if end.is_some() {
                    return Err("Incomplete response".into());
                }
                break;
            }
            if n > max_bytes - out.len() {
                return Err("Response exceeds size limit".into());
            }
            out.extend_from_slice(&buf[..n]);
            if let Some(progress) = progress {
                progress.received.store(out.len(), Ordering::Release);
            }
        }
        if !chunked {
            return Ok(out);
        }
        read_crlf(reader)?;
    }
}

fn chunk_size(reader: &mut impl Read) -> Result<usize, String> {
    let mut line = [0u8; 128];
    for end in 1..=line.len() {
        reader
            .read_exact(&mut line[end - 1..end])
            .map_err(|e| format!("Chunk header failed: {e}"))?;
        if line[..end].ends_with(b"\r\n") {
            let s = std::str::from_utf8(&line[..end])
                .map_err(|_| "Invalid chunk size")?
                .trim();
            let hex = s.split(';').next().unwrap_or("");
            return usize::from_str_radix(hex, 16).map_err(|_| "Invalid chunk size".into());
        }
    }
    Err("Chunk header too long".into())
}

fn read_crlf(reader: &mut impl Read) -> Result<(), String> {
    let mut crlf = [0u8; 2];
    reader.read_exact(&mut crlf).map_err(|_| "Missing CRLF")?;
    if &crlf != b"\r\n" {
        return Err("Invalid chunk terminator".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "app_updater_body_tests.rs"]
mod tests;
