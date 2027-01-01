//! Host presentation, resource ownership and offscreen paint fixtures.
use super::NativeMeasure;
use crate::{
    surface_layout_tree::{Measure, Tree},
    surface_length::Context,
    surface_scene::Scene,
    surface_text::{Align, Style, Whitespace},
};
#[path = "surface_border_pixels_tests.rs"]
mod border_pixels;
#[path = "surface_border_sides_tests.rs"]
mod border_sides;
#[path = "surface_box_tests.rs"]
mod box_model;
#[path = "surface_button_tests.rs"]
mod button;
#[path = "surface_divider_tests.rs"]
mod divider;
#[path = "surface_hit_tests.rs"]
mod hit_tests;
#[path = "surface_icon_tests.rs"]
mod icon;
#[path = "surface_icon_pixels_tests.rs"]
mod icon_pixels;
#[path = "surface_image_measure_tests.rs"]
mod image_measure;
#[path = "surface_paint_pixels_tests.rs"]
mod paint_pixels;
#[path = "surface_text_pixels_tests.rs"]
mod pixels;
#[path = "surface_presentation_tests.rs"]
mod presentation;
#[path = "surface_progress_tests.rs"]
mod progress;
#[path = "surface_spacer_tests.rs"]
mod spacer;
#[path = "surface_switch_tests.rs"]
mod switch;
#[path = "surface_switch_visual_tests.rs"]
mod switch_visual;
#[path = "surface_visibility_tests.rs"]
mod visibility;
fn base() -> Style<'static> {
    Style {
        family: "Segoe UI",
        size: 16.,
        weight: 400,
        whitespace: Whitespace::Normal,
        align: Align::Start,
        line_height: None,
    }
}
fn context() -> Context {
    Context {
        axis: 400.,
        viewport: [800., 600.],
        container: [400., 300.],
        root_font: 16.,
        font: 16.,
        fraction: None,
    }
}
