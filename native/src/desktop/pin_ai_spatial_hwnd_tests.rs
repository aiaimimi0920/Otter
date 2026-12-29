//! Private-desktop Win32 HWND integration test for `+` cross-Pin spatial picker,
//! permanent `@rXXXX` dual-index chips, `#ffd438` yellow hover highlight, and `一键应用`.
use super::solid_image;
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        application::Application,
        document_window::DocumentWindow,
        pin_ai_spatial::{
            composer::{
                ACT_LAYER_MINUS, ACT_LAYER_PLUS, ACT_PICK_PIN, ACT_PRESET_EXTRACT,
                ACT_PRESET_SPLIT, ACT_REMOVE_REF_BASE,
            },
            exec, handle_panel_click,
            model::{AiTarget, AiTask, InPlaceReview, TaskRegionOutput, TaskStatus},
            observe_canvas_selection, on_orb_clicked,
            panel_layout::{HitPart, ToggleKind},
            present_in_place_review,
            refs::{ActivePickSession, PickMode},
            toggle_panel, WM_AI_COMPOSER_ACTION, WM_AI_REF_HOVER,
        },
        workspace_window_fixture, Apartment, State,
    },
    editor::scene_tree::SceneNodeId,
    pin_geometry::PinRect,
};
use windows::Win32::{
    Foundation::{LPARAM, RECT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::{
            GetWindowDisplayAffinity, GetWindowLongPtrW, GetWindowRect, IsWindowVisible,
            PeekMessageW, SendMessageW, GWL_EXSTYLE, MSG, PM_NOREMOVE, SW_SHOWNORMAL,
            WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_QUIT, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        },
    },
};
use zeroize::Zeroizing;

#[test]
fn spatial_ai_hwnds_yellow_hover_highlight_and_multi_pin_picker_commit_cleanly() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let instance = workspace_window_fixture::register();
        let frame1 = PinRect {
            x: 80,
            y: 100,
            width: 220,
            height: 140,
        };
        let frame2 = PinRect {
            x: 360,
            y: 100,
            width: 200,
            height: 140,
        };
        let frame3 = PinRect {
            x: 600,
            y: 100,
            width: 180,
            height: 140,
        };

        let doc1 = DocumentWindow::create_at(
            instance,
            State::new(Some(solid_image(220, 140, [30, 40, 50, 255])), true).unwrap(),
            frame1,
        )
        .unwrap();
        let mut app = Application::new(instance, doc1);

        for (fr, color) in [(frame2, [60, 90, 120, 255]), (frame3, [90, 50, 140, 255])] {
            let st = app.bind_window_state(
                State::new(
                    Some(solid_image(fr.width as u32, fr.height as u32, color)),
                    true,
                )
                .unwrap(),
            );
            let d = DocumentWindow::create_at(instance, st, fr).unwrap();
            let unit = d.state.unit_id.clone();
            app.workspace.add_units([unit]).unwrap();
            app.documents.push(d);
        }
        app.sync_capture_windows();
        for d in &app.documents {
            d.show_content(SW_SHOWNORMAL);
        }

        let hwnd1 = app.documents[0].window.0;
        let hwnd2 = app.documents[1].window.0;
        let unit2 = app.documents[1].state.unit_id.clone();
        let unit3 = app.documents[2].state.unit_id.clone();
        let _ = SetFocus(Some(hwnd1));

        toggle_panel(hwnd1, &app.documents[0].state).unwrap();
        assert!(
            app.documents[0]
                .state
                .pin_ai_spatial
                .borrow()
                .polish_enabled
        );
        handle_panel_click(
            hwnd1,
            &app.documents[0].state,
            HitPart::Toggle(ToggleKind::FlowPolish),
        );
        assert!(
            !app.documents[0]
                .state
                .pin_ai_spatial
                .borrow()
                .polish_enabled
        );
        handle_panel_click(
            hwnd1,
            &app.documents[0].state,
            HitPart::Toggle(ToggleKind::FlowPolish),
        );
        assert!(
            app.documents[0]
                .state
                .pin_ai_spatial
                .borrow()
                .polish_enabled
        );

        let st = &app.documents[0].state;
        let original = st.pin_interaction.get();
        let mut private = original;
        private.force_redaction = true;
        st.pin_interaction.set(private);
        observe_canvas_selection(hwnd1, st, true);
        assert!(st.pin_ai_spatial.borrow().orb.is_none());
        crate::desktop::pin_ai_spatial::gate::fixture(st, false);
        observe_canvas_selection(hwnd1, st, true);
        assert!(st.pin_ai_spatial.borrow().orb.is_none());
        crate::desktop::pin_ai_spatial::gate::fixture(st, true);
        observe_canvas_selection(hwnd1, &app.documents[0].state, true);
        assert!(st
            .pin_ai_spatial
            .borrow()
            .orb
            .as_ref()
            .unwrap()
            .is_visible());
        on_orb_clicked(hwnd1, &app.documents[0].state);
        let mut quit_msg = MSG::default();
        assert!(!PeekMessageW(&mut quit_msg, None, WM_QUIT, WM_QUIT, PM_NOREMOVE).as_bool());
        let comp_hwnd = app.documents[0]
            .state
            .pin_ai_spatial
            .borrow()
            .composer
            .as_ref()
            .unwrap()
            .hwnd();
        assert!(IsWindowVisible(comp_hwnd).as_bool());
        {
            use neuro_mini_ui::theme::Preference;
            let focus = windows::Win32::UI::Input::KeyboardAndMouse::GetFocus();
            for mode in [Preference::Light, Preference::Dark] {
                crate::desktop::strip_theme::publish(mode);
                windows::Win32::Graphics::Gdi::UpdateWindow(comp_hwnd)
                    .ok()
                    .unwrap();
                assert_eq!(
                    windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
                    focus
                );
                assert_eq!(
                    st.pin_ai_spatial.borrow().composer.as_ref().unwrap().hwnd(),
                    comp_hwnd
                );
                let mut affinity = 0;
                GetWindowDisplayAffinity(comp_hwnd, &mut affinity).unwrap();
                assert_eq!(affinity, WDA_NONE.0);
            }
        }
        let panel = st.pin_ai_spatial.borrow().panel.as_ref().unwrap().hwnd();
        for expected in [WDA_EXCLUDEFROMCAPTURE, WDA_NONE] {
            crate::desktop::capture_protection::toggle(hwnd1, st);
            for h in [panel, comp_hwnd] {
                let mut affinity = 0;
                GetWindowDisplayAffinity(h, &mut affinity).unwrap();
                assert_eq!(affinity, expected.0);
            }
        }
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(comp_hwnd);
        assert!(st
            .pin_ai_spatial
            .borrow()
            .composer
            .as_ref()
            .unwrap()
            .mask_hint_drawn());
        st.pin_interaction.set(original);
        assert_ne!(
            GetWindowLongPtrW(comp_hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0,
            0
        );

        for (act, expected) in [
            (ACT_PRESET_SPLIT, PresetFlow::SplitLayers { count: 4 }),
            (ACT_LAYER_PLUS, PresetFlow::SplitLayers { count: 5 }),
            (ACT_LAYER_MINUS, PresetFlow::SplitLayers { count: 4 }),
            (ACT_LAYER_MINUS, PresetFlow::SplitLayers { count: 3 }),
            (ACT_PRESET_EXTRACT, PresetFlow::ExtractSubject),
        ] {
            SendMessageW(
                hwnd1,
                WM_AI_COMPOSER_ACTION,
                Some(WPARAM(act)),
                Some(LPARAM(0)),
            );
            assert_eq!(
                app.documents[0].state.pin_ai_spatial.borrow().draft_preset,
                expected
            );
        }

        SendMessageW(
            hwnd1,
            WM_AI_COMPOSER_ACTION,
            Some(WPARAM(ACT_PICK_PIN)),
            Some(LPARAM(0)),
        );
        app.poll_spatial_ai_cross_pin();
        assert!(app.spatial_ai_picker.is_some());
        {
            let picker = app.spatial_ai_picker.as_mut().unwrap();
            picker.toggle_pin(unit2.clone());
            picker.toggle_pin(unit3);
        }
        app.finish_spatial_picker(true);

        let (uid_pin2, uid_pin3) = {
            let s = app.documents[0].state.pin_ai_spatial.borrow();
            assert_eq!(s.draft_refs.len(), 2);
            (s.draft_refs[0].uid.clone(), s.draft_refs[1].uid.clone())
        };
        assert_ne!(uid_pin2, uid_pin3);

        SendMessageW(hwnd1, WM_AI_REF_HOVER, Some(WPARAM(1)), Some(LPARAM(0)));
        app.poll_spatial_ai_cross_pin();
        let hl_hwnd = app.documents[0]
            .state
            .pin_ai_spatial
            .borrow()
            .highlight
            .as_ref()
            .expect("yellow highlight created")
            .hwnd();
        assert!(IsWindowVisible(hl_hwnd).as_bool());
        let mut hl_aff = 0u32;
        assert!(GetWindowDisplayAffinity(hl_hwnd, &mut hl_aff).is_ok());
        assert_eq!(hl_aff, WDA_EXCLUDEFROMCAPTURE.0);
        assert_ne!(
            GetWindowLongPtrW(hl_hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0,
            0
        );
        let mut pin2_rc = RECT::default();
        let mut hl_rc = RECT::default();
        GetWindowRect(hwnd2, &mut pin2_rc).unwrap();
        GetWindowRect(hl_hwnd, &mut hl_rc).unwrap();
        assert!((hl_rc.left - pin2_rc.left).abs() <= 16 && (hl_rc.top - pin2_rc.top).abs() <= 16);

        SendMessageW(hwnd1, WM_AI_REF_HOVER, Some(WPARAM(0)), Some(LPARAM(0)));
        app.poll_spatial_ai_cross_pin();
        assert!(!IsWindowVisible(hl_hwnd).as_bool());

        SendMessageW(
            hwnd1,
            WM_AI_COMPOSER_ACTION,
            Some(WPARAM(ACT_REMOVE_REF_BASE)),
            Some(LPARAM(0)),
        );
        {
            let s = app.documents[0].state.pin_ai_spatial.borrow();
            assert_eq!(s.draft_refs.len(), 1);
            assert_eq!(s.draft_refs[0].uid, uid_pin3);
        }

        let mut layer_session = ActivePickSession::new(
            PickMode::Layer,
            hwnd1,
            app.documents[0].state.unit_id.clone(),
        );
        layer_session.toggle_layer(unit2.clone(), SceneNodeId::Layer(1));
        layer_session.toggle_layer(unit2, SceneNodeId::Annotation("ann-0".to_owned()));
        assert_eq!(layer_session.pending_layers.len(), 1);
        assert_eq!(layer_session.pending_layers[0].1.len(), 2);

        {
            let st = &app.documents[0].state;
            let mut s = st.pin_ai_spatial.borrow_mut();
            s.extra_expand = false;
            s.tasks = vec![AiTask {
                id: 1,
                target: AiTarget::WholePin,
                prompt: Zeroizing::new("relighting".to_owned()),
                preset: PresetFlow::None,
                references: Vec::new(),
                status: TaskStatus::Review { approved: true },
                failure: None,
            }];
            let orig = solid_image(220, 140, [30, 40, 50, 255]);
            let gen_im = solid_image(220, 140, [100, 140, 200, 255]);
            let (_, evidence) =
                crate::desktop::pin_palette_source::Source::capture_document(st).unwrap();
            s.review = InPlaceReview::new(
                orig.clone(),
                orig,
                st.canvas.borrow().editor.document_stamp(),
                evidence,
                vec![TaskRegionOutput {
                    cleanup: Default::default(),
                    targeted_annotation_ids: vec![],
                    task_id: 1,
                    region: None,
                    image: gen_im,
                }],
                &s.tasks,
            );
        }
        present_in_place_review(hwnd1, &app.documents[0].state);
        handle_panel_click(hwnd1, &app.documents[0].state, HitPart::Primary);
        exec::poll_application(&mut app, true);
        assert!(app.documents[0]
            .state
            .pin_ai_spatial
            .borrow()
            .tasks
            .is_empty());
    });
}
