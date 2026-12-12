//! Capture only immutable pixel owners. Digest the grid and the exact PBGRA
//! bytes, avoiding PNG alpha roundoff and an extra full-frame encoding buffer.
use super::{check, invalid, Store};
use crate::{
    editor::RestoredPinLayers,
    pixels::{self, Pixels},
    session_document::pin_layers::{Manifest, Record},
    session_write::Error,
    viewport::checked_image_bytes,
};
use otter_runtime::pin_layers::{Layer, LayerError, LayerStack};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(in crate::desktop) struct Batch {
    pub(super) resources: HashMap<String, Pixels>,
    // Entries only refer to allocations pinned by resources, so addresses
    // cannot be reused during a batch. No global pointer cache or stale hash.
    by_storage: HashMap<((u32, u32), usize), String>,
}

impl Batch {
    pub(in crate::desktop) fn is_empty(&self) -> bool {
        self.resources.is_empty()
    }

    pub(in crate::desktop) fn capture(
        &mut self,
        stack: &LayerStack,
        cancel: &AtomicBool,
    ) -> Result<serde_json::Value, Error> {
        stack.validate().map_err(|_| Error::Window)?;
        let mut layers = Vec::with_capacity(stack.layers.len());
        for layer in &stack.layers {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let key = (layer.size, layer.pixels.as_ptr() as usize);
            let sha256 = if let Some(known) = self.by_storage.get(&key) {
                known.clone()
            } else {
                let sha256 = digest(layer.size, &layer.pixels, cancel).map_err(|err| {
                    if err.kind() == io::ErrorKind::Interrupted {
                        Error::Cancelled
                    } else {
                        Error::Window
                    }
                })?;
                let owner = self
                    .resources
                    .entry(sha256.clone())
                    .or_insert_with(|| layer.pixels.clone());
                if owner.same_storage(&layer.pixels) {
                    self.by_storage.insert(key, sha256.clone());
                }
                sha256
            };
            layers.push(Record {
                id: layer.id,
                name: layer.name.clone(),
                size: layer.size,
                offset: layer.offset,
                visible: layer.visible,
                locked: layer.locked,
                opacity: layer.opacity,
                sha256,
            });
        }
        serde_json::to_value(Manifest {
            size: stack.size,
            selected: stack.selected,
            layers,
        })
        .map_err(|_| Error::Window)
    }
}

#[derive(Default)]
pub(in crate::desktop) struct Reader {
    store: Option<Store>,
    cache: HashMap<String, Pixels>,
}

impl Reader {
    pub(in crate::desktop) fn restore(
        &mut self,
        path: Option<&Path>,
        manifest: &Manifest,
        cancel: &AtomicBool,
    ) -> io::Result<(RestoredPinLayers, crate::desktop::image::Image)> {
        check(cancel)?;
        if self.store.is_none() {
            let path =
                path.ok_or_else(|| invalid("Pin layers require an explicit session location"))?;
            self.store = Some(Store::open(path, false)?);
        }
        let store = self.store.as_ref().expect("opened pin store");
        let mut layers = Vec::with_capacity(manifest.layers.len());
        for item in &manifest.layers {
            check(cancel)?;
            let pixels = match self.cache.get(&item.sha256) {
                Some(pixels) => pixels.clone(),
                None => {
                    let pixels = read(store, item, cancel)?;
                    self.cache.insert(item.sha256.clone(), pixels.clone());
                    pixels
                }
            };
            layers.push(Layer {
                id: item.id,
                name: item.name.clone(),
                size: item.size,
                pixels,
                offset: item.offset,
                visible: item.visible,
                locked: item.locked,
                opacity: item.opacity,
            });
        }
        let stack = LayerStack {
            size: manifest.size,
            selected: manifest.selected,
            layers,
        };
        let proof = RestoredPinLayers::compose(stack, || cancel.load(Ordering::Acquire)).map_err(
            |error| match error {
                LayerError::Budget => io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    "Pin layer composition budget exceeded",
                ),
                LayerError::Cancelled => io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Pin layer composition cancelled",
                ),
                _ => invalid("Invalid saved pin layers"),
            },
        )?;
        let image = crate::desktop::image::Image {
            width: manifest.size.0,
            height: manifest.size.1,
            pixels: proof.composite().clone(),
        };
        Ok((proof, image))
    }
}

fn read(store: &Store, item: &Record, cancel: &AtomicBool) -> io::Result<Pixels> {
    let length = checked_image_bytes(item.size.0, item.size.1)
        .ok_or_else(|| invalid("Invalid pin layer dimensions"))?;
    let file = store.read(&item.sha256)?;
    if file.metadata()?.len() != length as u64 {
        return Err(invalid("Invalid saved pin layer length"));
    }
    let budget = || {
        io::Error::new(
            io::ErrorKind::OutOfMemory,
            "Pin layer decode budget exceeded",
        )
    };
    let mut lease = pixels::reserve(length).ok_or_else(budget)?;
    let bytes = crate::desktop::session_job::file::read_file(file, length, cancel)?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(budget());
    }
    if digest(item.size, &bytes, cancel)? != item.sha256 {
        return Err(invalid("Saved pin layer digest mismatch"));
    }
    Ok(Pixels::from_reserved(bytes, lease))
}

fn digest(size: (u32, u32), bytes: &[u8], cancel: &AtomicBool) -> io::Result<String> {
    let mut digest = Sha256::new();
    digest.update(b"otter.pin-layer.pbgra.v1");
    digest.update(size.0.to_le_bytes());
    digest.update(size.1.to_le_bytes());
    for chunk in bytes.chunks(64 * 1024) {
        check(cancel)?;
        if !otter_core::layer_raster::is_premultiplied(chunk) {
            return Err(invalid("Expected premultiplied pin layer pixels"));
        }
        digest.update(chunk);
    }
    Ok(format!("{:x}", digest.finalize()))
}
