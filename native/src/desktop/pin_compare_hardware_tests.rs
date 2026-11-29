//! One continuous offscreen readback -> official result -> protected compare
//! window path. It starts at the worker request, not at Loom or a user capture.
use super::*;
use crate::desktop::{capability_selection::Selection, image::Image, shader_native_image};
use crate::shader_hlsl::{self as gpu, Backend, SelectedBackend};
use std::sync::atomic::AtomicBool;

fn colors(rgba: &[u8]) -> Vec<COLORREF> {
    rgba.chunks_exact(4)
        .map(|p| COLORREF(u32::from_le_bytes([p[0], p[1], p[2], 0])))
        .collect()
}
fn verify(backend: Backend, expected: SelectedBackend) {
    workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::super::tests::pins();
        let mut rgba = Vec::new();
        for y in 0..8 {
            for x in 0..10 {
                rgba.extend([11 + x, 37 + y, 151 + x + y, 255]);
            }
        }
        let source_pixels: Vec<_> = rgba
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        let state = State::new(
            Some(Image {
                width: 10,
                height: 8,
                pixels: source_pixels.clone().into(),
            }),
            true,
        )
        .unwrap();
        let source = state.unit_id.clone();
        app.add_state(state, false).unwrap();
        let target = app.documents[2].state.unit_id.clone();
        let catalog = crate::desktop::node_menu::art_picker::tests::catalog(|raw| {
            let art = &mut raw["capabilities"]["artDefinitions"][0];
            art["metadata"] =
                serde_json::json!({"capabilities":{"preview":"shader","shaderInput":"main"}});
            art["inputs"] = serde_json::json!([{"name":"main","type":"image"}]);
        });
        let cap = catalog.handshake.capability(0).unwrap();
        let selection = Selection {
            parameters: crate::loom_parameter_state::Parameters::new(&cap).unwrap(),
            execution: cap.execution_config(None),
            identity: UnitId::parse("owned-shader-selection").unwrap(),
            catalog,
        };
        *app.documents[2].state.selected_art.borrow_mut() = Some(selection);
        app.workspace
            .add_link(crate::workspace::Link {
                id: UnitId::parse("owned-primary-link").unwrap(),
                from_unit: source,
                from_port: "output".into(),
                to_unit: target.clone(),
                to_port: "main".into(),
            })
            .unwrap();
        app.sync_display_frames();
        click(&mut app, &target, EFFECT, false);

        let req = gpu::Request {
            abi: gpu::ABI,
            source: "float4 otter_main(float2 uv){return u_input.Sample(otter_sampler,uv).bgra;}",
            width: 10,
            height: 8,
            textures: &[gpu::Texture {
                name: "input",
                width: 10,
                height: 8,
                rgba: &rgba,
            }],
            uniforms: &[],
        };
        let frame = gpu::process::render_in_test_harness(&req, backend, &|| false).unwrap();
        assert_eq!(frame.backend, expected);
        assert_eq!((frame.width, frame.height), (10, 8));
        // Swapping R/B on the GPU gives source BGRA as output straight RGBA.
        assert_eq!(&*frame.rgba, source_pixels);
        let prepared = shader_native_image::prepare(frame, &AtomicBool::new(false)).unwrap();
        let formal = prepared.image.pixels.clone();
        let request = crate::graph_requests::Request {
            id: UnitId::parse("owned-render-request").unwrap(),
            generation: 1,
        };
        {
            let mut results = app.documents[2].state.execution_results.borrow_mut();
            results.begin(request.clone());
            results
                .finish(&request, prepared.into_batch().unwrap())
                .unwrap();
            let committed = results.image_source("output_image").unwrap();
            assert!(committed.image.pixels.same_storage(&formal));
        }
        app.sync_display_frames();
        click(&mut app, &target, EFFECT, true);
        let win = app.pin_layout.comparison.as_ref().unwrap();
        ready(win);
        let h = win.route.hwnd.get().unwrap();
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        {
            let view = win.route.view.borrow();
            let frames = view.as_ref().unwrap().frames.as_ref().unwrap();
            for f in frames.iter() {
                assert_eq!((f.width, f.height), (10, 8));
            }
            assert_eq!(&*frames[0].pixels, source_pixels);
            assert_eq!(&*frames[1].pixels, &*formal);
        }
        let points: Vec<_> = (0..8)
            .flat_map(|y| (0..10).map(move |x| (10 * x + 5, 10 * y + 5)))
            .collect();
        SendMessageW(h, WM_KEYDOWN, Some(WPARAM(0x20)), None);
        assert_eq!(alignment::samples(win, &points), colors(&rgba));
        SendMessageW(h, WM_KEYUP, Some(WPARAM(0x20)), None);
        assert_eq!(alignment::samples(win, &points), colors(&source_pixels));
        SendMessageW(h, WM_CLOSE, None, None);
        assert!(win.route.hwnd.get().is_none());
        app.shutdown();
        eprintln!(
            "backend={expected:?} formal_port=output_image frame=10x8 paired_gdi_coordinates=80"
        );
    });
}
#[test]
#[ignore = "opt-in owned offscreen D3D12 and private comparison HWND"]
fn d3d12_formal_output_reaches_same_compare_coordinates() {
    verify(Backend::D3d12, SelectedBackend::D3d12);
}
#[test]
#[ignore = "opt-in owned offscreen D3D11 and private comparison HWND"]
fn d3d11_formal_output_reaches_same_compare_coordinates() {
    verify(Backend::D3d11, SelectedBackend::D3d11);
}
