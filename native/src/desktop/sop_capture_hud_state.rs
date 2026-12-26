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
    Finishing,
    Cancelling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Notice {
    Warmup,
    Target,
    Save,
    Detection,
    Busy,
    Screen,
}
impl Notice {
    fn key(self) -> &'static str {
        match self {
            Self::Warmup => "sop-hud-missed",
            Self::Target => "sop-hud-target",
            Self::Save => "sop-hud-save",
            Self::Detection => "sop-hud-detection-failed",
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
    pub auto_mask: bool,
    pub paused: bool,
    pub phase: Phase,
    pub notice: Option<(Notice, Instant)>,
    pub unavailable: Option<Notice>,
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
            Phase::Finishing => self.pending > 0 && btn == Cancel,
            Phase::Cancelling => false,
            Phase::Recording => match btn {
                Finish => !self.empty(),
                Cancel => true,
                Scope => !self.full() && self.pending == 0,
                Snap => self.step_count + self.pending < MAX_SOP_STEPS,
                Pause | CropMode | AutoMask => !self.full(),
            },
        }
    }
    pub fn label(self, btn: HudButton) -> &'static str {
        btn.label_key(
            self.scope == StepCaptureScope::Window,
            self.crop_mode == StepCropMode::Focus,
            self.paused,
        )
    }
    pub fn status(self) -> &'static str {
        match self.phase {
            Phase::Finishing => "sop-hud-finishing",
            Phase::Cancelling => "sop-hud-cancelling",
            Phase::Recording if self.full() => "sop-hud-limit",
            Phase::Recording if self.paused => "sop-hud-paused",
            Phase::Recording if self.unavailable.is_some() => "sop-hud-warming",
            Phase::Recording => "sop-hud-live",
        }
    }
    pub fn hint(self) -> &'static str {
        match self.phase {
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
            Some(HudButton::AutoMask) if self.auto_mask => "sop-hud-auto-on",
            Some(HudButton::AutoMask) => "sop-hud-auto-off",
            Some(HudButton::Pause) if self.paused => "sop-hud-resume-hint",
            Some(HudButton::Pause) => "sop-hud-pause-hint",
            Some(HudButton::Snap) => "sop-hud-snap-hint",
            Some(HudButton::Finish) if self.empty() => "sop-hud-empty",
            Some(HudButton::Finish) => "sop-hud-finish-hint",
            Some(HudButton::Cancel) => "sop-hud-cancel-hint",
            None if self.pending > 0 => "sop-hud-pending",
            None if self.paused => "sop-hud-paused-hint",
            None if self.unavailable == Some(Notice::Warmup) => "sop-hud-warming-hint",
            None if self.unavailable.is_some() => "sop-hud-target",
            None => "sop-hud-live-hint",
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::{HudButton::*, *};

    #[test]
    fn sop_warming_never_claims_live_or_hides_a_missed_press() {
        let mut state = HudSnapshot {
            unavailable: Some(Notice::Warmup),
            ..Default::default()
        };
        assert_eq!(state.status(), "sop-hud-warming");
        assert_eq!(state.hint(), "sop-hud-warming-hint");
        state.unavailable = None;
        assert_eq!(state.status(), "sop-hud-live");
        assert_eq!(state.hint(), "sop-hud-live-hint");
        state.skipped(Notice::Warmup);
        assert_eq!(state.hint(), "sop-hud-missed");
        assert!(state.empty() && state.enabled(Snap));
    }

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
        state.phase = Phase::Finishing;
        state.skipped(Notice::Detection);
        assert!(!state.ready_for_review() && state.paused && state.enabled(Finish));
        assert_eq!(state.hint(), "sop-hud-detection-failed");
        state.phase = Phase::Cancelling;
        state.skipped(Notice::Save);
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
        state.notify(Notice::Busy);
        assert_eq!(state.hint(), "sop-hud-busy");
        state.notice = None;
        state.hover = Some(AutoMask);
        assert_eq!(state.hint(), "sop-hud-auto-off");
        state.auto_mask = true;
        assert_eq!(state.hint(), "sop-hud-auto-on");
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
            [false, false, false, false, false, true, true]
        );
    }
}
