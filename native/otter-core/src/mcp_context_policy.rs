//! Bounded public fields of the Loom visual-context authorization and receipt.

pub const PROTOCOL: &str = "neuro.otter.mcp-visual-context.v1";
pub const ROUTE: &str = "/v1/otter/mcp-visual-context";
pub const MAX_PNG: usize = 16 * 1024 * 1024;
pub const MAX_OCR: usize = 32 * 1024;
pub const MAX_REQUEST: usize = MAX_PNG.div_ceil(3) * 4 + 256 * 1024;
pub const MAX_RECEIPT: usize = 16 * 1024;
pub const MAX_NOTE_CHARS: usize = 500;
const HANDLE_PREFIX: &str = "@otter:ctx_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContextLeaseTtl {
    #[default]
    BurnOnRead,
    Minutes15,
    Hour1,
}

impl ContextLeaseTtl {
    pub const ALL: [Self; 3] = [Self::BurnOnRead, Self::Minutes15, Self::Hour1];

    pub const fn parameters(self) -> (u32, bool) {
        match self {
            // A burn lease also expires even if no agent ever opens it.
            Self::BurnOnRead => (900, true),
            Self::Minutes15 => (900, false),
            Self::Hour1 => (3600, false),
        }
    }
}

pub fn clean_note(input: &str) -> String {
    input
        .chars()
        .filter_map(|ch| {
            if ch.is_whitespace() {
                Some(' ')
            } else if ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                None
            } else {
                Some(ch)
            }
        })
        .take(MAX_NOTE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn make_handle(id: &str) -> Option<String> {
    // Opaque ASCII tokens only; never forward commands or unverified text to clipboard.
    (id.len() >= 12
        && id.len() <= 64
        && id
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || v == b'-' || v == b'_'))
    .then(|| format!("{HANDLE_PREFIX}{id}"))
}

pub fn digest_matches(expected: &str, actual: &str) -> bool {
    if expected.len() != 64 || actual.len() != 64 {
        return false;
    }
    let mut differing = 0;
    let mut invalid = 0;
    for (a, b) in expected.bytes().zip(actual.bytes()) {
        differing |= a ^ b;
        invalid |= !(a.is_ascii_digit() || (b'a'..=b'f').contains(&a)) as u8;
        invalid |= !(b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) as u8;
    }
    (differing | invalid) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leases_bound_unread_entries_and_only_the_first_burns() {
        assert_eq!(
            ContextLeaseTtl::ALL.map(ContextLeaseTtl::parameters),
            [(900, true), (900, false), (3600, false)]
        );
    }

    #[test]
    fn note_caps_unicode_scalars_and_removes_controls() {
        assert_eq!(clean_note("  灯\n\0光\u{202e}\r "), "灯 光");
        let long = format!("{}尾", "图".repeat(500));
        let cleaned = clean_note(&long);
        assert_eq!(cleaned.chars().count(), 500);
        assert_eq!(cleaned, "图".repeat(500));
    }

    #[test]
    fn handles_are_opaque_and_digests_are_canonical() {
        assert_eq!(
            make_handle("9c4e71a8f012").as_deref(),
            Some("@otter:ctx_9c4e71a8f012")
        );
        for invalid in [
            "abc",
            "bad;0000000000",
            "汉000000000000",
            "0000000000\n0000",
            &"0".repeat(65),
        ] {
            assert_eq!(make_handle(invalid), None, "{invalid:?}");
        }
        let digest = "ab0123456789cdef".repeat(4);
        assert!(digest_matches(&digest, &digest));
        assert!(!digest_matches(&digest, &digest[..63]));
        assert!(!digest_matches(&digest, &digest.to_uppercase()));
        assert!(!digest_matches(&digest, &format!("{}0", &digest[..63])));
        assert!(!digest_matches(&"g".repeat(64), &"g".repeat(64)));
    }
}
