//! Independent locks compose; unlocking one must not enable another owner's inputs.
#[derive(Clone, Copy)]
pub struct Locks {
    pub pin: bool,
    pub group: bool,
    pub pass_through: bool,
}

/// Only user intents owned by the local lock. In particular, `CloseWindow`
/// (explicit menu/system close) isn't the accidental Escape dismissal.
#[derive(Clone, Copy, Debug)]
pub enum Intent {
    Manipulate,
    ToggleEditor,
    Escape,
    Copy,
    ContextMenu,
    ViewSavedResult,
    CloseWindow,
    Other,
}

impl Locks {
    /// Geometry and editor entry require all three owners to allow interaction.
    pub fn allows_edit(self) -> bool {
        !self.pin && self.allows_pin_toggle()
    }

    /// The local lock must remain reversible without clearing the group lock or
    /// silently ending click-through mode. Their own recovery paths stay separate.
    pub fn allows_pin_toggle(self) -> bool {
        !self.group && !self.pass_through
    }

    pub fn toggled_pin(self) -> Option<bool> {
        self.allows_pin_toggle().then_some(!self.pin)
    }

    /// A false result delegates to the next owner. It never grants permission
    /// on behalf of group locks or the pass-through input dispatcher.
    pub fn intercepts(self, intent: Intent) -> bool {
        self.pin
            && matches!(
                intent,
                Intent::Manipulate | Intent::ToggleEditor | Intent::Escape
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_locks_do_not_unlock_each_other() {
        for (pin, group, pass_through, edit, toggle) in [
            (false, false, false, true, true),
            (true, false, false, false, true),
            (false, true, false, false, false),
            (true, true, false, false, false),
            (false, false, true, false, false),
            (true, false, true, false, false),
            (false, true, true, false, false),
            (true, true, true, false, false),
        ] {
            let locks = Locks {
                pin,
                group,
                pass_through,
            };
            assert_eq!(locks.toggled_pin(), toggle.then_some(!pin));
            assert_eq!(
                (locks.allows_edit(), locks.allows_pin_toggle()),
                (edit, toggle),
                "pin={pin} group={group} pass={pass_through}"
            );
        }
    }

    #[test]
    fn locking_a_pin_only_intercepts_accidental_interaction() {
        for (intent, intercepted) in [
            (Intent::Manipulate, true),
            (Intent::ToggleEditor, true),
            (Intent::Escape, true),
            (Intent::Copy, false),
            (Intent::ContextMenu, false),
            (Intent::ViewSavedResult, false),
            (Intent::CloseWindow, false),
            (Intent::Other, false),
        ] {
            for (group, pass_through) in
                [(true, true), (true, false), (false, true), (false, false)]
            {
                let locked = Locks {
                    pin: true,
                    group,
                    pass_through,
                };
                let unlocked = Locks {
                    pin: false,
                    ..locked
                };
                assert_eq!(
                    locked.intercepts(intent),
                    intercepted,
                    "locked intent={intent:?} group={group} pass={pass_through}"
                );
                assert!(
                    !unlocked.intercepts(intent),
                    "unlocked intent={intent:?} group={group} pass={pass_through}"
                );
                // Unlocking a pin in a locked group must not turn on its editor.
                assert_eq!(unlocked.allows_edit(), !group && !pass_through);
            }
        }
    }
}
