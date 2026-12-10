//! Allocation-free walk of container records; a filename or incidental marker is not a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimFormat {
    Gif,
    Webp,
    Apng,
}

impl AnimFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Apng => "png",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gif => "GIF",
            Self::Webp => "WebP",
            Self::Apng => "APNG",
        }
    }
}

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn candidate_header(bytes: &[u8]) -> bool {
    bytes.starts_with(PNG)
        || matches!(bytes.get(..6), Some(b"GIF87a" | b"GIF89a"))
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

pub fn sniff_animated(bytes: &[u8]) -> Option<AnimFormat> {
    if bytes.starts_with(PNG) {
        apng(bytes).map(|_| AnimFormat::Apng)
    } else if matches!(bytes.get(..6), Some(b"GIF87a" | b"GIF89a")) {
        let mut frames = 0;
        gif_records(bytes, |_| {
            frames += 1;
            frames < 2
        })?;
        (frames >= 2).then_some(AnimFormat::Gif)
    } else {
        webp(bytes).map(|_| AnimFormat::Webp)
    }
}

pub(crate) fn apng(bytes: &[u8]) -> Option<u32> {
    let mut chunks = bytes.strip_prefix(PNG)?;
    let mut count = None;
    loop {
        let len = u32::from_be_bytes(chunks.get(..4)?.try_into().ok()?) as usize;
        let kind = chunks.get(4..8)?;
        if kind == b"IDAT" {
            return count;
        }
        let body = chunks.get(8..8usize.checked_add(len)?)?;
        if kind == b"acTL" && len == 8 && count.is_none() {
            let frames = u32::from_be_bytes(body[..4].try_into().ok()?);
            count = (frames >= 2).then_some(frames);
        }
        if kind == b"IEND" {
            return None;
        }
        chunks = chunks.get(12usize.checked_add(len)?..)?;
    }
}

fn webp(bytes: &[u8]) -> Option<()> {
    let riff = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let mut chunks = bytes.get(12..riff.checked_add(8)?)?;
    let (mut extended, mut animation, mut frames) = (false, false, 0);
    while !chunks.is_empty() {
        let kind = chunks.get(..4)?;
        let len = u32::from_le_bytes(chunks.get(4..8)?.try_into().ok()?) as usize;
        let body = chunks.get(8..8usize.checked_add(len)?)?;
        match kind {
            b"VP8X" if len == 10 => extended = body[0] & 2 != 0,
            b"ANIM" if extended && len == 6 => animation = true,
            b"ANMF" if animation && len >= 32 => frames += 1,
            _ => {}
        }
        if frames == 2 {
            return Some(());
        }
        chunks = chunks.get(8usize.checked_add(len)?.checked_add(len & 1)?..)?;
    }
    None
}

#[derive(Clone, Copy, Default)]
pub(crate) struct GifFrame {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    pub delay: u32,
    pub dispose: u8,
    pub transparent: Option<u8>,
}

pub(crate) fn gif_size(bytes: &[u8]) -> Option<[u32; 2]> {
    Some([le16(bytes.get(6..8)?), le16(bytes.get(8..10)?)])
}

fn le16(bytes: &[u8]) -> u32 {
    u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn table_size(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        6 << (flags & 7)
    }
}

fn skip_subblocks(mut bytes: &[u8]) -> Option<&[u8]> {
    loop {
        let (&len, rest) = bytes.split_first()?;
        bytes = rest.get(len as usize..)?;
        if len == 0 {
            return Some(bytes);
        }
    }
}

pub(crate) fn gif_records(bytes: &[u8], mut frame: impl FnMut(GifFrame) -> bool) -> Option<()> {
    let mut cursor = bytes.get(13 + table_size(*bytes.get(10)?)..)?;
    let mut control = GifFrame::default();
    loop {
        match *cursor.first()? {
            0x3b => return Some(()),
            0x21 => {
                let label = *cursor.get(1)?;
                cursor = cursor.get(2..)?;
                if label == 0xf9 {
                    if cursor.first() != Some(&4) || cursor.get(5) != Some(&0) {
                        return None;
                    }
                    let flags = cursor[1];
                    control.dispose = (flags >> 2) & 7;
                    control.delay = le16(&cursor[2..4]) * 10;
                    control.transparent = (flags & 1 != 0).then_some(cursor[4]);
                } else if label == 0x01 {
                    // Plain text is a graphic rendering block and consumes the pending GCE.
                    control = GifFrame::default();
                }
                cursor = skip_subblocks(cursor)?;
            }
            0x2c => {
                let desc = cursor.get(1..10)?;
                control.origin = [le16(&desc[..2]), le16(&desc[2..4])];
                control.size = [le16(&desc[4..6]), le16(&desc[6..8])];
                cursor = skip_subblocks(cursor.get(11 + table_size(desc[8])..)?)?;
                if !frame(std::mem::take(&mut control)) {
                    return Some(());
                }
            }
            _ => return None,
        }
    }
}
