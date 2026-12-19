//! Commands only mutate a private candidate; the host publishes it together with its composite.
use super::*;

#[derive(Clone, Debug)]
pub enum Edit {
    Select(u64),
    Rename(String),
    ToggleVisible,
    ToggleLock,
    Opacity(u8),
    Raise,
    Lower,
    Reorder(Vec<u64>),
    Move(i32, i32),
    Rotate90,
    Scale(u32),
    Blank,
    Duplicate,
    Delete,
    MergeDown,
    Stroke {
        points: Vec<Position>,
        radius: u32,
        color: Option<[u8; 4]>,
    },
    CopyRect {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    CopyMask(Pixels),
}

impl LayerStack {
    pub fn edited(&self, edit: Edit) -> Outcome<Self> {
        self.validate()?;
        let i = self.index(self.selected)?;
        let active = &self.layers[i];
        if active.locked
            && !matches!(
                edit,
                Edit::Select(_)
                    | Edit::ToggleLock
                    | Edit::Reorder(_)
                    | Edit::Blank
                    | Edit::Duplicate
                    | Edit::CopyRect { .. }
                    | Edit::CopyMask(_)
            )
        {
            return Err(LayerError::Locked);
        }
        let mut next = self.clone();
        let current = &mut next.layers[i];
        match edit {
            Edit::Select(id) => next.selected = id,
            Edit::Rename(name) => current.name = name.trim().to_owned(),
            Edit::ToggleVisible => current.visible = !active.visible,
            Edit::ToggleLock => current.locked = !active.locked,
            Edit::Opacity(v) => current.opacity = v,
            Edit::Raise | Edit::Lower => {
                let other = if matches!(edit, Edit::Raise) {
                    i + 1
                } else {
                    i.checked_sub(1).ok_or(LayerError::Boundary)?
                };
                if other >= self.layers.len() {
                    return Err(LayerError::Boundary);
                }
                if self.layers[other].locked {
                    return Err(LayerError::Locked);
                }
                next.layers.swap(i, other);
            }
            Edit::Reorder(order) => {
                if order.len() != self.layers.len() {
                    return Err(LayerError::Invalid);
                }
                let mut reordered = Vec::with_capacity(order.len());
                for id in order {
                    let pos = self.index(id)?;
                    reordered.push(self.layers[pos].clone());
                }
                next.layers = reordered;
            }
            Edit::Move(dx, dy) => {
                let (x, y) = active.offset;
                current.offset = (
                    x.checked_add(dx).ok_or(LayerError::Invalid)?,
                    y.checked_add(dy).ok_or(LayerError::Invalid)?,
                );
            }
            Edit::Rotate90 => current.put(active.plane().transformed(true, 100)?),
            Edit::Scale(percent) => current.put(active.plane().transformed(false, percent)?),
            Edit::Blank => {
                let id = self.next_id()?;
                let plane = Plane {
                    size: self.size,
                    pixels: layer_raster::blank(self.size)?,
                    offset: (0, 0),
                };
                next.layers
                    .insert(i + 1, Layer::new(id, format!("#{}", id), plane));
                next.selected = id;
            }
            Edit::Duplicate => {
                let mut copy = active.clone();
                copy.id = self.next_id()?;
                copy.locked = false;
                next.selected = copy.id;
                next.layers.insert(i + 1, copy);
            }
            Edit::Delete => {
                if self.layers.len() == 1 {
                    return Err(LayerError::Boundary);
                }
                next.layers.remove(i);
                next.selected = next.layers[i.saturating_sub(1)].id;
            }
            Edit::MergeDown => {
                if i == 0 {
                    return Err(LayerError::Boundary);
                }
                let lower = &self.layers[i - 1];
                if lower.locked {
                    return Err(LayerError::Locked);
                }
                if !active.visible || !lower.visible {
                    return Err(LayerError::Boundary);
                }
                let pixels = self.compose_part(
                    &self.layers[i - 1..=i],
                    &crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
                )?;
                let plane = Plane {
                    size: self.size,
                    pixels,
                    offset: (0, 0),
                };
                next.layers[i - 1] = Layer::new(lower.id, lower.name.clone(), plane);
                next.layers.remove(i);
                next.selected = lower.id;
            }
            Edit::Stroke {
                points,
                radius,
                color,
            } => {
                if !active.visible || active.opacity == 0 {
                    return Err(LayerError::Empty);
                }
                current.put(active.plane().painted(&points, radius, color)?);
            }
            Edit::CopyRect { .. } | Edit::CopyMask(_) => {
                let id = self.next_id()?;
                let visible = Plane {
                    size: self.size,
                    offset: (0, 0),
                    pixels: self.compose(crate::blur::cancel_check(&crate::blur::NEVER_CANCEL))?,
                };
                let selected = match edit {
                    Edit::CopyRect {
                        x,
                        y,
                        width,
                        height,
                    } => visible.region((x, y), (width, height))?,
                    Edit::CopyMask(mask) => visible.selected_pixels(&mask)?,
                    _ => unreachable!(),
                };
                next.layers
                    .push(Layer::new(id, format!("#{}", id), selected));
                next.selected = id;
            }
        }
        next.validate()?;
        Ok(next)
    }
}
