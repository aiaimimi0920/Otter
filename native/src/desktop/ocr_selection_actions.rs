//! A decoded symbol is inert. Only a user-selected Open action passes a
//! canonical web URL, without any parameters, to the registered browser.
use super::{d, Point, Rect, State};
use d::silent_capture_toast::{show, Action, Tone};
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub(super) fn web_url(raw: &str) -> Option<url::Url> {
    if raw.chars().any(|c| {
        c.is_control()
            || matches!(c,'\\'|'"'|'<'|'>'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    let text = raw.trim();
    let (scheme, rest) = text.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || text.chars().any(char::is_whitespace)
        || rest.starts_with('/')
        || rest.split(['/', '?', '#']).next()?.contains('@')
    {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    (url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.scheme(), "http" | "https"))
    .then_some(url)
}
pub(super) unsafe fn open(hwnd: HWND, text: &str) -> Result<()> {
    let Some(url) = web_url(text) else {
        return Ok(());
    };
    let target: Vec<_> = url.as_str().encode_utf16().chain([0]).collect();
    let status = ShellExecuteW(
        Some(hwnd),
        w!("open"),
        PCWSTR(target.as_ptr()),
        None,
        None,
        SW_SHOWNORMAL,
    );
    if status.0 as isize <= 32 {
        return Err(Error::from(E_FAIL));
    }
    Ok(())
}
pub(super) unsafe fn copy(hwnd: HWND, text: &str, current: impl Fn() -> bool) -> Result<()> {
    let text = otter_core::native_ocr_codes::inert_text(text);
    if !current() {
        return Ok(());
    }
    let result = d::clipboard::copy_extension_text_checked(hwnd, &text, &current);
    if current() {
        let (tone, message) = if result.is_ok() {
            (
                Tone::Success,
                crate::ui_text::format1("toast-ocr-copied", "count", text.chars().count() as u32),
            )
        } else {
            (
                Tone::Warning,
                crate::ui_text::text("integration-copy-failed").to_owned(),
            )
        };
        let _ = show(hwnd, None, tone, message, "", Action::None, Some(1200));
    }
    result
}
pub(in crate::desktop) unsafe fn mask(hwnd: HWND, state: &State, rects: &[Rect]) -> Result<()> {
    let viewport = state.canvas.borrow().viewport;
    let lines = rects
        .iter()
        .map(|r| {
            (
                viewport.image_point(Point {
                    x: r.left,
                    y: r.top,
                }),
                viewport.image_point(Point {
                    x: r.right,
                    y: r.bottom,
                }),
            )
        })
        .collect();
    d::sensitive_review::finish(hwnd, state, lines)
}
#[test]
fn ocr_selection_web_allowlist_rejects_non_web_and_ambiguous_targets() {
    assert!(web_url(" HTTPS://example.org/path?q=1 ").is_some());
    for raw in [
        "javascript:foo",
        "file:///C:/x",
        "ms-settings:privacy",
        "https://a\n",
        "http://a b",
        "https:///host",
        "https://user@host",
        "http://a\\b",
        "http://",
    ] {
        assert!(web_url(raw).is_none(), "{raw:?}");
    }
}
