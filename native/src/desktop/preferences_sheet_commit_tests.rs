//! Confirming a child edits only the open draft. Only the owning session can submit it.
use super::*;
use preferences_beautify_modal_layout::{MHit, MLayout, MSlot, MOD_H, MOD_W};
use preferences_watermark_modal_layout::{WHit, WLayout, WSlot, WM_H, WM_W};

#[test]
fn preferences_cancel_with_apply_waiting_for_library_save_revokes_only_the_draft() {
    let mut state = preferences_layout::PrefsState::new(Page::Cache, draft());
    let original = state.initial.clone();
    state.draft.watermark.pattern = "Pending {date}".into();
    state.result = Some(state.draft.clone());
    state.done = true;
    state.cancel();
    assert!(state.done && state.result.is_none());
    assert!(state.initial == original);
}

unsafe fn open_sheet(session: &mut Session, hit: Hit) -> HWND {
    click(session.hwnd, point_for(session, hit));
    assert!(matches!(session.poll(), Poll::Open));
    let child = match hit {
        Hit::BeautifyConfig => session.beautify.as_ref().unwrap().hwnd(),
        Hit::WmConfig => session.watermark.as_ref().unwrap().hwnd(),
        _ => unreachable!(),
    };
    assert_eq!(GetWindow(child, GW_OWNER).unwrap(), session.hwnd);
    assert!(!IsWindowEnabled(session.hwnd).as_bool());
    child
}

unsafe fn confirm(session: &mut Session, child: HWND, edit_id: i32, value: &str, button: RECT) {
    let edit = GetDlgItem(Some(child), edit_id).unwrap();
    assert!(IsWindowVisible(edit).as_bool() && IsWindowEnabled(edit).as_bool());
    let before = session.host.borrow().state.draft.clone();
    SetWindowTextW(edit, &windows::core::HSTRING::from(value)).unwrap();
    assert!(session.host.borrow().state.draft == before);
    let x = (button.left + button.right) / 2;
    let y = (button.top + button.bottom) / 2;
    click(child, LPARAM(((y << 16) | x) as isize));
    assert!(matches!(session.poll(), Poll::Open));
    assert!(!IsWindow(Some(child)).as_bool() && !IsWindow(Some(edit)).as_bool());
    assert!(IsWindowEnabled(session.hwnd).as_bool());
    assert!(session.host.borrow().state.result.is_none());
    assert!(session.before.as_deref() == Some(&session.host.borrow().state.initial));
}

unsafe fn replay_sheets(action: Hit) {
    let mut initial = draft();
    initial.watermark.enabled = true;
    initial.watermark.pattern = "Before {date}".into();
    let source = Arc::new(crate::app_settings_document::Document::default());
    let mut session = Session::open(
        HWND::default(),
        Page::General,
        None,
        initial.clone(),
        None,
        source.clone(),
        true,
    )
    .unwrap();
    assert!(
        session.host.borrow().state.draft == initial,
        "creating native edits changed the draft"
    );
    let mut expected = initial.clone();
    let mut bounds = RECT::default();
    let child = open_sheet(&mut session, Hit::BeautifyConfig);
    assert!(
        session.host.borrow().state.draft == initial,
        "opening the sheet changed the draft"
    );
    let dpi = resize(child, 96, MOD_W, MOD_H);
    GetClientRect(child, &mut bounds).unwrap();
    let presets = &initial.general.beautify_presets;
    let layout = MLayout::compute(&presets.active_slot().template, presets, bounds, dpi);
    confirm(
        &mut session,
        child,
        MSlot::Padding.id(),
        "37",
        layout.rect_of(MHit::Confirm).unwrap(),
    );
    let template = &mut expected.general.beautify_presets.active_slot_mut().template;
    assert_ne!(template.padding, 37);
    template.padding = 37;
    expected.general.beautify_template = Some(template.clone());
    assert!(session.host.borrow().state.initial == initial);
    assert!(
        session.host.borrow().state.draft == expected,
        "only the active beautify preset should change"
    );

    let child = open_sheet(&mut session, Hit::WmConfig);
    let dpi = resize(child, 96, WM_W, WM_H);
    GetClientRect(child, &mut bounds).unwrap();
    let layout = WLayout::compute(0, &initial.watermark, bounds, dpi);
    assert!(layout.rect_of(WHit::SaveDefault).is_none());
    expected.watermark.pattern = "Draft {date}".into();
    confirm(
        &mut session,
        child,
        WSlot::VisPattern.id(),
        &expected.watermark.pattern,
        layout.rect_of(WHit::Confirm).unwrap(),
    );
    assert!(session.host.borrow().state.initial == initial);
    assert!(
        session.host.borrow().state.draft == expected,
        "watermark must not overwrite beautify"
    );

    click(session.hwnd, point_for(&session, action));
    match (action, session.poll()) {
        (
            Hit::Apply,
            Poll::Applied {
                before,
                next,
                source: returned,
                startup,
            },
        ) => {
            assert!(*before == initial && *next == expected);
            assert!(Arc::ptr_eq(&source, &returned) && startup.is_none());
        }
        (Hit::Cancel, Poll::Cancelled) => {
            assert!(
                session.host.borrow().state.result.is_none()
                    && session.host.borrow().state.initial == initial
            );
        }
        _ => panic!("unexpected session result for {action:?}"),
    }
    assert!(matches!(session.poll(), Poll::Cancelled));
}

#[test]
fn preferences_confirmed_sheets_stay_in_draft_until_parent_apply_and_cancel_discards_both() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        for action in [Hit::Cancel, Hit::Apply] {
            replay_sheets(action);
        }
    });
}
