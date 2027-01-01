//! Native border-box measurement, content layout, and text-feedback regressions.
use super::*;

#[test]
fn container_and_root_box_sizing_preserve_viewport_and_anchors() {
    for layout in [
        r#"{"width":0,"height":0}"#,
        r#"{"width":1,"height":1,"padding":3}"#,
    ] {
        let json = format!(
            r#"{{"id":"root","type":"text","layout":{layout},"style":{{"borderWidth":5}},"props":{{"text":"Visible after resize"}}}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let presentation =
            crate::surface_presentation::Presentation::new(scene, base(), context(), [64., 64.])
                .unwrap();
        assert!(presentation.text().items().is_empty());
        assert_eq!(presentation.geometry().nodes().len(), 1);
    }

    for kind in ["view", "row", "column", "stack", "scroll"] {
        let json = format!(
            r#"{{"id":"root","type":"column","layout":{{"padding":10,"align":"flex-start"}},"children":[{{"id":"child","type":"{kind}","layout":{{"height":10}}}}]}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let presentation =
            crate::surface_presentation::Presentation::new(scene, base(), context(), [200., 100.])
                .unwrap();
        assert_eq!(presentation.geometry().nodes()[1].size()[0], 180.);
        assert_eq!(presentation.geometry().nodes()[1].origin(), [10., 10.]);
    }

    for (width, expected) in [("", 100.), (r#", "width":"auto""#, 70.)] {
        let json = format!(
            r#"{{"id":"root","type":"view","layout":{{"position":"relative","height":100}},"children":[{{"id":"child","type":"view","layout":{{"position":"absolute","left":10,"right":20,"top":0,"height":10{width}}}}}]}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let presentation =
            crate::surface_presentation::Presentation::new(scene, base(), context(), [100., 100.])
                .unwrap();
        assert_eq!(presentation.geometry().nodes()[1].size()[0], expected);
    }

    for (width, expected) in [
        (r#", "width":"auto""#, 160.),
        ("", 200.),
        (r#", "width":50"#, 50.),
    ] {
        let json = format!(
            r#"{{"id":"root","type":"view","layout":{{"position":"absolute","left":10,"right":30,"top":5,"bottom":15{width}}}}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let presentation =
            crate::surface_presentation::Presentation::new(scene, base(), context(), [200., 100.])
                .unwrap();
        assert_eq!(presentation.geometry().nodes()[0].size(), [expected, 80.]);
        assert_eq!(presentation.geometry().nodes()[0].origin(), [10., 5.]);
    }

    let min_floor = Scene::parse(br#"{"id":"root","type":"view","layout":{"position":"absolute","left":40,"right":40,"top":40,"bottom":40,"width":"auto","minWidth":30,"maxHeight":1},"style":{"borderWidth":5}}"#).unwrap();
    let presentation =
        crate::surface_presentation::Presentation::new(min_floor, base(), context(), [64., 64.])
            .unwrap();
    assert_eq!(presentation.geometry().nodes()[0].size(), [30., 10.]);

    let auto_height = Scene::parse(br#"{"id":"root","type":"column","layout":{"padding":4,"gap":3},"children":[{"id":"a","type":"view","layout":{"height":20}},{"id":"b","type":"view","layout":{"height":10}}]}"#).unwrap();
    let presentation = crate::surface_presentation::Presentation::new(
        auto_height,
        base(),
        context(),
        [200., 100.],
    )
    .unwrap();
    assert_eq!(presentation.geometry().nodes()[0].size(), [200., 41.]);
    assert_eq!(presentation.size(), [200., 100.]);

    for (position, expected) in [("relative", [-20., -10.]), ("absolute", [150., 70.])] {
        let json = format!(
            r#"{{"id":"root","type":"view","layout":{{"position":"{position}","right":"10%","bottom":"10%","width":5,"minWidth":30,"height":20}},"children":[{{"id":"child","type":"view","layout":{{"width":10,"height":10}}}}]}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let presentation =
            crate::surface_presentation::Presentation::new(scene, base(), context(), [200., 100.])
                .unwrap();
        assert_eq!(presentation.geometry().nodes()[0].origin(), expected);
        assert_eq!(presentation.geometry().nodes()[1].origin(), expected);
        assert_eq!(presentation.size(), [200., 100.]);
    }

    let start_wins = Scene::parse(br#"{"id":"root","type":"view","layout":{"position":"absolute","left":"1em","right":0,"top":5,"bottom":0,"width":30,"height":20},"style":{"fontSize":24}}"#).unwrap();
    let presentation =
        crate::surface_presentation::Presentation::new(start_wins, base(), context(), [200., 100.])
            .unwrap();
    assert_eq!(presentation.geometry().nodes()[0].origin(), [24., 5.]);

    let constrained = Scene::parse(br#"{"id":"root","type":"view","layout":{"width":"50%","height":300,"maxHeight":150,"minWidth":120}}"#).unwrap();
    let presentation = crate::surface_presentation::Presentation::new(
        constrained,
        base(),
        context(),
        [200., 100.],
    )
    .unwrap();
    assert_eq!(presentation.size(), [200., 100.]);
    let root = &presentation.geometry().nodes()[0];
    assert_eq!(root.size(), [120., 150.]);
    assert_eq!(
        root.clip(),
        crate::surface_clip::Rect {
            left: 0.,
            top: 0.,
            right: 120.,
            bottom: 100.
        }
    );

    let border_floor = Scene::parse(br#"{"id":"root","type":"view","layout":{"width":1,"height":1,"maxWidth":2,"maxHeight":2},"style":{"fontSize":20,"borderWidth":"1em"}}"#).unwrap();
    let presentation =
        crate::surface_presentation::Presentation::new(border_floor, base(), context(), [10., 10.])
            .unwrap();
    let root = &presentation.geometry().nodes()[0];
    assert_eq!(root.size(), [40., 40.]);
    assert_eq!(root.clip().right, 10.);
}

#[test]
fn padding_and_noncompressible_border_insets_apply_across_containers() {
    let pct_scene = Scene::parse(br#"{"id":"root","type":"row","layout":{"align":"flex-start"},"children":[{"id":"box","type":"column","layout":{"width":80,"height":100,"padding":"10%"},"children":[{"id":"fill","type":"view","layout":{"width":10,"height":10}}]},{"id":"text","type":"text","layout":{"width":80,"padding":"10%"},"props":{"text":"Text wraps in content"}}]}"#).unwrap();
    let mut measure = NativeMeasure::new(&pct_scene, base(), context(), [200., 200.]).unwrap();
    let prepared = measure
        .prepare(&pct_scene, [200., 200.], context())
        .unwrap();
    assert_eq!(prepared.tree().nodes()[1].containing_width, 200.);
    assert_eq!(prepared.tree().nodes()[2].origin, [20., 20.]);
    let text = &prepared.text().items()[0];
    assert_eq!(text.origin(), [100., 20.]);
    assert_eq!(text.allocated()[0], 40.);
    assert_eq!(
        prepared.tree().nodes()[3].size[1],
        text.layout().size()[1] + 40.
    );

    let abs_pct = Scene::parse(br#"{"id":"root","type":"view","layout":{"position":"relative","padding":20},"style":{"borderWidth":10},"children":[{"id":"text","type":"text","layout":{"position":"absolute","left":0,"top":0,"width":80,"height":100,"padding":"10%"},"props":{"text":"Text"}}]}"#).unwrap();
    let presentation =
        crate::surface_presentation::Presentation::new(abs_pct, base(), context(), [200., 200.])
            .unwrap();
    let text = &presentation.text().items()[0];
    assert_eq!(text.origin(), [28., 28.]);
    assert_eq!(text.allocated()[0], 44.);

    for kind in ["row", "column", "stack"] {
        let json = format!(
            r#"{{"id":"root","type":"{kind}","children":[{{"id":"child","type":"view","layout":{{"width":1,"height":1,"maxWidth":2,"maxHeight":2,"padding":3}},"style":{{"borderWidth":5}}}}]}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let mut measure = NativeMeasure::new(&scene, base(), context(), [10., 10.]).unwrap();
        let prepared = measure.prepare(&scene, [10., 10.], context()).unwrap();
        assert_eq!(prepared.tree().nodes()[1].size, [16., 16.]);
    }

    let end_anchor = Scene::parse(br#"{"id":"root","type":"view","layout":{"position":"relative","height":10},"children":[{"id":"child","type":"view","layout":{"position":"absolute","right":0,"bottom":0,"width":1,"height":1,"padding":3},"style":{"borderWidth":5}}]}"#).unwrap();
    let mut measure = NativeMeasure::new(&end_anchor, base(), context(), [10., 10.]).unwrap();
    let prepared = measure.prepare(&end_anchor, [10., 10.], context()).unwrap();
    assert_eq!(prepared.tree().nodes()[1].size, [16., 16.]);
    assert_eq!(prepared.tree().nodes()[1].origin, [-6., -6.]);

    let clip_scene = Scene::parse(br#"{"id":"root","type":"view","layout":{"position":"relative","height":64,"overflowX":"hidden","overflowY":"hidden"},"style":{"borderWidth":"0.5em","fontSize":20},"children":[{"id":"text","type":"text","layout":{"position":"absolute","left":0,"top":0,"width":100,"height":100},"props":{"text":"clipped"}}]}"#).unwrap();
    let presentation =
        crate::surface_presentation::Presentation::new(clip_scene, base(), context(), [64., 64.])
            .unwrap();
    let expected = crate::surface_clip::Rect {
        left: 10.,
        top: 10.,
        right: 54.,
        bottom: 54.,
    };
    assert_eq!(presentation.geometry().nodes()[1].clip(), expected);
    assert_eq!(presentation.text().items()[0].clip(), expected);
    assert_eq!(presentation.geometry().nodes()[0].clip().left, 0.);

    for kind in ["row", "stack"] {
        let json = format!(
            r#"{{"id":"root","type":"{kind}","layout":{{"position":"relative","padding":10,"height":100}},"style":{{"borderWidth":5}},"children":[{{"id":"child","type":"view","layout":{{"position":"absolute","left":0,"right":0,"top":0,"bottom":0}}}}]}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let mut measure = NativeMeasure::new(&scene, base(), context(), [100., 100.]).unwrap();
        let prepared = measure.prepare(&scene, [100., 100.], context()).unwrap();
        assert_eq!(prepared.tree().nodes()[1].origin, [5., 5.]);
        assert_eq!(prepared.tree().nodes()[1].size, [90., 90.]);
    }
}

#[test]
fn border_width_css_lengths_and_text_reflow_include_insets_once() {
    for (style, expected) in [
        ("{}", 0.),
        (r#"{"borderWidth":0}"#, 0.),
        (r#"{"borderWidth":"1em"}"#, 16.),
        (r#"{"borderWidth":"2cqw"}"#, 8.),
        (r#"{"borderWidth":"50%"}"#, 3.),
        (r#"{"borderWidth":"auto"}"#, 3.),
    ] {
        let json = format!(r#"{{"id":"root","type":"view","style":{style}}}"#);
        let scene = Scene::parse(json.as_bytes()).unwrap();
        assert_eq!(
            crate::surface_box::border(scene.root(), context()),
            expected
        );
    }

    for kind in ["row", "column", "stack"] {
        let json = format!(
            r#"{{"id":"root","type":"{kind}","layout":{{"padding":3}},"style":{{"borderWidth":5}},"children":[{{"id":"child","type":"view","layout":{{"width":20,"height":20}}}}]}}"#
        );
        let scene = Scene::parse(json.as_bytes()).unwrap();
        let mut measure = NativeMeasure::new(&scene, base(), context(), [100., 100.]).unwrap();
        let prepared = measure.prepare(&scene, [100., 100.], context()).unwrap();
        assert_eq!(prepared.tree().nodes()[1].origin, [8., 8.]);
        assert_eq!(prepared.tree().nodes()[1].size, [20., 20.]);
    }

    let reflow = Scene::parse(br#"{"id":"root","type":"column","children":[{"id":"text","type":"text","layout":{"width":80,"padding":3},"style":{"borderWidth":5},"props":{"text":"A wrapping line with several words"}},{"id":"tail","type":"view","layout":{"height":10}}]}"#).unwrap();
    let mut measure = NativeMeasure::new(&reflow, base(), context(), [100., 300.]).unwrap();
    let prepared = measure.prepare(&reflow, [100., 300.], context()).unwrap();
    let text = &prepared.text().items()[0];
    assert_eq!(text.origin(), [8., 8.]);
    assert_eq!(text.allocated()[0], 64.);
    let height = text.layout().size()[1] + 16.;
    assert!((prepared.tree().nodes()[1].size[1] - height).abs() < 0.01);
    assert!((prepared.tree().nodes()[2].origin[1] - height).abs() < 0.01);
    assert!(prepared.passes() <= 8);
}
