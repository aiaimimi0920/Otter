//! Watermark only the final flattened export surface; no canvas, window or
//! process handles enter this layer. Persist the pattern, never its expansion.
use super::*;
use otter_core::{
    watermark_layout::{self, Anchor, Layout},
    watermark_text,
};
use std::sync::atomic::{AtomicBool, Ordering};
#[path = "watermark_glyphs.rs"]
mod glyphs;
#[path = "export_watermark_time.rs"]
mod time;
pub(in crate::desktop) use time::Clock;

#[derive(Clone, Copy)]
pub(in crate::desktop) struct Layer<'a> {
    pub settings: &'a Settings,
    pub app: Option<&'a str>,
    pub clock: &'a Clock,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(in crate::desktop) struct Settings {
    pub enabled: bool,
    pub pattern: String,
    pub position: u8,
    pub angle: i16,
    pub step: [u32; 2],
    pub size: u8,
    pub rgb: u32,
    pub opacity: u8,
    pub invisible: otter_core::invisible_watermark::Config,
}
otter_core::impl_json_object! {
    for Settings (deny_unknown) {
        req "enabled" => enabled: bool,
        req "pattern" => pattern: String,
        req "position" => position: u8,
        req "angle" => angle: i16,
        req "step" => step: [u32; 2],
        req "size" => size: u8,
        req "rgb" => rgb: u32,
        req "opacity" => opacity: u8,
        def "invisible" => invisible: otter_core::invisible_watermark::Config,
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            pattern: "Otter".into(),
            position: 4,
            angle: -30,
            step: [240, 144],
            size: 32,
            rgb: 0xffffff,
            opacity: 65,
            invisible: Default::default(),
        }
    }
}
fn invalid() -> Error {
    Error::new(E_INVALIDARG, crate::ui_text::text("watermark-invalid"))
}
impl Settings {
    pub fn has_any(&self) -> bool {
        self.enabled || self.invisible.enabled
    }
    pub fn valid(&self) -> bool {
        watermark_text::validate(&self.pattern).is_ok()
            && self.position <= 5
            && (-45..=45).contains(&self.angle)
            && self.step.iter().all(|n| (48..=1_000_000).contains(n))
            && (8..=96).contains(&self.size)
            && self.rgb <= 0xffffff
            && (5..=80).contains(&self.opacity)
            && self.invisible.valid()
    }
    fn layout(&self) -> Layout {
        match self.position {
            0 => Layout::Tile {
                angle: self.angle,
                step: self.step,
            },
            1 => Layout::Badge(Anchor::TopLeft),
            2 => Layout::Badge(Anchor::TopRight),
            3 => Layout::Badge(Anchor::BottomLeft),
            4 => Layout::Badge(Anchor::BottomRight),
            _ => Layout::Badge(Anchor::BottomCenter),
        }
    }
    pub fn app(&self, resolve: &dyn Fn() -> Option<String>) -> Option<String> {
        let needs_app = (self.enabled && self.pattern.contains("{sourceApp}"))
            || (self.invisible.enabled && self.invisible.pattern.contains("{sourceApp}"));
        (self.valid() && needs_app).then(resolve).flatten()
    }
}
pub(in crate::desktop) fn paint_default(
    bitmap: &IWICBitmap,
    settings: &Settings,
    stop: &AtomicBool,
) -> Result<()> {
    if !settings.enabled {
        return Ok(());
    }
    unsafe {
        paint(
            bitmap,
            Layer {
                settings,
                app: None,
                clock: &Clock::default(),
            },
            stop,
        )
    }
}
/// Only for user-facing disk outputs that already own a flat PNG. Never mutate the shared bytes.
pub(in crate::desktop) fn disk_png(
    png: crate::pixels::Pixels,
    stop: &AtomicBool,
) -> std::result::Result<crate::pixels::Pixels, String> {
    let mark = crate::desktop::export_job::ExportPreference::current()?.mark;
    disk_png_with(png, &mark, &Clock::default(), stop)
}
pub(in crate::desktop) fn disk_png_with(
    png: crate::pixels::Pixels,
    mark: &Settings,
    clock: &Clock,
    stop: &AtomicBool,
) -> std::result::Result<crate::pixels::Pixels, String> {
    if !mark.has_any() {
        return Ok(png);
    }
    let _apt = Apartment::new().map_err(|e| e.to_string())?;
    let image = Image::from_encoded(&png).map_err(|e| e.to_string())?;
    codec::Source {
        image,
        editor: Default::default(),
        opacity: 1.,
        style: Default::default(),
    }
    .encode_wrapped(
        codec::Format::Png,
        None,
        Some(Layer {
            settings: mark,
            app: None,
            clock,
        }),
        stop,
        |_, _| Ok(()),
    )
    .map_err(|e| e.to_string())
}
pub(in crate::desktop) fn embed_invisible_bgra(
    pixels: &mut [u8],
    [width, height]: [u32; 2],
    Layer {
        settings: s,
        app,
        clock,
    }: Layer<'_>,
    lossy: bool,
) -> Result<()> {
    if !s.valid() {
        return Err(invalid());
    }
    if !s.invisible.enabled {
        return Ok(());
    }
    let payload = invisible_payload(
        [width, height],
        Layer {
            settings: s,
            app,
            clock,
        },
    )?;
    let alg = s.invisible.effective_algorithm(lossy);
    // Skip gracefully only if a tiny icon lacks enough carrier blocks; never corrupt pixels.
    match otter_core::invisible_watermark::embed_bgra(
        pixels,
        width,
        height,
        &payload,
        alg,
        s.invisible.strength,
        &s.invisible.key,
    ) {
        Ok(()) | Err(otter_core::invisible_watermark::Error::ImageTooSmall) => Ok(()),
        Err(_) => Err(invalid()),
    }
}

pub(super) fn invisible_payload([width, height]: [u32; 2], layer: Layer<'_>) -> Result<String> {
    watermark_text::render(
        &layer.settings.invisible.pattern,
        &layer.clock.context(width, height)?,
        || layer.app,
    )
    .map_err(|e| match e {
        watermark_text::Error::SourceUnavailable => {
            Error::new(E_INVALIDARG, crate::ui_text::text("watermark-no-source"))
        }
        _ => invalid(),
    })
}

pub(in crate::desktop) unsafe fn paint(
    bitmap: &IWICBitmap,
    layer: Layer<'_>,
    stop: &AtomicBool,
) -> Result<()> {
    let (mut w, mut h) = (0, 0);
    bitmap.GetSize(&mut w, &mut h)?;
    paint_scaled(bitmap, layer, stop, [w, h])
}
pub(in crate::desktop) unsafe fn paint_scaled(
    bitmap: &IWICBitmap,
    Layer {
        settings: s,
        app,
        clock,
    }: Layer<'_>,
    stop: &AtomicBool,
    [width, height]: [u32; 2],
) -> Result<()> {
    if !s.valid() {
        return Err(invalid());
    }
    if !s.enabled {
        return Ok(());
    }
    let (mut w, mut h) = (0, 0);
    bitmap.GetSize(&mut w, &mut h)?;
    let (sx, sy) = (w as f32 / width as f32, h as f32 / height as f32);
    let text = watermark_text::render(&s.pattern, &clock.context(width, height)?, || app).map_err(
        |e| match e {
            watermark_text::Error::SourceUnavailable => {
                Error::new(E_INVALIDARG, crate::ui_text::text("watermark-no-source"))
            }
            _ => invalid(),
        },
    )?;
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let (size, runs) = glyphs::shape(&factory, &text, s.size)?;
    let target = factory.CreateWicBitmapRenderTarget(
        bitmap,
        &D2D1_RENDER_TARGET_PROPERTIES {
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        },
    )?;
    let a = f32::from(s.opacity) / 100.;
    let [_, r, g, b] = s.rgb.to_be_bytes();
    let color = D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    };
    let inverse = if color.r * 0.299 + color.g * 0.587 + color.b * 0.114 > 0.5 {
        0.
    } else {
        1.
    };
    let fill = target.CreateSolidColorBrush(&color, None)?;
    let edge = target.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: inverse,
            g: inverse,
            b: inverse,
            a,
        },
        None,
    )?;
    super::super::render_frame::draw(&target, || {
        let _clip = super::super::render_frame::Clip::push(
            &target,
            &D2D_RECT_F {
                left: 0.,
                top: 0.,
                right: w as f32,
                bottom: h as f32,
            },
        );
        watermark_layout::visit([width, height], size, s.layout(), |p| {
            if stop.load(Ordering::Acquire) {
                return;
            }
            let (sin, cos) = (p.angle as f32).to_radians().sin_cos();
            if matches!(s.layout(), Layout::Badge(_)) {
                // Give glyphs one continuous contrasting field rather than
                // letting busy source detail show through every counter.
                let mut identity = Default::default();
                target.GetTransform(&mut identity);
                identity.M11 = 1.;
                identity.M22 = 1.;
                identity.M12 = 0.;
                identity.M21 = 0.;
                identity.M31 = 0.;
                identity.M32 = 0.;
                target.SetTransform(&identity);
                let [cx, cy] = p.center.map(|v| v as f32);
                let [hw, hh] = size.map(|v| v as f32 / 2.);
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: (cx - hw - 5.) * sx,
                            top: (cy - hh - 2.) * sy,
                            right: (cx + hw + 5.) * sx,
                            bottom: (cy + hh + 2.) * sy,
                        },
                        radiusX: 4. * sx,
                        radiusY: 4. * sy,
                    },
                    &edge,
                );
            }
            for run in &runs {
                let x = run.baseline[0] - size[0] as f32 / 2.;
                let y = run.baseline[1] - size[1] as f32 / 2.;
                let mut matrix = Default::default();
                target.GetTransform(&mut matrix);
                matrix.M11 = cos * sx;
                matrix.M12 = sin * sy;
                matrix.M21 = -sin * sx;
                matrix.M22 = cos * sy;
                matrix.M31 = (p.center[0] as f32 + x * cos - y * sin) * sx;
                matrix.M32 = (p.center[1] as f32 + x * sin + y * cos) * sy;
                target.SetTransform(&matrix);
                target.DrawGeometry(&run.path, &edge, (s.size as f32 / 10.).max(2.), None);
                target.FillGeometry(&run.path, &fill, None);
            }
        })
        .map_err(|_| invalid())?;
        if stop.load(Ordering::Acquire) {
            return Err(Error::new(
                windows::Win32::Foundation::E_ABORT,
                "Export cancelled",
            ));
        }
        Ok(())
    })
}
