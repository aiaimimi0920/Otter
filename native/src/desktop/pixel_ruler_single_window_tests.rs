//! Creation commits replace only this pin, never while a draft is cancellable.
use super::*;
#[test]
fn ruler_single_success_across_types_cancel_degenerate_and_multiple_are_isolated() {
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = d::Apartment::new().unwrap();
        let f = setup();
        let h = f.owner.0;
        d::context_menu::execute(h, &f.state, hud::TOGGLE).unwrap();
        drag(&f, [20, 30], [100, 30]);
        let original = f.state.canvas.borrow().ruler.list.marks.clone();
        let other = setup();
        other.state.canvas.borrow_mut().ruler.list.marks = original.clone();
        let _ = SetFocus(Some(h));
        {
            let mut c = f.state.canvas.borrow_mut();
            c.ruler.list.single = true;
            c.ruler.list.kind = Kind::Angle;
        }
        // The first drag ends at the vertex; cancel after hover keeps the line.
        drag(&f, [180, 180], [180, 80]);
        SendMessageW(h, WM_MOUSEMOVE, None, Some(at(260, 80)));
        paint(&f);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks, original);
        SendMessageW(h, WM_CANCELMODE, None, None);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks, original);
        // Zero first arm and zero second arm both keep the old ruler.
        drag(&f, [180, 180], [180, 180]);
        assert!(f.state.canvas.borrow().ruler.list.draft_mark().is_none());
        drag(&f, [180, 180], [180, 80]);
        SendMessageW(h, WM_LBUTTONDOWN, None, Some(at(180, 80)));
        SendMessageW(h, WM_LBUTTONUP, None, Some(at(180, 80)));
        assert_eq!(f.state.canvas.borrow().ruler.list.marks, original);
        drag(&f, [180, 180], [180, 80]);
        SendMessageW(h, WM_MOUSEMOVE, None, Some(at(260, 80)));
        paint(&f);
        let draft = f
            .state
            .canvas
            .borrow()
            .ruler
            .list
            .draft_mark()
            .unwrap()
            .clone();
        assert_eq!(draft.points, [[180., 80.], [180., 180.], [260., 80.]]);
        assert_eq!(draft.degrees(), 90.);
        SendMessageW(h, WM_LBUTTONDOWN, None, Some(at(260, 80)));
        SendMessageW(h, WM_LBUTTONUP, None, Some(at(260, 80)));
        paint(&f);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks, vec![draft]);
        assert_eq!(other.state.canvas.borrow().ruler.list.marks, original);
        {
            let mut c = f.state.canvas.borrow_mut();
            c.ruler.list.kind = Kind::Line;
        }
        drag(&f, [40, 180], [100, 180]);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 1);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks[0].kind, Kind::Line);
        f.state.canvas.borrow_mut().ruler.list.single = false;
        drag(&f, [40, 210], [100, 210]);
        assert_eq!(f.state.canvas.borrow().ruler.list.marks.len(), 2);
        evidence(&f, "ruler-single-disabled-multiple.png");
    });
}
