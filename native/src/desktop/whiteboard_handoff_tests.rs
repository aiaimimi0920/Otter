//! Resource ownership, not just authorization: the first invalid observation
//! must drop the editor even if a later observation reports the original target.
use super::*;
use crate::viewport::Point;
fn board() -> Board {
    let b = Board::new(RECT {
        left: -96,
        top: -32,
        right: 64,
        bottom: 88,
    });
    let mut ink = b.ink.borrow_mut();
    ink.select(toolbar::Action::Pen);
    ink.input(WM_LBUTTONDOWN, Point { x: 2., y: 2. }).unwrap();
    ink.input(WM_LBUTTONUP, Point { x: 22., y: 33. }).unwrap();
    drop(ink);
    b
}
fn route() -> delivery::Route {
    delivery::NewPin::reserve().route(1u64.try_into().unwrap(), 1u64.try_into().unwrap())
}
#[path = "whiteboard_pin_delivery_tests.rs"]
mod publication;
#[test]
fn invalid_observation_drops_bounded_vectors_and_cannot_revive_or_refreeze() {
    for case in 0..7 {
        let b = board();
        let t = b.handoff_target(11, 144).unwrap();
        let p = Pending::freeze(&b, t, 200).unwrap();
        assert!(Pending::freeze(&b, t, 201).is_none());
        let mut current = Some(t);
        let mut now = 201;
        match case {
            0 => current = None,
            1 => current.as_mut().unwrap().display += 1,
            2 => current.as_mut().unwrap().dpi += 1,
            3 => current.as_mut().unwrap().bounds.left += 1,
            4 => current.as_mut().unwrap().generation += 1,
            5 => now = 15_200,
            _ => now = 199,
        }
        assert_eq!(p.vectors.borrow().as_ref().unwrap().elements().len(), 1);
        assert!(p.valid(current, now).is_none(), "{case}");
        assert!(p.vectors.borrow().is_none(), "{case}: still resident");
        assert!(p.valid(Some(t), 202).is_none());
        assert!(b.handoff_target(11, 144).is_none());
    }
}
#[test]
fn generations_teardown_and_receipt_deadlines_separate_modal_owners() {
    let b = board();
    let other = board();
    let t = b.handoff_target(11, 144).unwrap();
    let next = other.handoff_target(11, 144).unwrap();
    assert_ne!(t.generation, next.generation);
    for invalid in [
        Target { display: 0, ..t },
        Target { dpi: 0, ..t },
        Target { generation: 0, ..t },
    ] {
        assert!(Receipt::issue(invalid, t.bounds, 100, 200).is_none());
    }
    assert!(transfer(
        &b,
        next,
        route(),
        || Some(next),
        || 101,
        || panic!("wrong board"),
        |_| panic!()
    )
    .is_none());
    // An incomplete retirement burns this attempt, even before selection.
    assert!(transfer(
        &b,
        t,
        route(),
        || Some(t),
        || 101,
        || true,
        |_| panic!("board still open")
    )
    .is_none());
    assert!(Pending::freeze(&b, t, 102).is_none());
    for case in 0..6 {
        let b = board();
        let t = b.handoff_target(11, 120).unwrap();
        let current = Cell::new(Some(t));
        let now = Cell::new(100);
        let result = transfer(
            &b,
            t,
            route(),
            || current.get(),
            || now.get(),
            || {
                b.closed.set(true);
                true
            },
            |valid| {
                assert_eq!(valid(), Some(t));
                match case {
                    0 => return None,
                    1 => current.set(Some(next)),
                    2 => now.set(2100), // expiry of confirmed receipt
                    3 => {
                        current.set(None);
                        assert!(valid().is_none());
                        current.set(Some(t));
                    }
                    4 => now.set(15100), // whole handoff expired before a late receipt
                    _ => return Receipt::issue(t, t.bounds, 99, 15100),
                }
                Receipt::issue(t, t.bounds, if case == 4 { 15099 } else { 100 }, 20000)
            },
        );
        assert!(result.is_none(), "{case}");
        assert!(Pending::freeze(&b, t, now.get()).is_none());
    }
}
#[test]
fn only_committed_whiteboard_tools_within_existing_limits_can_leave() {
    let b = board();
    let t = b.handoff_target(11, 144).unwrap();
    {
        let mut ink = b.ink.borrow_mut();
        assert!(ink
            .editor
            .begin(Tool::Paintbrush, Point { x: 3., y: 3. })
            .unwrap());
    }
    assert!(Pending::freeze(&b, t, 0).is_none());
    b.ink.borrow_mut().editor.cancel();
    {
        let mut ink = b.ink.borrow_mut();
        assert!(ink
            .editor
            .begin(Tool::Magnifier, Point { x: 4., y: 4. })
            .unwrap());
        ink.editor.extend(Point { x: 24., y: 24. }).unwrap();
        assert!(ink.editor.commit());
    }
    assert!(Pending::freeze(&b, t, 0).is_none());
    assert!(b.ink.borrow_mut().editor.undo());
    {
        let mut ink = b.ink.borrow_mut();
        ink.editor
            .begin(Tool::Mosaic, Point { x: 4., y: 4. })
            .unwrap();
        ink.editor.mark_effect_rect().unwrap();
        ink.editor.extend(Point { x: 24., y: 24. }).unwrap();
        assert!(ink.editor.commit());
    }
    assert!(Pending::freeze(&b, t, 0).is_none());
    assert!(b.ink.borrow_mut().editor.undo());
    for n in 1..=ink::SHAPES {
        let mut ink = b.ink.borrow_mut();
        // Bypass the gesture cap only in this adversarial in-memory fixture.
        ink.editor
            .begin(Tool::Rectangle, Point { x: 0., y: 0. })
            .unwrap();
        ink.editor.extend(Point { x: n as f32, y: 4. }).unwrap();
        assert!(ink.editor.commit());
    }
    assert!(Pending::freeze(&b, t, 0).is_none());
    assert!(b.ink.borrow_mut().editor.undo());
    assert_eq!(
        Pending::freeze(&b, t, 0)
            .unwrap()
            .vectors
            .into_inner()
            .unwrap()
            .elements()
            .len(),
        ink::SHAPES
    );
}
