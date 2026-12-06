//! Canvas pixels from actual children enter HWNDs through production image owners, not test-only renderers.
use super::{
    css_tests::{geometry, pixel, pixels},
    *,
};
use crate::surface_javascript::{canvas_tests::SOURCE, Frame};
fn install(window: &SurfaceWindow, frame: Frame) {
    let images = frame
        .images
        .into_iter()
        .map(|(id, image)| (id, crate::surface_image_paint::Bitmap::new(image).unwrap()))
        .collect();
    window.replace_with_images(frame.scene, images).unwrap();
}
impl SurfaceWindow {
    pub(crate) fn javascript_canvas_pixel_for_test(&self, x: usize, y: usize) -> [u8; 4] {
        pixel(&pixels(self), x, y).try_into().unwrap()
    }
}
#[test]
fn javascript_canvas_real_hwnd_pixels_nonuniform_fit_geometry_frames_resize_and_close() {
    let _serial = fixture::SERIAL.lock().unwrap();
    let _com = SurfaceWindow::javascript_apartment_for_test();
    let window = SurfaceWindow::new(
        Scene::parse(br#"{"id":"placeholder","type":"column"}"#).unwrap(),
        200,
        80,
    )
    .unwrap();
    let (mut session, frame) = Session::mount_in(
        fixture::binding(),
        SOURCE.into(),
        fixture::snapshot(3, 42),
        fixture::resources(),
        Some(window.viewport().unwrap()),
        &|| false,
    )
    .unwrap();
    let id = frame.scene.root().children()[0].id().to_owned();
    install(&window, frame);
    let width = window.viewport().unwrap().logical()[0] * 0.5;
    assert_eq!(geometry(&window, &id), Some(([0., 0.], [width, 40.])));
    assert_eq!(
        window.javascript_canvas_pixel_for_test(2, 2),
        [0, 255, 0, 255]
    );
    assert_eq!(
        window.javascript_canvas_pixel_for_test(85, 20),
        [0, 255, 0, 255]
    ); // fill rather than contain with black padding.
    install(&window, session.animation_frame(&|| false).unwrap());
    assert_eq!(
        window.javascript_canvas_pixel_for_test(2, 2),
        [255, 0, 0, 255]
    );
    let count = window.javascript_resize_report_for_test()["count"]
        .as_u64()
        .unwrap();
    unsafe {
        SetWindowPos(
            window.hwnd,
            None,
            0,
            0,
            300,
            100,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    let viewport = window.viewport().unwrap();
    let resized_width = viewport.logical()[0] * 0.5;
    assert!(resized_width > width);
    session.set_viewport(viewport).unwrap();
    install(&window, session.animation_frame(&|| false).unwrap());
    assert_eq!(
        geometry(&window, &id),
        Some(([0., 0.], [resized_width, 40.]))
    );
    let report = window.javascript_resize_report_for_test();
    assert_eq!(report["count"], count + 1);
    assert!((report["bounds"].as_f64().unwrap() - f64::from(resized_width)).abs() < 0.01);
    install(&window, session.animation_frame(&|| false).unwrap());
    assert_eq!(
        window.javascript_canvas_pixel_for_test(2, 2),
        [0, 255, 0, 255]
    );
    session.dispose(&|| false).unwrap();
    window.close().unwrap();
    assert!(!window.is_alive());
}
