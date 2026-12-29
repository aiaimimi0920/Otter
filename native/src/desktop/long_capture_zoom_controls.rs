//! The end buttons step from the displayed scale. Only the rail owns a drag.
use super::*;

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Hit {
    Step(i32),
    Rail,
    Label,
}

impl State {
    pub(super) fn hit(&self, x: i32) -> Hit {
        let dpi = self.dpi.get();
        let (a, b) = self.range();
        if x < a - px(5, dpi) {
            Hit::Step(-5)
        } else if x < b + px(6, dpi) {
            Hit::Rail
        } else if x < b + px(24, dpi) {
            Hit::Step(5)
        } else {
            Hit::Label
        }
    }

    pub(super) fn step(&self, delta: i32, envelope: (u32, u32)) -> bool {
        let fit = self.fit.get();
        let current = self.percent.get().max(fit);
        let next = current.saturating_add_signed(delta).clamp(fit, 100);
        // Zero is the internal follow-fit mode, never a literal 0% zoom.
        self.apply(if next == fit { 0 } else { next }, envelope)
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn button_steps_start_at_fit_and_never_treat_the_label_as_a_track_endpoint() {
    for dpi in [96, 144, 192] {
        let s = State::default();
        let base = RECT {
            left: -px(264, dpi),
            top: 0,
            right: -px(24, dpi),
            bottom: px(260, dpi),
        };
        let work = RECT {
            left: -2000,
            top: -400,
            right: 0,
            bottom: 800,
        };
        let image = (1200, 1400);
        let initial = s.layout(base, work, dpi, image, true);
        let fit = s.fit.get();
        assert!((1..90).contains(&fit));
        assert!(!s.step(-5, image));
        assert!(s.step(5, image));
        assert_eq!(s.projection().unwrap().percent, fit + 5);
        assert!(s.step(5, image));
        let larger = s.layout(base, work, dpi, image, true);
        let strip = s.strip();
        assert_eq!(larger.left + strip.left, base.left);
        assert_eq!(larger.left + strip.right, base.right);
        assert_eq!(s.hit(strip.left + px(10, dpi)), Hit::Step(-5));
        assert_eq!(s.hit(strip.left + px(74, dpi)), Hit::Rail);
        assert_eq!(s.hit(strip.right - px(55, dpi)), Hit::Step(5));
        assert_eq!(s.hit(strip.right - px(14, dpi)), Hit::Label);
        assert!(s.step(-5, image));
        assert_eq!(s.projection().unwrap().percent, fit + 5);
        assert!(s.step(-5, image));
        assert!(s.projection().is_none());
        assert_eq!(s.layout(base, work, dpi, image, true), initial);
        s.apply(98, image);
        assert!(s.step(5, image));
        assert_eq!(s.projection().unwrap().percent, 100);
        assert!(!s.step(5, image));
    }
}
