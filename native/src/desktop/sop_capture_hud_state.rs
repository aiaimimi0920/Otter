//! One source of truth for what the strip shows and what can actually be clicked.
use crate::desktop::sop_capture_icons::HudButton;
use otter_core::{
    sop_document::MAX_SOP_STEPS,
    wave3_prefs::{StepCaptureScope, StepCropMode},
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(in crate::desktop) enum Phase {
    #[default]
    Recording,
    ConfirmDiscard,
    Finishing,
    Cancelling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Notice {
    Privacy,
    Target,
    Save,
    Busy,
    Screen,
}
impl Notice {
    fn key(self) -> &'static str {
        match self {
            Self::Privacy => "sop-hud-blocked",
            Self::Target => "sop-hud-target",
            Self::Save => "sop-hud-save",
            Self::Busy => "sop-hud-busy",
            Self::Screen => "sop-hud-screen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(in crate::desktop) struct HudSnapshot {
    pub step_count: usize,
    pub pending: usize,
    pub scope: StepCaptureScope,
    pub crop_mode: StepCropMode,
    pub paused: bool,
    pub phase: Phase,
    pub notice: Option<(Notice, Instant)>,
    pub hover: Option<HudButton>,
    pub pressed: Option<HudButton>,
}
impl HudSnapshot {
    pub fn notify(&mut self, reason: Notice) {
        self.notice = Some((reason, Instant::now() + Duration::from_secs(3)));
    }
    pub fn skipped(&mut self, reason: Notice) {
        if self.phase == Phase::Finishing {
            // A failed final click must not vanish into review or automatically restart capture.
            self.phase = Phase::Recording;
            self.paused = true;
        }
        self.notify(reason);
    }
    pub fn ready_for_review(self) -> bool {
        self.phase == Phase::Finishing && self.pending == 0 && self.step_count != 0
    }
    pub fn full(self) -> bool {
        self.step_count >= MAX_SOP_STEPS
    }
    pub fn empty(self) -> bool {
        self.step_count == 0 && self.pending == 0
    }
    pub fn enabled(self, btn: HudButton) -> bool {
        use HudButton::*;
        match self.phase {
            Phase::ConfirmDiscard => matches!(btn, Finish | Cancel),
            Phase::Finishing => self.pending > 0 && btn == Cancel,
            Phase::Cancelling => false,
            Phase::Recording => match btn {
                Finish => !self.empty(),
                Cancel => true,
                Scope => !self.full() && self.pending == 0,
                Snap => self.step_count + self.pending < MAX_SOP_STEPS,
                Pause | CropMode => !self.full(),
            },
        }
    }
    pub fn label(self, btn: HudButton) -> &'static str {
        if self.phase == Phase::ConfirmDiscard {
            // Confirmation deliberately moves away from the original Cancel hit target.
            match btn {
                HudButton::Finish => return "sop-hud-discard",
                HudButton::Cancel => return "sop-hud-back",
                _ => {}
            }
        }
        btn.label_key(
            self.scope == StepCaptureScope::Window,
            self.crop_mode == StepCropMode::Focus,
            self.paused,
        )
    }
    pub fn status(self) -> &'static str {
        match self.phase {
            Phase::ConfirmDiscard => "sop-hud-confirm",
            Phase::Finishing => "sop-hud-finishing",
            Phase::Cancelling => "sop-hud-cancelling",
            Phase::Recording if self.full() => "sop-hud-limit",
            Phase::Recording if self.paused => "sop-hud-paused",
            Phase::Recording => "sop-hud-live",
        }
    }
    pub fn hint(self) -> &'static str {
        match self.phase {
            Phase::ConfirmDiscard => return "sop-hud-confirm-hint",
            Phase::Finishing => return "sop-hud-finishing-hint",
            Phase::Cancelling => return "sop-hud-cancelling-hint",
            Phase::Recording => {}
        }
        if let Some((reason, _)) = self.notice {
            return reason.key();
        }
        if self.full() {
            return "sop-hud-limit-hint";
        }
        match self.hover {
            Some(HudButton::Scope | HudButton::Snap) if self.pending != 0 => "sop-hud-pending",
            Some(HudButton::Scope) => "sop-hud-scope-hint",
            Some(HudButton::CropMode) if self.crop_mode == StepCropMode::Focus => {
                "sop-hud-focus-hint"
            }
            Some(HudButton::CropMode) => "sop-hud-full-hint",
            Some(HudButton::Pause) if self.paused => "sop-hud-resume-hint",
            Some(HudButton::Pause) => "sop-hud-pause-hint",
            Some(HudButton::Snap) => "sop-hud-snap-hint",
            Some(HudButton::Finish) if self.empty() => "sop-hud-empty",
            Some(HudButton::Finish) => "sop-hud-finish-hint",
            Some(HudButton::Cancel) => "sop-hud-cancel-hint",
            None if self.pending > 0 => "sop-hud-pending",
            None if self.paused => "sop-hud-paused-hint",
            None => "sop-hud-live-hint",
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::{HudButton::*, *};

    #[test]
    fn sop_finish_waits_for_success_and_can_retry_a_failed_last_step() {
        let mut state = HudSnapshot {
            phase: Phase::Finishing,
            pending: 1,
            ..Default::default()
        };
        assert!(!state.ready_for_review());
        state.pending = 0;
        assert!(!state.ready_for_review());
        state.skipped(Notice::Save);
        assert_eq!(state.hint(), "sop-hud-save");
        assert!(state.paused && state.enabled(Snap) && !state.enabled(Finish));
        state.step_count = 1;
        assert!(!state.ready_for_review());
        state.phase = Phase::Finishing;
        assert!(state.ready_for_review());
        // A reply drained in the same pump turn as Finish can still veto that finish.
        state.skipped(Notice::Target);
        assert!(!state.ready_for_review() && state.paused && state.enabled(Finish));
        assert_eq!(state.hint(), "sop-hud-target");
        state.phase = Phase::Cancelling;
        state.skipped(Notice::Privacy);
        assert_eq!(state.phase, Phase::Cancelling);
        assert!(!state.ready_for_review());
    }

    #[test]
    fn sop_hud_phase_controls_and_hints_follow_committed_steps() {
        let mut state = HudSnapshot {
            hover: Some(Finish),
            ..Default::default()
        };
        assert!(!state.enabled(Finish));
        assert_eq!(state.hint(), "sop-hud-empty");
        state.paused = true;
        assert!(state.enabled(Snap));
        assert_eq!(state.label(Pause), "sop-hud-resume");
        state.pending = 1;
        assert!(state.enabled(Finish));
        assert!(!state.enabled(Scope));
        state.notify(Notice::Privacy);
        assert_eq!(state.hint(), "sop-hud-blocked");
        state.phase = Phase::ConfirmDiscard;
        assert_eq!(state.label(Cancel), "sop-hud-back");
        assert_eq!(state.label(Finish), "sop-hud-discard");
        assert!(!state.enabled(Snap));
        state.phase = Phase::Finishing;
        assert!(state.enabled(Cancel));
        assert!(!state.enabled(Snap));
        state.pending = 0;
        for phase in [Phase::Cancelling, Phase::Finishing] {
            state.phase = phase;
            assert!(
                HudButton::ALL.iter().all(|&b| !state.enabled(b)),
                "{phase:?}"
            );
        }
        state.phase = Phase::Recording;
        state.step_count = MAX_SOP_STEPS;
        state.pending = 0;
        assert_eq!(state.status(), "sop-hud-limit");
        assert_eq!(
            HudButton::ALL.map(|b| state.enabled(b)),
            [false, false, false, false, true, true]
        );
    }
}
