//! Webcam PiP style, placement geometry, and corner interpolation.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PipShape {
    #[default]
    Circle,
    Squircle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PipSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl PipSize {
    pub fn ratio(self) -> f32 {
        [0.20, 0.27, 0.34][self as usize]
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let sizes = [Self::Small, Self::Medium, Self::Large];
        let i = self as usize;
        sizes[if delta >= 0 {
            (i + 1).min(2)
        } else {
            i.saturating_sub(1)
        }]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PipCorner {
    #[default]
    BottomRight,
    BottomLeft,
    TopLeft,
    TopRight,
}

impl PipCorner {
    pub fn target_uv(self) -> (f32, f32) {
        [(1.0, 1.0), (0.0, 1.0), (0.0, 0.0), (1.0, 0.0)][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipStyle {
    pub shape: PipShape,
    pub size: PipSize,
    pub corner: PipCorner,
    pub mirror: bool,
}

impl Default for PipStyle {
    fn default() -> Self {
        let (shape, size, corner) = (PipShape::Circle, PipSize::Medium, PipCorner::BottomRight);
        Self {
            shape,
            size,
            corner,
            mirror: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PipAnchor(f32, f32);

impl Default for PipAnchor {
    fn default() -> Self {
        Self::new(PipCorner::default())
    }
}

impl PipAnchor {
    pub fn new(c: PipCorner) -> Self {
        let (u, v) = c.target_uv();
        Self(u, v)
    }
    pub fn uv(self) -> (f32, f32) {
        (self.0, self.1)
    }
    pub fn step(&mut self, target: PipCorner) -> bool {
        let ((tu, tv), (u, v)) = (target.target_uv(), (self.0, self.1));
        if (tu - u).abs() < 0.002 && (tv - v).abs() < 0.002 {
            (self.0, self.1) = (tu, tv);
            return u != tu || v != tv;
        }
        (self.0, self.1) = (u + (tu - u) * 0.22, v + (tv - v) * 0.22);
        true
    }
}

pub fn pip_diameter(canvas_w: u32, canvas_h: u32, dpi_scale: f32, size: PipSize) -> u32 {
    let dpi = dpi_scale.clamp(0.5, 4.0);
    let short = canvas_w.min(canvas_h);
    let cap = short.saturating_sub(2).max(1) as f32;
    let min_d = (72.0 * dpi).min(cap);
    let max_d = (320.0 * dpi).min(cap).max(min_d);
    (short as f32 * size.ratio()).round().clamp(min_d, max_d) as u32
}

pub fn pip_rect_on_canvas(
    w: u32,
    h: u32,
    dpi_scale: f32,
    style: PipStyle,
    anchor_uv: (f32, f32),
) -> [i32; 4] {
    let dpi = dpi_scale.clamp(0.5, 4.0);
    let d = pip_diameter(w, h, dpi, style.size) as i32;
    let inset = (16.0 * dpi).round() as i32;
    let (max_x, max_y) = ((w as i32 - d - inset).max(0), (h as i32 - d - inset).max(0));
    let (min_x, min_y) = (inset.min(max_x), inset.min(max_y));
    let x = min_x + ((max_x - min_x) as f32 * anchor_uv.0.clamp(0.0, 1.0)).round() as i32;
    let y = min_y + ((max_y - min_y) as f32 * anchor_uv.1.clamp(0.0, 1.0)).round() as i32;
    [x, y, d, d]
}

#[inline]
pub fn pip_sdf(dx: f32, dy: f32, radius: f32, shape: PipShape) -> f32 {
    match shape {
        PipShape::Circle => dx.hypot(dy) - radius,
        PipShape::Squircle => {
            let corner_r = 0.24 * (2.0 * radius);
            let inner = (radius - corner_r).max(0.0);
            let (qx, qy) = (dx.abs() - inner, dy.abs() - inner);
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner_r
        }
    }
}
