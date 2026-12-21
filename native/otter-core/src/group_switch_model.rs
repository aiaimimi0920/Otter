//! Pure group fast-switch cycling model and capsule HUD summary state.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchTarget {
    All,
    Ungrouped,
    Group(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HudSummary {
    pub label: String,
    pub count: usize,
    pub total_slots: usize,
    pub active_slot: usize,
}

/// Infer the current solo target from workspace group hidden flags (`true` = hidden) and whether
/// ungrouped pins are currently hidden by a group solo switch.
pub fn detect_current(hidden_flags: &[bool], ungrouped_hidden: bool) -> SwitchTarget {
    if hidden_flags.is_empty() {
        return SwitchTarget::All;
    }
    if hidden_flags.iter().all(|&hidden| hidden) && !ungrouped_hidden {
        return SwitchTarget::Ungrouped;
    }
    if hidden_flags.len() == 1 {
        return if !hidden_flags[0] && ungrouped_hidden {
            SwitchTarget::Group(0)
        } else {
            SwitchTarget::All
        };
    }
    let mut visible_idx = None;
    for (idx, &hidden) in hidden_flags.iter().enumerate() {
        if !hidden {
            if visible_idx.is_some() {
                return SwitchTarget::All;
            }
            visible_idx = Some(idx);
        }
    }
    match visible_idx {
        Some(idx) if ungrouped_hidden => SwitchTarget::Group(idx),
        Some(idx) if hidden_flags.len() > 1 => SwitchTarget::Group(idx),
        _ => SwitchTarget::All,
    }
}

/// Cycle `All -> Group(0) -> ... -> Group(n-1) -> All` (without an ungrouped slot).
pub fn next_target(group_count: usize, current: SwitchTarget) -> SwitchTarget {
    next_target_with_ungrouped(group_count, false, current)
}

/// Cycle `All -> Group(0) -> ... -> Group(n-1) -> (Ungrouped when has_ungrouped) -> All`.
pub fn next_target_with_ungrouped(
    group_count: usize,
    has_ungrouped: bool,
    current: SwitchTarget,
) -> SwitchTarget {
    if group_count == 0 {
        return SwitchTarget::All;
    }
    match current {
        SwitchTarget::All => SwitchTarget::Group(0),
        SwitchTarget::Group(i) if i + 1 < group_count => SwitchTarget::Group(i + 1),
        SwitchTarget::Group(_) if has_ungrouped => SwitchTarget::Ungrouped,
        SwitchTarget::Group(_) | SwitchTarget::Ungrouped => SwitchTarget::All,
    }
}

/// Build the target visibility vector (`true` = hidden) for every custom group index.
pub fn target_hidden_flags(group_count: usize, target: SwitchTarget) -> Vec<bool> {
    match target {
        SwitchTarget::All => vec![false; group_count],
        SwitchTarget::Ungrouped => vec![true; group_count],
        SwitchTarget::Group(active) => (0..group_count).map(|i| i != active).collect(),
    }
}

/// Compute slot indicator indices (`slot 0 = All`, `1..=N = groups`).
pub fn hud_slots(group_count: usize, target: SwitchTarget) -> (usize, usize) {
    hud_slots_with_ungrouped(group_count, false, target)
}

/// Compute slot indicator indices including an optional trailing `Ungrouped` slot.
pub fn hud_slots_with_ungrouped(
    group_count: usize,
    has_ungrouped: bool,
    target: SwitchTarget,
) -> (usize, usize) {
    let extra = usize::from(group_count > 0 && has_ungrouped);
    let total = group_count + 1 + extra;
    let active = match target {
        SwitchTarget::All => 0,
        SwitchTarget::Group(i) => (i + 1).min(group_count),
        SwitchTarget::Ungrouped => group_count + extra,
    };
    (total, active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_all_through_groups_optional_ungrouped_and_back_to_all() {
        assert_eq!(next_target(0, SwitchTarget::All), SwitchTarget::All);
        assert_eq!(next_target(2, SwitchTarget::All), SwitchTarget::Group(0));
        assert_eq!(
            next_target(2, SwitchTarget::Group(0)),
            SwitchTarget::Group(1)
        );
        assert_eq!(next_target(2, SwitchTarget::Group(1)), SwitchTarget::All);
        assert_eq!(
            next_target_with_ungrouped(2, true, SwitchTarget::Group(1)),
            SwitchTarget::Ungrouped
        );
        assert_eq!(
            next_target_with_ungrouped(2, true, SwitchTarget::Ungrouped),
            SwitchTarget::All
        );
        assert_eq!(
            target_hidden_flags(3, SwitchTarget::Group(1)),
            vec![true, false, true]
        );
        assert_eq!(
            target_hidden_flags(2, SwitchTarget::Ungrouped),
            vec![true, true]
        );
        assert_eq!(
            target_hidden_flags(3, SwitchTarget::All),
            vec![false, false, false]
        );
    }

    #[test]
    fn detects_solo_group_ungrouped_or_all_and_computes_hud_dots() {
        assert_eq!(detect_current(&[false], false), SwitchTarget::All);
        assert_eq!(detect_current(&[false], true), SwitchTarget::Group(0));
        assert_eq!(detect_current(&[true], false), SwitchTarget::Ungrouped);
        assert_eq!(
            detect_current(&[true, true], false),
            SwitchTarget::Ungrouped
        );
        assert_eq!(detect_current(&[true], true), SwitchTarget::All);
        assert_eq!(detect_current(&[false, false], false), SwitchTarget::All);
        assert_eq!(
            detect_current(&[true, false, true], true),
            SwitchTarget::Group(1)
        );
        assert_eq!(hud_slots(2, SwitchTarget::All), (3, 0));
        assert_eq!(hud_slots(2, SwitchTarget::Group(1)), (3, 2));
        assert_eq!(
            hud_slots_with_ungrouped(2, true, SwitchTarget::Ungrouped),
            (4, 3)
        );
    }
}
