//! Host font integration and scene replacement through the public text facade.
mod tests {
    use crate::{
        surface_scene::Scene, surface_text::Engine, surface_text_styles::Styles, surface_viewport,
    };

    #[test]
    fn font_family_style_inheritance_layout_and_native_fields_share_selection() {
        let scene = Scene::parse(br#"{"id":"root","type":"column","style":{"fontFamily":"MissingOtterFamily, monospace"},"children":[{"id":"text","type":"text","props":{"text":"WWii 0123"}},{"id":"field","type":"input"},{"id":"override","type":"text","props":{"text":"WWii 0123"},"style":{"fontFamily":"Segoe UI"}}]}"#).unwrap();
        let context = surface_viewport::context([400., 200.]);
        let engine = Engine::new().unwrap();
        let styles = Styles::build(&scene, surface_viewport::style(), context, &engine).unwrap();
        assert_eq!(styles.get(scene.root()).unwrap().family, "Consolas");
        let text = &scene.root().children()[0];
        assert_eq!(styles.get(text).unwrap().family, "Consolas");
        assert_eq!(
            styles.get(&scene.root().children()[2]).unwrap().family,
            "Segoe UI"
        );
        let layout = styles.layout_text(&engine, text, 400., 200.).unwrap();
        let expected = engine
            .layout(
                "WWii 0123",
                crate::surface_text::Style {
                    family: "Consolas",
                    ..surface_viewport::style()
                },
                400.,
                200.,
            )
            .unwrap();
        assert_eq!(layout.size(), expected.size());
        let presentation = crate::surface_presentation::Presentation::new(
            scene,
            surface_viewport::style(),
            context,
            [400., 200.],
        )
        .unwrap();
        assert_eq!(
            presentation.control_font("field").unwrap().family,
            "Consolas"
        );
    }

    #[test]
    fn font_family_layout_node_and_replacement_scene_do_not_reuse_old_selection() {
        let parse_scene = |family: &str| {
            Scene::parse(&serde_json::to_vec(&serde_json::json!({"id":"same","type":"text","style":{"fontFamily":family},"props":{"text":"WWii 0123"}})).unwrap()).unwrap()
        };
        let original = parse_scene("Consolas");
        let next = parse_scene("Segoe UI");
        let viewport = surface_viewport::Viewport::new([400, 200], 96).unwrap();
        let engine = Engine::new().unwrap();
        let styles = Styles::build(
            &original,
            surface_viewport::style(),
            viewport.context(),
            &engine,
        )
        .unwrap();
        assert!(styles.get(next.root()).is_none());
        let a = engine
            .layout_node(
                original.root(),
                surface_viewport::style(),
                viewport.context(),
                400.,
                200.,
            )
            .unwrap();
        let b = engine
            .layout_node(
                next.root(),
                surface_viewport::style(),
                viewport.context(),
                400.,
                200.,
            )
            .unwrap();
        assert_ne!(a.size()[0], b.size()[0]);
        let invalid = parse_scene("url(secret)");
        assert!(Styles::build(
            &invalid,
            surface_viewport::style(),
            viewport.context(),
            &engine
        )
        .is_err());
        assert!(engine
            .layout_node(
                invalid.root(),
                surface_viewport::style(),
                viewport.context(),
                400.,
                200.
            )
            .is_err());
    }
}
