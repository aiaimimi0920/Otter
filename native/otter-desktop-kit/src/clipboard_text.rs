//! Bounded UTF-16 staging for explicit text copy; reuse clipboard memory budgets and ownership transfer.
use crate::clipboard_base::*;
use crate::win_prelude::foundation::*;
use windows::core::{Error, Result};
#[cfg(test)]
use windows::Win32::System::Memory::GlobalLock;
fn units(text: &str) -> Result<Vec<u16>> {
    bounded_units(text, 65536, 256 * 1024, false)
}
fn bounded_units(text: &str, limit: usize, bytes: usize, empty: bool) -> Result<Vec<u16>> {
    if (!empty && text.is_empty())
        || text.len() > bytes
        || text.contains('\0')
        || text.encode_utf16().count() > limit
    {
        return Err(Error::new(E_INVALIDARG, "Invalid clipboard selection text"));
    }
    let mut output = Vec::with_capacity(text.len().min(limit) + 1);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            output.extend([13, 10]);
        } else {
            let mut buffer = [0; 2];
            output.extend_from_slice(ch.encode_utf16(&mut buffer));
        }
    }
    output.push(0);
    Ok(output)
}
unsafe fn prepare_text(text: &str) -> Result<Prepared> {
    prepare_units(units(text)?)
}
pub unsafe fn prepare_units(units: Vec<u16>) -> Result<Prepared> {
    prepare(units.len() * 2, |bytes| {
        for (destination, unit) in bytes.chunks_exact_mut(2).zip(units) {
            destination.copy_from_slice(&unit.to_le_bytes());
        }
        Ok(())
    })
}
pub unsafe fn copy_checked(owner: HWND, text: &str, current: impl FnOnce() -> bool) -> Result<()> {
    let prepared = prepare_text(text)?;
    publish(owner, prepared, current, || true)
}
pub unsafe fn copy_palette_checked(
    owner: HWND,
    text: &str,
    current: impl Fn() -> bool,
) -> Result<()> {
    let units = units(text)?;
    #[cfg(any(test, feature = "test-support"))]
    if CAPTURE.with(|capture| capture.borrow().is_some()) {
        require_current(&current)?;
        require_current(&current)?;
        CAPTURE.with(|capture| capture.borrow_mut().as_mut().unwrap().push(units));
        return Ok(());
    }
    publish(owner, prepare_units(units)?, &current, &current)
}
pub unsafe fn copy_full_checked(
    owner: HWND,
    text: &str,
    current: impl FnOnce() -> bool,
) -> Result<()> {
    // Full-text entry does not use extension-command truncation; explicitly reject oversized/invalid text before touching the original clipboard.
    let prepared = prepare_units(full_units(text)?)?;
    publish(owner, prepared, current, || true)
}
pub fn full_units(text: &str) -> Result<Vec<u16>> {
    bounded_units(text, 20 * 1024 * 1024, 20 * 1024 * 1024, false)
}
pub unsafe fn copy_extension_checked(
    owner: HWND,
    text: &str,
    current: impl FnOnce() -> bool,
) -> Result<()> {
    copy_extension_guarded(owner, text, current, || true)
}
pub unsafe fn copy_extension_guarded(
    owner: HWND,
    text: &str,
    before: impl FnOnce() -> bool,
    after: impl FnOnce() -> bool,
) -> Result<()> {
    // Baseline extension copy truncates at 1 Mi UTF-16 characters; preserve complete Unicode scalars without splitting surrogate pairs.
    let mut count = 0;
    let end = text
        .char_indices()
        .find_map(|(i, c)| {
            count += c.len_utf16();
            (count > 1_048_576).then_some(i)
        })
        .unwrap_or(text.len());
    let units = bounded_units(&text[..end], 1_048_576, 4 * 1024 * 1024, true)?;
    #[cfg(any(test, feature = "test-support"))]
    if CAPTURE.with(|capture| capture.borrow().is_some()) {
        return transfer_guarded(
            before,
            after,
            || Ok(()),
            || {
                CAPTURE.with(|capture| capture.borrow_mut().as_mut().unwrap().push(units));
                Ok(())
            },
        );
    }
    publish(owner, prepare_units(units)?, before, after)
}
pub unsafe fn copy_color(
    owner: HWND,
    rgb: [u8; 3],
    format: otter_core::color_format::Format,
) -> Result<()> {
    let text = format.describe(rgb);
    let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    crate::clipboard_base::publish(owner, 13, units.len() * 2, |bytes| {
        for (output, unit) in bytes.chunks_exact_mut(2).zip(units) {
            output.copy_from_slice(&unit.to_le_bytes());
        }
        Ok(())
    })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static CAPTURE: std::cell::RefCell<Option<Vec<Vec<u16>>>> = const { std::cell::RefCell::new(None) };
}
#[cfg(any(test, feature = "test-support"))]
pub fn capture_extension_copy(run: impl FnOnce()) -> Vec<Vec<u16>> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CAPTURE.with(|capture| capture.borrow_mut().take());
        }
    }
    CAPTURE.with(|capture| {
        assert!(capture.borrow().is_none());
        *capture.borrow_mut() = Some(Vec::new());
    });
    let _reset = Reset;
    run();
    CAPTURE.with(|capture| capture.borrow_mut().take().unwrap())
}
#[cfg(any(test, feature = "test-support"))]
fn require_current(current: impl FnOnce() -> bool) -> Result<()> {
    if !current() {
        return Err(Error::new(
            E_ABORT,
            "Surface selection changed before clipboard publication",
        ));
    }
    Ok(())
}
unsafe fn publish(
    owner: HWND,
    prepared: Prepared,
    before: impl FnOnce() -> bool,
    after: impl FnOnce() -> bool,
) -> Result<()> {
    // A failed system publication cannot restore original third-party formats.
    publish_prepared_guarded(owner, 13, prepared, before, after)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarded_extension_text_rejects_revocation_at_the_final_transfer_fence() {
        let checks = std::cell::Cell::new(0);
        let writes = capture_extension_copy(|| unsafe {
            let result = copy_extension_guarded(
                HWND::default(),
                "stale OCR",
                || {
                    checks.set(checks.get() + 1);
                    true
                },
                || {
                    checks.set(checks.get() + 1);
                    false
                },
            );
            assert_eq!(result.unwrap_err().code(), E_ABORT);
        });
        assert_eq!(checks.get(), 2);
        assert!(writes.is_empty());
    }

    #[test]
    fn clipboard_selection_text_is_crlf_utf16_and_null_terminated_without_clipboard_access() {
        let text = "中文😀\nsecond\r\nthird\rlast";
        let expected: Vec<_> = "中文😀\r\nsecond\r\nthird\r\nlast\0"
            .encode_utf16()
            .collect();
        assert_eq!(units(text).unwrap(), expected);
        unsafe {
            let prepared = prepare_text(text).unwrap();
            let memory = prepared.memory.as_ref().unwrap().0;
            let pointer = GlobalLock(memory);
            assert!(!pointer.is_null());
            let lock = Locked(memory);
            assert_eq!(
                std::slice::from_raw_parts(pointer.cast::<u16>(), expected.len()),
                expected
            );
            drop(lock);
            drop(prepared);
        }
    }
    #[test]
    fn clipboard_selection_text_bounds_reject_nul_empty_and_oversized_inputs() {
        for text in [
            String::new(),
            "a\0b".into(),
            "a".repeat(65537),
            "😀".repeat(32769),
        ] {
            assert!(units(&text).is_err());
        }
        assert_eq!(units(&"\n".repeat(65536)).unwrap().len(), 131073);
    }
    #[test]
    fn extension_text_has_its_own_main_budget_without_relaxing_surface_selection() {
        assert!(units(&"a".repeat(65537)).is_err());
        assert_eq!(
            bounded_units(&"a".repeat(70_000), 1_048_576, 4 * 1024 * 1024, true)
                .unwrap()
                .len(),
            70_001
        );
        assert_eq!(
            bounded_units("", 1_048_576, 4 * 1024 * 1024, true).unwrap(),
            vec![0]
        );
        assert!(bounded_units("a\0b", 1_048_576, 4 * 1024 * 1024, true).is_err());
    }
    #[test]
    fn cached_full_text_is_not_truncated_at_selection_or_extension_command_limits() {
        let text = format!("{}😀\n末尾", "a".repeat(1_048_577));
        let units = full_units(&text).unwrap();
        assert_eq!(
            String::from_utf16(&units[..units.len() - 1]).unwrap(),
            text.replace('\n', "\r\n")
        );
        assert!(full_units("").is_err());
        assert!(full_units("a\0b").is_err());
        assert!(full_units(&"x".repeat(20 * 1024 * 1024 + 1)).is_err());
    }
}
