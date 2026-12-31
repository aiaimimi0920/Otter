//! Route a release, not a key-down; Shift by itself is only a geometry modifier.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub enum Intent {
    #[default]
    Pin,
    CopyOnly,
    PinAndEdit,
    PinAndTranslate,
    ExportDialog,
    SilentOcr,
    QuickSave,
    QuickAccess,
}
impl Intent {
    pub fn release(ctrl: bool, alt: bool, shift: bool) -> Self {
        match (ctrl, alt, shift) {
            (true, _, true) => Self::ExportDialog,
            (true, _, false) => Self::CopyOnly,
            (false, true, _) => Self::PinAndEdit,
            _ => Self::Pin,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::Intent::*;
    #[test]
    fn release_intent_is_independent_of_square_without_ctrl() {
        for (c, a, s, i) in [
            (false, false, false, Pin),
            (false, false, true, Pin),
            (false, true, false, PinAndEdit),
            (false, true, true, PinAndEdit),
            (true, false, false, CopyOnly),
            (true, true, false, CopyOnly),
            (true, false, true, ExportDialog),
            (true, true, true, ExportDialog),
        ] {
            assert_eq!(super::Intent::release(c, a, s), i);
        }
    }
}
