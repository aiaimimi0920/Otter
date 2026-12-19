//! An ordered, bounded raster document. IDs belong to the document, not to HWNDs or row indices.
pub use crate::layer_raster::LayerError;
use crate::{
    layer_raster::{self, Outcome, Plane, Position, Size},
    pixels::Pixels,
    viewport::checked_image_bytes,
};
#[path = "pin_layer_edit.rs"]
mod edit;
pub use edit::Edit;

pub const MAX_LAYERS: usize = 64;

#[derive(Clone, Debug)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub size: Size,
    pub pixels: Pixels,
    pub offset: Position,
    pub visible: bool,
    pub locked: bool,
    pub opacity: u8,
}

#[derive(Clone, Debug)]
pub struct LayerStack {
    pub size: Size,
    pub layers: Vec<Layer>,
    pub selected: u64,
}

impl Layer {
    pub fn new(id: u64, name: String, plane: Plane) -> Self {
        Self {
            id,
            name,
            size: plane.size,
            pixels: plane.pixels,
            offset: plane.offset,
            visible: true,
            locked: false,
            opacity: 255,
        }
    }
    pub fn plane(&self) -> Plane {
        Plane {
            size: self.size,
            pixels: self.pixels.clone(),
            offset: self.offset,
        }
    }
    fn put(&mut self, plane: Plane) {
        self.size = plane.size;
        self.pixels = plane.pixels;
        self.offset = plane.offset;
    }
    fn valid(&self) -> bool {
        self.id != 0
            && self.plane().valid()
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= 128
            && !self.name.chars().any(char::is_control)
    }
}

impl LayerStack {
    pub fn from_base(size: Size, pixels: Pixels, name: String) -> Outcome<Self> {
        let stack = Self {
            size,
            layers: vec![Layer::new(
                1,
                name,
                Plane {
                    size,
                    pixels,
                    offset: (0, 0),
                },
            )],
            selected: 1,
        };
        stack.validate()?;
        Ok(stack)
    }
    pub fn validate(&self) -> Outcome<()> {
        if checked_image_bytes(self.size.0, self.size.1).is_none()
            || !(1..=MAX_LAYERS).contains(&self.layers.len())
            || self.index(self.selected).is_err()
        {
            return Err(LayerError::Invalid);
        }
        let mut ids = std::collections::HashSet::new();
        if self.layers.iter().any(|l| !l.valid() || !ids.insert(l.id)) {
            return Err(LayerError::Invalid);
        }
        Ok(())
    }
    pub fn index(&self, id: u64) -> Outcome<usize> {
        self.layers
            .iter()
            .position(|l| l.id == id)
            .ok_or(LayerError::Invalid)
    }
    pub fn hit(&self, p: Position) -> Option<u64> {
        if p.0 as u32 >= self.size.0 || p.1 as u32 >= self.size.1 {
            return None;
        }
        self.layers
            .iter()
            .rev()
            .find(|l| l.visible && layer_raster::mul(l.plane().alpha_at(p), l.opacity) != 0)
            .map(|l| l.id)
    }
    pub fn compose(&self, stop: impl Fn() -> bool) -> Outcome<Pixels> {
        self.compose_ref(&stop)
    }
    pub fn compose_ref<F: Fn() -> bool>(&self, stop: &F) -> Outcome<Pixels> {
        self.validate()?;
        self.compose_part(&self.layers, stop)
    }
    fn compose_part<F: Fn() -> bool>(&self, layers: &[Layer], stop: &F) -> Outcome<Pixels> {
        let visible = layers
            .iter()
            .filter(|l| l.visible && l.opacity != 0)
            .map(|l| (l.plane(), l.opacity));
        layer_raster::compose(self.size, visible, stop)
    }
    /// Copies use only the selected on-canvas image. A move deletes the source:
    /// preserve editable alpha and reject any move that would discard pixels.
    pub fn detached(&self, id: u64, copy: bool) -> Outcome<(Plane, u8)> {
        self.validate()?;
        let source = &self.layers[self.index(id)?];
        if source.locked && !copy {
            return Err(LayerError::Locked);
        }
        if !source.visible || source.opacity == 0 {
            return Err(LayerError::Empty);
        }
        if !copy {
            let plane = source.plane().trimmed()?;
            let (x, y) = plane.offset;
            if x < 0
                || y < 0
                || x as u32 + plane.size.0 > self.size.0
                || y as u32 + plane.size.1 > self.size.1
            {
                return Err(LayerError::Clipped);
            }
            return Ok((plane, source.opacity));
        }
        let pixels = self.compose_part(
            std::slice::from_ref(source),
            &crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
        )?;
        let plane = Plane {
            size: self.size,
            offset: (0, 0),
            pixels,
        }
        .trimmed()?;
        Ok((plane, 255))
    }
    pub fn adding(&self, name: String, plane: Plane) -> Outcome<Self> {
        self.adding_with_opacity(name, plane, 255)
    }
    pub fn adding_with_opacity(&self, name: String, plane: Plane, opacity: u8) -> Outcome<Self> {
        self.validate()?;
        let mut next = self.clone();
        let id = self.next_id()?;
        let mut layer = Layer::new(id, name, plane);
        layer.opacity = opacity;
        next.layers.push(layer);
        next.selected = id;
        next.validate()?;
        Ok(next)
    }
    fn next_id(&self) -> Outcome<u64> {
        if self.layers.len() >= MAX_LAYERS {
            return Err(LayerError::Budget);
        }
        self.layers
            .iter()
            .map(|l| l.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(LayerError::Invalid)
    }
    /// For an internal move either both candidate documents are produced or neither changes.
    pub fn transfer(
        &self,
        id: u64,
        target: &Self,
        offset: Position,
        copy: bool,
    ) -> Outcome<(Option<Self>, Self)> {
        let (mut layer, opacity) = self.detached(id, copy)?;
        layer.offset = offset;
        let dest = target.adding_with_opacity(
            self.layers[self.index(id)?].name.clone(),
            layer,
            opacity,
        )?;
        let source = if copy { None } else { Some(self.removing(id)?) };
        Ok((source, dest))
    }
    pub fn removing(&self, id: u64) -> Outcome<Self> {
        let mut selected = self.clone();
        selected.selected = id;
        selected.edited(Edit::Delete)
    }
}
#[cfg(test)]
#[path = "pin_layer_tests.rs"]
mod tests;
