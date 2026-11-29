//! Map visible physical presentation pixels back to the *ordinary export*
//! rectangle. Use half-open edges throughout; never measure monitor distance.
use super::super::ruler_surface::{Flat, Strip};
use crate::desktop::canvas::Canvas;
use otter_core::pixel_edge_measure::Surface;
use windows::core::Result;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Geometry {
    pub origin: [f64; 2],
    pub extent: [f64; 2],
    pub output: [u32; 2],
    pub client: [u32; 2],
    pub dpi: u32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) struct Reading {
    pub point: [i32; 2],
    pub edges: [u32; 4],
    pub size: [u32; 2],
    pub margins: [u32; 4],
    pub dpi: u32,
}
impl Geometry {
    pub fn local(c: &Canvas, client: [u32; 2], dpi: u32) -> Option<Self> {
        let size = c.editor.layers()?.size;
        let (x, y, w, h) = c
            .editor
            .annotation_frame()
            .map_or((0., 0., size.0 as f64, size.1 as f64), |r| {
                (r.x, r.y, r.width, r.height)
            });
        let factor = f64::from(dpi) / 96.;
        let zoom = f64::from(c.viewport.scale);
        Some(Self {
            origin: [
                (c.viewport.origin.x as f64 + x * zoom) * factor,
                (c.viewport.origin.y as f64 + y * zoom) * factor,
            ],
            extent: [w * zoom * factor, h * zoom * factor],
            output: [w.round().max(1.) as u32, h.round().max(1.) as u32],
            client,
            dpi,
        })
    }
    pub fn measure(
        self,
        p: [i32; 2],
        tolerance: u8,
        mut read: impl FnMut(Strip) -> Result<Flat>,
    ) -> Option<Reading> {
        let mut bounds = [[0; 2]; 2];
        for i in 0..2 {
            if !self.origin[i].is_finite()
                || !self.extent[i].is_finite()
                || self.extent[i] <= 0.
                || self.output[i] == 0
            {
                return None;
            }
            // Pixel centers strictly inside the cropped presentation, including
            // only the visible client portion when the image is panned.
            let lo = (self.origin[i] - 0.5)
                .ceil()
                .clamp(0., self.client[i] as f64) as i32;
            let hi = (self.origin[i] + self.extent[i] - 0.5)
                .ceil()
                .clamp(0., self.client[i] as f64) as i32;
            if !(lo..hi).contains(&p[i]) {
                return None;
            }
            bounds[i] = [lo as u32, hi as u32];
        }
        let [[x, r], [y, b]] = bounds;
        let row = read(Strip {
            x,
            y: p[1] as u32,
            w: r - x,
            h: 1,
        })
        .ok()?;
        let h = Surface::from_flattened_pbgra(&row.pixels, row.size[0], row.size[1])?.measure(
            p[0] as u32 - x,
            0,
            tolerance,
        )?;
        drop(row);
        let col = read(Strip {
            x: p[0] as u32,
            y,
            w: 1,
            h: b - y,
        })
        .ok()?;
        let v = Surface::from_flattened_pbgra(&col.pixels, col.size[0], col.size[1])?.measure(
            0,
            p[1] as u32 - y,
            tolerance,
        )?;
        let edges = [x + h.left, y + v.top, x + h.right + 1, y + v.bottom + 1];
        let project = |px: u32, i: usize| {
            (((px as f64 - self.origin[i]) / self.extent[i]) * self.output[i] as f64)
                .round()
                .clamp(0., self.output[i] as f64) as u32
        };
        let [left, top, right, bottom] = [
            project(edges[0], 0),
            project(edges[1], 1),
            project(edges[2], 0),
            project(edges[3], 1),
        ];
        Some(Reading {
            point: p,
            edges,
            size: [right - left, bottom - top],
            margins: [left, top, self.output[0] - right, self.output[1] - bottom],
            dpi: self.dpi,
        })
    }
}
