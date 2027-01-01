//! One guarded clipboard transaction for an explicit formula copy, including its text fallback.
use super::*;

pub(in crate::desktop) fn formula_sequence() -> u32 {
    #[cfg(test)]
    if let Some(value) = CAPTURE.with(|slot| slot.borrow().as_ref().map(|capture| capture.sequence))
    {
        return value;
    }
    unsafe { GetClipboardSequenceNumber() }
}

pub(in crate::desktop) fn copy_formula(
    owner: HWND,
    expected: u32,
    plain: &str,
    html: Option<&str>,
    valid: impl Fn() -> bool,
) -> Result<bool> {
    if expected == 0 {
        return Ok(false);
    }
    let units = text::full_units(plain)?;
    if html.is_some_and(|s| s.is_empty() || s.len() > 20 * 1024 * 1024 || s.contains('\0')) {
        return Err(Error::new(E_INVALIDARG, "Invalid clipboard HTML payload"));
    }
    // All allocations are complete before we open the clipboard. A sequence check outside
    // the Open/Empty pair is insufficient: another application may copy during preparation.
    unsafe {
        #[cfg(test)]
        let text_size = units.len() * 2;
        let unicode = text::prepare_units(units)?;
        let rich = html
            .map(|s| {
                prepare(s.len() + 1, |bytes| {
                    bytes[..s.len()].copy_from_slice(s.as_bytes());
                    bytes[s.len()] = 0;
                    Ok(())
                })
            })
            .transpose()?;
        let math = html
            .and_then(otter_core::structured_ocr_mathml::standalone_mathml)
            .map(|xml| {
                let units: Vec<_> = xml.encode_utf16().chain(Some(0)).collect();
                let size = units.len() * 2;
                text::prepare_units(units).map(|data| (data, size))
            })
            .transpose()?;
        let before = || expected == formula_sequence() && valid();
        #[cfg(test)]
        if CAPTURE.with(|slot| slot.borrow().is_some()) {
            return outcome(transfer_guarded(
                before,
                &valid,
                || Ok(()),
                || {
                    capture_prepared(
                        unicode,
                        text_size,
                        rich,
                        html.map_or(0, |s| s.len() + 1),
                        math,
                    )
                },
            ));
        }
        let register = |enabled: bool, name: windows::core::PCWSTR| {
            if !enabled {
                return Ok(0);
            }
            let id = RegisterClipboardFormatW(name);
            if id == 0 {
                return Err(Error::from_win32());
            }
            Ok(id)
        };
        let format = register(rich.is_some(), windows::core::w!("HTML Format"))?;
        let math_format = register(math.is_some(), windows::core::w!("MathML"))?;
        OpenClipboard(Some(owner))?;
        let clipboard = Clipboard;
        let published = outcome(transfer_guarded(
            before,
            &valid,
            || EmptyClipboard(),
            || {
                // Prefer rich formats in enumeration order. A failed rich transfer must not
                // prevent the prepared plain fallback; never clear again to retry a write.
                let math_result = math.map(|(data, _)| data.transfer(math_format)).transpose();
                let result = rich.map(|data| data.transfer(format)).transpose();
                unicode.transfer(13)?; // CF_UNICODETEXT
                result?;
                math_result.map(|_| ())
            },
        ))?;
        clipboard.close()?;
        Ok(published)
    }
}

fn outcome(result: Result<()>) -> Result<bool> {
    match result {
        Err(error) if error.code() == E_ABORT => Ok(false),
        other => other.map(|()| true),
    }
}

#[cfg(test)]
struct Capture {
    sequence: u32,
    writes: Vec<(String, Option<String>)>,
    math: Option<String>,
}
#[cfg(test)]
thread_local! {
    static CAPTURE: std::cell::RefCell<Option<Capture>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(in crate::desktop) fn capture_formula_copy(
    sequence: u32,
    run: impl FnOnce(),
) -> Vec<(String, Option<String>)> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CAPTURE.with(|slot| slot.borrow_mut().take());
        }
    }
    CAPTURE.with(|slot| {
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = Some(Capture {
            sequence,
            writes: Vec::new(),
            math: None,
        });
    });
    let _reset = Reset;
    run();
    CAPTURE.with(|slot| slot.borrow_mut().take().unwrap().writes)
}

#[cfg(test)]
unsafe fn capture_prepared(
    text: Prepared,
    text_size: usize,
    rich: Option<Prepared>,
    html_size: usize,
    math: Option<(Prepared, usize)>,
) -> Result<()> {
    unsafe fn read(data: Prepared, size: usize) -> Result<Vec<u8>> {
        let handle = data.memory.as_ref().unwrap().0;
        assert!(windows::Win32::System::Memory::GlobalSize(handle) >= size);
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return Err(Error::from_win32());
        }
        let _locked = Locked(handle);
        Ok(std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec())
    }
    let decode = |text: Vec<u8>| {
        let units: Vec<_> = text
            .chunks_exact(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .collect();
        assert_eq!(units.last(), Some(&0));
        String::from_utf16(&units[..units.len() - 1]).unwrap()
    };
    let plain = decode(read(text, text_size)?);
    let math = math
        .map(|(data, size)| read(data, size).map(decode))
        .transpose()?;
    let html = rich
        .map(|data| {
            let mut bytes = read(data, html_size)?;
            assert_eq!(bytes.pop(), Some(0));
            Ok::<_, Error>(String::from_utf8(bytes).unwrap())
        })
        .transpose()?;
    CAPTURE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let capture = slot.as_mut().unwrap();
        capture.writes.push((plain, html));
        capture.math = math;
        capture.sequence = capture.sequence.wrapping_add(1);
    });
    Ok(())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "clipboard_html_tests.rs"]
mod tests;
