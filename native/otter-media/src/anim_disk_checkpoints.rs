//! Lazy post-disposal checkpoints: retain a rolling cursor plus a bounded sparse index.
use crate::anim_sequence::{Decoder, RasterBudget};
use otter_core::pixels::Pixels;
use std::{io, sync::Mutex};

pub(crate) struct Point {
    pub next: usize,
    pub canvas: Pixels,
}

impl Point {
    pub fn capture(next: usize, reader: &dyn Decoder, budget: &RasterBudget) -> io::Result<Self> {
        let current = reader.canvas();
        let canvas = budget.raster(current.len(), |out| {
            out.copy_from_slice(current);
            Ok(())
        })?;
        Ok(Self { next, canvas })
    }

    fn refresh(&mut self, next: usize, reader: &dyn Decoder) {
        self.canvas
            .as_mut_unique()
            .expect("checkpoint pixels must not escape the cache")
            .copy_from_slice(reader.canvas());
        self.next = next;
    }
}

struct Marks {
    tail: Point,
    points: Vec<Point>,
}

pub(crate) struct DiskPoints(Mutex<Marks>);

impl DiskPoints {
    pub fn new(tail: Point, slots: usize) -> Self {
        Self(Mutex::new(Marks {
            tail,
            points: Vec::with_capacity(slots),
        }))
    }

    pub fn restore(&self, start: usize, reader: &mut dyn Decoder) -> usize {
        let marks = self.0.lock().unwrap();
        let sparse = marks.points.iter().rev().find(|p| p.next <= start);
        let nearest = if marks.tail.next <= start && sparse.is_none_or(|p| p.next < marks.tail.next)
        {
            Some(&marks.tail)
        } else {
            sparse
        };
        if let Some(point) = nearest {
            reader.restore(point.next, &point.canvas);
            point.next
        } else {
            0
        }
    }

    pub fn mark(&self, next: usize, reader: &dyn Decoder, budget: &RasterBudget) {
        let mut marks = self.0.lock().unwrap();
        // A sparse checkpoint is optional under shared pixel pressure. The
        // rolling cursor already has a lease and works without an allocation.
        if let Err(index) = marks.points.binary_search_by_key(&next, |p| p.next) {
            if let Ok(point) = Point::capture(next, reader, budget) {
                marks.points.insert(index, point);
            }
        }
    }

    pub fn advance(&self, next: usize, reader: &dyn Decoder) {
        self.0.lock().unwrap().tail.refresh(next, reader);
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().points.len()
    }
}
