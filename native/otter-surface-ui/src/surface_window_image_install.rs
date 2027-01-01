//! Installed resources for authorized windows; transfer with the same Grant on consumption, holding no network-task slot and projecting current snapshots.
use super::*;
use crate::{
    surface_image_paint::Bitmap,
    surface_presentation::Images,
    surface_resource_runtime::request::{Key, Request},
    surface_scene::{Kind, Node, Scene},
};
use std::{collections::HashMap, rc::Rc};
use windows::Win32::Foundation::E_INVALIDARG;
pub(in crate::surface_authorized_window) struct Installed {
    pub request: Request,
    bitmap: Rc<Bitmap>,
}
pub(in crate::surface_authorized_window) type InstalledImages = HashMap<Key, Rc<Installed>>;
pub(in crate::surface_authorized_window) fn parse_scene_envelope(
    snapshot: &serde_json::value::RawValue,
) -> Option<Scene> {
    struct Envelope<'a> {
        scene: &'a serde_json::value::RawValue,
    }
    otter_core::impl_json_object! {
        for Envelope<'a> (allow_unknown) {
            req "scene" => scene: &'a serde_json::value::RawValue,
        }
    }
    let envelope: Envelope<'_> = serde_json::from_str(snapshot.get()).ok()?;
    Scene::parse(envelope.scene.get().as_bytes()).ok()
}
fn projection(current: &MountedSurface, installed: &InstalledImages) -> Result<(Scene, Images)> {
    let scene = parse_scene_envelope(&current.snapshot)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid image scene envelope"))?;
    fn visit(node: &Node, installed: &InstalledImages, images: &mut Images) {
        if !node.visible() {
            return;
        }
        if node.kind() == Kind::Image {
            if let Some(key) = crate::surface_resource_runtime::request::inline::key(node) {
                if let Some(entry) = installed.get(&key) {
                    images.insert(node.id().to_owned(), entry.bitmap.clone());
                }
            }
            return;
        }
        for child in node.visible_children() {
            visit(child, installed, images);
        }
    }
    let mut images = Images::new();
    visit(scene.root(), installed, &mut images);
    Ok((
        scene.with_image_availability(|id| images.contains_key(id)),
        images,
    ))
}
impl AuthorizedWindow {
    #[cfg(any(test, feature = "test-support"))]
    pub fn image_placeholder_for_test(&self, id: &str) -> Option<bool> {
        self.window.image_placeholder_for_test(id)
    }
    /// Accept Ready only for the current window/scene and same Grant; errors consume it terminally without requeuing Ready.
    pub fn install_resource(
        &mut self,
        ready: Ready,
        now: u64,
    ) -> std::result::Result<(), ImageError> {
        let current = self.resource_mount(now)?;
        let (request, pixels, logical_size) = ready
            .transfer_image(&self.lease, &current, now)
            .map_err(ImageError::Ready)?;
        let bitmap = Bitmap::with_logical_size(pixels, logical_size).map_err(ImageError::Window)?;
        let mut next = self.images.borrow().clone();
        if !next.contains_key(&request.key()) && next.len() >= 64 {
            return Err(ImageError::Resource(ResourceError::Limit));
        }
        next.insert(request.key(), Rc::new(Installed { request, bitmap }));
        self.commit_images(&current, next)
            .map_err(ImageError::Window)?;
        // HWND may synchronously reenter; the same Grant's window lease still handles revocation, not pre-consumption checks.
        self.refresh(now).map_err(ImageError::Window)?;
        if !self.is_alive() || self.stopped.is_some() {
            return Err(ImageError::Inactive);
        }
        Ok(())
    }
    fn commit_images(&mut self, current: &MountedSurface, images: InstalledImages) -> Result<()> {
        let (scene, projected) = projection(current, &images)?;
        if let Err(error) = self.window.refresh_images(scene, projected) {
            // Same-scene image updates may also fail after HWND commit; do not expose partially committed state.
            let _ = self.close();
            return Err(error);
        }
        if !self.is_alive() {
            self.images.get_mut().clear();
            self.resources.get_mut().take();
            return Err(Error::new(
                E_FAIL,
                "Surface closed during image installation",
            ));
        }
        *self.images.get_mut() = images;
        Ok(())
    }
    pub(in crate::surface_authorized_window) fn refresh_images(&mut self, now: u64) -> Result<()> {
        if self.images.get_mut().is_empty() {
            return Ok(());
        }
        // Do not call resource_mount/refresh recursively; end RefCell borrows before HWND calls.
        let current = self
            .resources
            .borrow()
            .as_ref()
            .and_then(|snapshot| snapshot.mount(self.binding(), self.snapshot_revision).ok());
        let Some(current) = current else {
            return self.close();
        };
        let mut next = self.images.borrow().clone();
        // Hash the original snapshot only once per refresh, not reparsing/copying the whole Scene for each inline image.
        let digest = next
            .keys()
            .any(|key| matches!(key, Key::Node(_)))
            .then(|| crate::surface_resource_runtime::request::inline::digest(&current));
        next.retain(|_, image| {
            image
                .request
                .validate_with_digest(&self.lease, &current, now, digest.as_ref())
                .is_ok()
        });
        if next.len() != self.images.borrow().len() {
            self.commit_images(&current, next)?;
        }
        Ok(())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn installed_images_for_test(&self) -> usize {
        self.images.borrow().len()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn installed_image_size_for_test(&self, node: &str) -> Option<[f32; 2]> {
        self.images
            .borrow()
            .get(&Key::Node(node.to_owned()))
            .map(|image| image.bitmap.natural_size())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn uploaded_images_for_test(&self) -> usize {
        self.images
            .borrow()
            .values()
            .filter(|image| image.bitmap.uploaded_for_test())
            .count()
    }
}
