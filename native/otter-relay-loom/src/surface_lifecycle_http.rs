//! Background-only lifecycle HTTP; active requires actual UI mount confirmation, never automatic reporting from remount.
use super::*;
use crate::{surface_lifecycle_owner::Owner, surface_live_binding::Lifecycle};
impl Control<'_> {
    pub fn transition_surface(&self, owner: &mut Owner, state: Lifecycle) -> Result<(), Error> {
        let binding = owner.binding();
        if binding.origin() != self.client.origin() || binding.device() != self.session.device_id()
        {
            return Err(Error::SurfaceBinding(
                crate::surface_live_binding::Error::Identity,
            ));
        }
        if matches!(binding.instance(), "." | "..") {
            return Err(Error::Input);
        }
        let mut url = url::Url::parse("https://path.invalid/").map_err(|_| Error::Input)?;
        url.path_segments_mut()
            .map_err(|_| Error::Input)?
            .clear()
            .extend([
                "v1",
                "surfaces",
                "instances",
                binding.instance(),
                "lifecycle",
            ]);
        let instance = binding.instance().to_owned();
        let attachment = binding.attachment().to_owned();
        let revision = owner.begin(state).map_err(Error::SurfaceLifecycle)?;
        let body = otter_core::json_vec_obj! {
            "attachmentId" => attachment,
            "instanceId" => instance,
            "protocolVersion" => "loom.surface.v1",
            "revision" => revision,
            "state" => state,
        }
        .map_err(|_| Error::Input)?;
        // Every error from here onward preserves unknown; do not infer remote commit status from HTTP errors.
        let bytes = self.send("POST", url.path(), &body, Duration::from_secs(10))?;
        owner
            .acknowledge(&bytes, state, revision)
            .map_err(Error::SurfaceLifecycle)
    }
    pub fn recover_surface(&self, owner: &mut Owner) -> Result<MountedSurface, Error> {
        if owner.disposed() {
            return Err(Error::SurfaceLifecycle(
                crate::surface_lifecycle_owner::Error::Disposed,
            ));
        }
        if owner.binding().origin() != self.client.origin()
            || owner.binding().device() != self.session.device_id()
        {
            return Err(Error::SurfaceBinding(
                crate::surface_live_binding::Error::Identity,
            ));
        }
        owner.begin_recovery().map_err(Error::SurfaceLifecycle)?;
        let mounted = self.remount_surface(owner.binding())?;
        owner
            .recover(mounted.binding.clone())
            .map_err(Error::SurfaceLifecycle)?;
        Ok(mounted)
    }
}
