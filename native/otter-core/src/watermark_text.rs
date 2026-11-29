//! Strict opt-in watermark placeholders, intentionally narrower than filename
//! patterns. No environment, account or window-title lookup is available.
pub const MAX_UNITS: usize = 256;
pub struct Context<'a> {
    pub date: &'a str,
    pub time: &'a str,
    pub timestamp: &'a str,
    pub width: u32,
    pub height: u32,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Text,
    Placeholder,
    SourceUnavailable,
}
fn checked(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_UNITS * 3
        && s.encode_utf16().count() <= MAX_UNITS
        && !s.chars().any(char::is_control)
}
#[derive(Clone, Copy)]
enum Part<'a> {
    Literal(&'a str),
    Variable(&'a str),
}
fn visit(mut text: &str, mut f: impl FnMut(Part<'_>) -> Result<(), Error>) -> Result<(), Error> {
    if !checked(text) || text.trim().is_empty() {
        return Err(Error::Text);
    }
    while let Some(i) = text.find(['{', '}']) {
        if text.as_bytes()[i] == b'}' {
            return Err(Error::Placeholder);
        }
        if i > 0 {
            f(Part::Literal(&text[..i]))?;
        }
        let tail = &text[i + 1..];
        let end = tail.find('}').ok_or(Error::Placeholder)?;
        let key = &tail[..end];
        if !matches!(
            key,
            "date" | "time" | "timestamp" | "width" | "height" | "sourceApp"
        ) {
            return Err(Error::Placeholder);
        }
        f(Part::Variable(key))?;
        text = &tail[end + 1..];
    }
    if !text.is_empty() {
        f(Part::Literal(text))?;
    }
    Ok(())
}
pub fn validate(pattern: &str) -> Result<(), Error> {
    visit(pattern, |_| Ok(()))
}
pub fn render<'a>(
    pattern: &str,
    ctx: &Context<'_>,
    source_app: impl FnOnce() -> Option<&'a str>,
) -> Result<String, Error> {
    // Reject an invalid suffix before invoking even an explicitly requested
    // source resolver. The caller can pass only its already-authorized app label.
    validate(pattern)?;
    let mut source = Some(source_app);
    let mut cached = None;
    let mut out = String::new();
    let mut units = 0;
    visit(pattern, |part| {
        let number;
        let token = match part {
            Part::Literal(s) => s,
            Part::Variable("date") => ctx.date,
            Part::Variable("time") => ctx.time,
            Part::Variable("timestamp") => ctx.timestamp,
            Part::Variable("width") => {
                number = ctx.width.to_string();
                &number
            }
            Part::Variable("height") => {
                number = ctx.height.to_string();
                &number
            }
            Part::Variable("sourceApp") => {
                if let Some(resolve) = source.take() {
                    cached = resolve();
                }
                let app = cached.ok_or(Error::SourceUnavailable)?;
                // A display label, never a process path or a multi-line title.
                if app.contains(['\\', '/', ':']) {
                    return Err(Error::Text);
                }
                app
            }
            Part::Variable(_) => unreachable!("validated placeholder"),
        };
        if !checked(token) {
            return Err(Error::Text);
        }
        units += token.encode_utf16().count();
        if units > MAX_UNITS {
            return Err(Error::Text);
        }
        out.push_str(token);
        Ok(())
    })?;
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    const C: Context = Context {
        date: "2001-02-03",
        time: "04:05",
        timestamp: "981173100",
        width: 128,
        height: 44,
    };
    #[test]
    fn only_explicit_valid_source_placeholder_can_resolve_a_label() {
        let no_source = || panic!("no implicit metadata");
        assert_eq!(
            render("{date} {time} {timestamp} {width}x{height}", &C, no_source).unwrap(),
            "2001-02-03 04:05 981173100 128x44"
        );
        for bad in [
            "{sourceApp}{windowTitle}",
            "{user}",
            "{process}",
            "{date",
            "stray}",
            "{{time}}",
        ] {
            assert_eq!(render(bad, &C, no_source), Err(Error::Placeholder), "{bad}");
        }
        let mut calls = 0;
        assert_eq!(
            render("{sourceApp}/{sourceApp}", &C, || {
                calls += 1;
                Some("合成应用")
            })
            .unwrap(),
            "合成应用/合成应用"
        );
        assert_eq!(calls, 1);
        assert_eq!(
            render("{sourceApp}", &C, || None),
            Err(Error::SourceUnavailable)
        );
        assert_eq!(
            render("{sourceApp}", &C, || Some("C:\\Fake\\demo.exe")),
            Err(Error::Text)
        );
    }
    #[test]
    fn template_and_expansion_each_have_a_utf16_budget() {
        let text = "🦦".repeat(128);
        assert_eq!(render(&text, &C, || None).unwrap(), text);
        assert_eq!(validate(&(text.clone() + "a")), Err(Error::Text));
        assert_eq!(render("{sourceApp}!", &C, || Some(&text)), Err(Error::Text));
        assert_eq!(validate("line\nbreak"), Err(Error::Text));
        assert_eq!(validate("   "), Err(Error::Text));
    }
}
