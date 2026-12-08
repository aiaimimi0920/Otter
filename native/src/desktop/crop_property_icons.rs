//! Centered geometric SVG glyphs for the crop secondary bar and split fill-mode selector.
use super::{FillChoice, Mode};
use neuro_mini_ui::Icon;

pub(in crate::desktop) fn mode_icon(mode: Mode) -> Icon {
    match mode {
        Mode::Rect => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3v13a2 2 0 0 0 2 2h13"/><path d="M18 21V8a2 2 0 0 0-2-2H3"/></svg>"#,
        ),
        Mode::StripCut => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6V4.5A1.5 1.5 0 0 1 5.5 3h13A1.5 1.5 0 0 1 20 4.5V6"/><path d="M4 18v1.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V18"/><circle cx="5.6" cy="8.8" r="1.9"/><circle cx="5.6" cy="15.2" r="1.9"/><path d="M7.2 9.8 13.8 14.6M7.2 14.2 13.8 9.4"/><path d="M15.5 9.4h4.5M15.5 14.6h4.5"/></svg>"#,
        ),
        Mode::StripInsert => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="3" width="17" height="4.5" rx="1.2"/><rect x="3.5" y="16.5" width="17" height="4.5" rx="1.2"/><path d="M12 9.2v5.6M9.2 12h5.6"/><path d="M3.5 12h2.2M18.3 12h2.2"/></svg>"#,
        ),
    }
}

pub(in crate::desktop) fn seam_icon() -> Icon {
    Icon::svg(
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M3 12h3M9 12h3M15 12h3M20.5 12h.5"/><path d="M5 6h14M5 18h14"/></svg>"#,
    )
}

pub(in crate::desktop) fn fill_menu_icon(choice: FillChoice) -> Icon {
    match choice {
        FillChoice::Sampled => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5C9 7.8 6.5 10.6 6.5 14a5.5 5.5 0 0 0 11 0c0-3.4-2.5-6.2-5.5-10.5Z"/></svg>"#,
        ),
        FillChoice::Solid => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="4.5" y="4.5" width="15" height="15" rx="2.5" fill="currentColor"/></svg>"#,
        ),
        FillChoice::Transparent => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="4" y="4" width="16" height="16" rx="2"/><path d="M4 12h16M12 4v16"/><rect x="4" y="4" width="8" height="8" fill="currentColor" stroke="none"/><rect x="12" y="12" width="8" height="8" fill="currentColor" stroke="none"/></svg>"#,
        ),
    }
}

pub(in crate::desktop) fn fill_split_icon(choice: FillChoice, expanded: bool) -> Icon {
    match (choice, expanded) {
        (FillChoice::Sampled, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 3.5C8.2 7.5 6 10.2 6 13.4a5 5 0 0 0 10 0c0-3.2-2.2-5.9-5-9.9Z"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (FillChoice::Sampled, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 3.5C8.2 7.5 6 10.2 6 13.4a5 5 0 0 0 10 0c0-3.2-2.2-5.9-5-9.9Z"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (FillChoice::Solid, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="4" y="4" width="14" height="14" rx="2.5" fill="currentColor"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (FillChoice::Solid, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="4" y="4" width="14" height="14" rx="2.5" fill="currentColor"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (FillChoice::Transparent, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3.5" y="3.5" width="15" height="15" rx="2"/><rect x="3.5" y="3.5" width="7.5" height="7.5" fill="currentColor" stroke="none"/><rect x="11" y="11" width="7.5" height="7.5" fill="currentColor" stroke="none"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (FillChoice::Transparent, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3.5" y="3.5" width="15" height="15" rx="2"/><rect x="3.5" y="3.5" width="7.5" height="7.5" fill="currentColor" stroke="none"/><rect x="11" y="11" width="7.5" height="7.5" fill="currentColor" stroke="none"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
mod tests {
    use super::*;
    use crate::{editor_strip::StripFill, stroke_style::Color};

    #[test]
    fn crop_toolbar_and_split_fill_glyphs_are_valid_and_distinct() {
        let mut seen = Vec::new();
        for icon in [
            mode_icon(Mode::Rect),
            mode_icon(Mode::StripCut),
            mode_icon(Mode::StripInsert),
            seam_icon(),
        ] {
            icon.validate().unwrap();
            assert!(!seen.contains(&icon));
            seen.push(icon);
        }
        for choice in [
            FillChoice::Sampled,
            FillChoice::Solid,
            FillChoice::Transparent,
        ] {
            let menu = fill_menu_icon(choice);
            menu.validate().unwrap();
            assert!(!seen.contains(&menu));
            seen.push(menu);
            for expanded in [false, true] {
                let split = fill_split_icon(choice, expanded);
                split.validate().unwrap();
                assert!(!seen.contains(&split));
                seen.push(split);
            }
        }
        assert_eq!(seen.len(), 13);
        let cut_debug = format!("{:?}", mode_icon(Mode::StripCut));
        let ins_debug = format!("{:?}", mode_icon(Mode::StripInsert));
        assert!(cut_debug.contains("<circle") && !ins_debug.contains("<circle"));
        assert!(ins_debug.contains("<rect") && !cut_debug.contains("<rect"));
    }

    #[test]
    fn crop_options_default_and_strip_fill_mappings_are_consistent() {
        let mut opts = super::super::Options::default();
        assert_eq!(opts.mode, Mode::Rect);
        assert!(!opts.seam_hint);
        assert_eq!(opts.fill_choice, FillChoice::Sampled);
        assert_eq!(opts.strip_fill(), StripFill::Sampled);

        opts.fill_choice = FillChoice::Solid;
        opts.solid_color = Color(0x12, 0x34, 0x56);
        assert_eq!(opts.strip_fill(), StripFill::Solid([0x56, 0x34, 0x12, 255]));

        opts.fill_choice = FillChoice::Transparent;
        assert_eq!(opts.strip_fill(), StripFill::Transparent);
    }
}
