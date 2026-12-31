//! Brand icon handles decoded from the executable's PE `.rsrc` icon group: bounded directory validation,
//! downscale-first frame selection, and handles released after all windows using them close.
use windows::core::{Error, Result, PCWSTR};
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Foundation::{E_INVALIDARG, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::*;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
use windows::Win32::UI::WindowsAndMessaging::WM_GETICON;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, SendMessageW, HICON, ICON_BIG, ICON_SMALL,
    LR_DEFAULTCOLOR, RT_GROUP_ICON, RT_ICON, WM_SETICON,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

const ICON_GROUP_ID: usize = 1;
const LIMIT: usize = 4 * 1024 * 1024;

fn group_entry(group: &[u8], desired: u32) -> Option<(usize, usize)> {
    if group.len() < 6
        || group.len() > LIMIT
        || group[..4] != [0, 0, 1, 0]
        || !(1..=256).contains(&desired)
    {
        return None;
    }
    let count = u16::from_le_bytes([group[4], group[5]]) as usize;
    if !(1..=256).contains(&count) {
        return None;
    }
    let end = 6 + count * 14;
    if group.len() != end {
        return None;
    }
    let mut best = None;
    for entry in group[6..end].chunks_exact(14) {
        let width = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let height = if entry[1] == 0 { 256 } else { entry[1] as u32 };
        let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let id = u16::from_le_bytes([entry[12], entry[13]]) as usize;
        if entry[3] != 0 || id == 0 || length == 0 || length > LIMIT {
            return None;
        }
        // Prefer a sufficiently large frame and downscale; do not upscale high-resolution assets into blurry icons.
        let score = (
            width < desired || height < desired,
            width.abs_diff(desired) + height.abs_diff(desired),
        );
        if best.as_ref().is_none_or(|(old, _)| score < *old) {
            best = Some((score, (id, length)));
        }
    }
    best.map(|(_, target)| target)
}

unsafe fn module_resource<'a>(module: HMODULE, kind: PCWSTR, id: usize) -> Option<&'a [u8]> {
    if module.is_invalid() || id == 0 || id > u16::MAX as usize {
        return None;
    }
    let entry = FindResourceW(Some(module), PCWSTR(std::ptr::without_provenance(id)), kind);
    if entry.is_invalid() {
        return None;
    }
    let length = SizeofResource(Some(module), entry) as usize;
    if length == 0 || length > LIMIT {
        return None;
    }
    let loaded = LoadResource(Some(module), entry).ok()?;
    let data = LockResource(loaded);
    if data.is_null() {
        return None;
    }
    Some(std::slice::from_raw_parts(data.cast::<u8>(), length))
}

unsafe fn select_module_frame<'a>(module: HMODULE, desired: u32) -> Option<&'a [u8]> {
    let group = module_resource(module, RT_GROUP_ICON, ICON_GROUP_ID)?;
    let (id, expected_len) = group_entry(group, desired)?;
    let bytes = module_resource(module, RT_ICON, id)?;
    (bytes.len() == expected_len).then_some(bytes)
}

#[cold]
#[inline(never)]
unsafe fn create_unaligned_icon(bytes: &[u8], size: u32) -> Result<HICON> {
    let mut aligned = vec![0u32; bytes.len().div_ceil(4)];
    let data = std::slice::from_raw_parts_mut(aligned.as_mut_ptr().cast::<u8>(), bytes.len());
    data.copy_from_slice(bytes);
    CreateIconFromResourceEx(
        data,
        true,
        0x00030000,
        size as i32,
        size as i32,
        LR_DEFAULTCOLOR,
    )
}

struct Owned(HICON);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}
impl Owned {
    #[inline(never)]
    fn new(size: u32) -> Result<Self> {
        unsafe {
            let module = GetModuleHandleW(None)?;
            let bytes = select_module_frame(module, size)
                .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid embedded icon"))?;
            // PE .rsrc RT_ICON payloads are 8-byte aligned; fall back to an aligned buffer only if misaligned.
            let icon = if (bytes.as_ptr() as usize) & 3 == 0 {
                CreateIconFromResourceEx(
                    bytes,
                    true,
                    0x00030000,
                    size as i32,
                    size as i32,
                    LR_DEFAULTCOLOR,
                )?
            } else {
                create_unaligned_icon(bytes, size)?
            };
            Ok(Self(icon))
        }
    }
}
pub(super) struct Icons {
    small: Owned,
    big: Owned,
}
impl Icons {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            small: Owned::new(16)?,
            big: Owned::new(32)?,
        })
    }
    pub(super) unsafe fn attach(&self, hwnd: HWND) {
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(self.small.0 .0 as isize)),
        );
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(self.big.0 .0 as isize)),
        );
    }
    #[cfg(any(test, debug_assertions, feature = "smoke-test"))]
    pub(super) unsafe fn verify(&self, hwnd: HWND) -> Result<()> {
        for (kind, icon) in [(ICON_SMALL, self.small.0), (ICON_BIG, self.big.0)] {
            if SendMessageW(hwnd, WM_GETICON, Some(WPARAM(kind as usize)), None).0
                != icon.0 as isize
            {
                return Err(Error::new(E_FAIL, "Window icon binding mismatch"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ico_reference_frame(bytes: &[u8], desired: u32) -> &[u8] {
        assert_eq!(&bytes[..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let end = 6 + count * 16;
        bytes[6..end]
            .chunks_exact(16)
            .map(|entry| {
                let w = if entry[0] == 0 { 256 } else { entry[0] as u32 };
                let h = if entry[1] == 0 { 256 } else { entry[1] as u32 };
                let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
                let off = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
                let score = (
                    w < desired || h < desired,
                    w.abs_diff(desired) + h.abs_diff(desired),
                );
                (score, &bytes[off..off + len])
            })
            .min_by_key(|(score, _)| *score)
            .unwrap()
            .1
    }

    #[test]
    fn embedded_directory_is_bounded_and_rejects_truncation_and_bad_offsets() {
        let module = unsafe { GetModuleHandleW(None).unwrap() };
        let group = unsafe { module_resource(module, RT_GROUP_ICON, ICON_GROUP_ID) }.unwrap();
        assert!(group_entry(group, 16).is_some());
        assert!(group_entry(group, 256).is_some());
        for length in 0..group.len() {
            assert!(group_entry(&group[..length], 32).is_none());
        }
        let mut trailing = group.to_vec();
        trailing.push(0);
        assert!(group_entry(&trailing, 32).is_none());
        for bad_len in [0u32, (LIMIT as u32) + 1, u32::MAX] {
            let mut bytes = group.to_vec();
            bytes[14..18].copy_from_slice(&bad_len.to_le_bytes());
            assert!(group_entry(&bytes, 32).is_none());
        }
        let mut zero_id = group.to_vec();
        zero_id[18..20].copy_from_slice(&0u16.to_le_bytes());
        assert!(group_entry(&zero_id, 32).is_none());
        let mut bad_reserved = group.to_vec();
        bad_reserved[9] = 1;
        assert!(group_entry(&bad_reserved, 32).is_none());
        assert!(group_entry(group, 0).is_none());
        assert!(group_entry(group, 257).is_none());
        unsafe {
            assert!(module_resource(module, RT_ICON, 0).is_none());
            assert!(module_resource(module, RT_ICON, usize::from(u16::MAX) + 1).is_none());
            assert!(module_resource(module, RT_ICON, usize::from(u16::MAX)).is_none());
        }
    }

    #[test]
    fn native_decoder_creates_requested_sizes_and_owned_handles() {
        use windows::Win32::Graphics::Gdi::*;
        const SOURCE: &[u8] = include_bytes!("../../assets/branding/icon.ico");
        unsafe {
            let module = GetModuleHandleW(None).unwrap();
            for size in [16, 24, 32, 48, 64, 256] {
                let rsrc_bytes = select_module_frame(module, size).unwrap();
                assert_eq!(rsrc_bytes, ico_reference_frame(SOURCE, size));
                let icon = Owned::new(size).unwrap();
                let mut info = ICONINFO::default();
                GetIconInfo(icon.0, &mut info).unwrap();
                let mut bitmap = BITMAP::default();
                let result = GetObjectW(
                    info.hbmColor.into(),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some((&mut bitmap as *mut BITMAP).cast()),
                );
                let _ = DeleteObject(info.hbmColor.into());
                let _ = DeleteObject(info.hbmMask.into());
                assert_ne!(result, 0);
                assert_eq!(
                    (bitmap.bmWidth, bitmap.bmHeight),
                    (size as i32, size as i32)
                );
            }
            let frame32 = select_module_frame(module, 32).unwrap();
            let mut unaligned = vec![0u8; frame32.len() + 1];
            unaligned[1..].copy_from_slice(frame32);
            let fallback = Owned(create_unaligned_icon(&unaligned[1..], 32).unwrap());
            assert!(!fallback.0.is_invalid());
        }
    }
}
