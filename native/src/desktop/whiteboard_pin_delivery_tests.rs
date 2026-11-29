//! Only generated tiles and explicit in-memory permissions enter this fixture.
use super::*;
#[test]
fn selected_frame_and_reserved_pin_must_still_match_at_publication() {
    use crate::desktop::image::Image;
    use delivery::{FrameKey, NewPin};
    for case in [
        "other pin",
        "revoked",
        "superseded grant",
        "old grant frame",
        "shifted grant",
        "different display",
        "different sheet",
        "different dpi",
        "different bounds",
        "shifted tile",
        "different source",
        "different frame",
        "wrong dimensions",
        "short storage",
        "late revoke",
        "late expiry",
        "late clock rollback",
        "valid",
    ] {
        let b = board();
        let t = b.handoff_target(11, 144).unwrap();
        let r = RECT {
            left: -90,
            top: -30,
            right: -82,
            bottom: -22,
        };
        let mut other = NewPin::reserve();
        let mut pin = NewPin::reserve();
        let one = 1u64.try_into().unwrap();
        let two = 2u64.try_into().unwrap();
        let route = pin.route(one, one);
        let confirmed = transfer(
            &b,
            t,
            route.clone(),
            || Some(t),
            || 100,
            || {
                b.closed.set(true);
                true
            },
            |_| Receipt::issue(t, r, 100, 4000),
        )
        .unwrap();
        let shifted = RECT {
            left: r.left + 1,
            right: r.right + 1,
            ..r
        };
        let mut key = FrameKey {
            target: t,
            region: r,
            source: one,
            generation: one,
        };
        let mut image = Image {
            width: 8,
            height: 8,
            pixels: [9, 7, 11, 255].repeat(64).into(),
        };
        match case {
            "different display" => key.target.display += 1,
            "different sheet" => key.target.generation += 1,
            "different dpi" => key.target.dpi += 1,
            "different bounds" => key.target.bounds.top += 1,
            "shifted tile" => key.region = shifted,
            "different source" => key.source = two,
            "different frame" => key.generation = two,
            "wrong dimensions" => {
                image.width = 4;
                image.height = 16;
            }
            "short storage" => image.pixels = vec![0; 252].into(),
            _ => {}
        }
        let grant = match case {
            "superseded grant" => other.route(one, one),
            "old grant frame" => pin.route(one, two),
            _ => route,
        };
        let mut checks = 0;
        let mut reads = 0;
        let result = confirmed.deliver(
            if case == "other pin" {
                &mut other
            } else {
                &mut pin
            },
            || {
                checks += 1;
                if case == "revoked" || (checks == 2 && case == "late revoke") {
                    return None;
                }
                let now = match (case, checks) {
                    ("late expiry", 2) => 2100,
                    ("late clock rollback", 2) => 101,
                    _ => 102,
                };
                Some((
                    grant.clone(),
                    t,
                    if case == "shifted grant" { shifted } else { r },
                    now,
                ))
            },
            |requested| {
                reads += 1;
                assert_eq!(requested, r, "{case}");
                Some((key, image))
            },
        );
        assert_eq!(result.is_some(), case == "valid", "{case}");
        assert_eq!(pin.into_image().is_some(), case == "valid", "{case}");
        assert!(other.into_image().is_none(), "{case}");
        let early = matches!(
            case,
            "other pin" | "revoked" | "superseded grant" | "old grant frame" | "shifted grant"
        );
        assert_eq!(reads, usize::from(!early), "{case}");
        assert!(Pending::freeze(&b, t, 103).is_none(), "{case}: replay");
    }
}
