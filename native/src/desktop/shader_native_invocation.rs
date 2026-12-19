//! Desktop-task adapter owning HLSL inputs; drivers, isolation, capacity, and the private protocol remain entirely with shader_hlsl.
use crate::{pixels::Pixels, shader_hlsl as hlsl};

pub struct Texture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Pixels,
}
pub struct Invocation {
    pub scope: Option<String>,
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub textures: Vec<Texture>,
    pub uniforms: Vec<(String, f32)>,
}
impl Invocation {
    #[inline(never)]
    fn borrow_parts(&self) -> (Vec<hlsl::Texture<'_>>, Vec<hlsl::Uniform<'_>>) {
        let textures = self
            .textures
            .iter()
            .map(|texture| hlsl::Texture {
                name: &texture.name,
                width: texture.width,
                height: texture.height,
                rgba: &texture.rgba,
            })
            .collect();
        let uniforms = self
            .uniforms
            .iter()
            .map(|(name, value)| hlsl::Uniform {
                name,
                value: *value,
            })
            .collect();
        (textures, uniforms)
    }

    fn with_request<T>(&self, use_request: impl FnOnce(&hlsl::Request<'_>) -> T) -> T {
        let (textures, uniforms) = self.borrow_parts();
        use_request(&hlsl::Request {
            abi: hlsl::ABI,
            source: &self.source,
            width: self.width,
            height: self.height,
            textures: &textures,
            uniforms: &uniforms,
        })
    }
    fn validate_counts(&self) -> hlsl::Result<()> {
        if self.textures.len() > 32 || self.uniforms.len() > 256 {
            return Err(hlsl::Error::Budget);
        }
        Ok(())
    }
    pub fn validate(&self) -> hlsl::Result<()> {
        self.validate_counts()?;
        self.with_request(hlsl::validate)
    }
    pub fn render(
        &self,
        stopped: &impl Fn() -> bool,
    ) -> Result<hlsl::Frame, hlsl::process::Failure> {
        self.validate_counts()
            .map_err(hlsl::process::Failure::Backend)?;
        self.with_request(|request| {
            if let Some(scope) = self.scope.as_deref().filter(|s| !s.is_empty()) {
                #[cfg(test)]
                return hlsl::session::render_scoped_in_test_harness(
                    scope,
                    request,
                    hlsl::Backend::Auto,
                    stopped,
                );
                #[cfg(not(test))]
                return hlsl::session::render_scoped(scope, request, hlsl::Backend::Auto, stopped);
            }
            #[cfg(test)]
            let result =
                hlsl::process::render_in_test_harness(request, hlsl::Backend::Auto, stopped);
            #[cfg(not(test))]
            let result = hlsl::process::render(request, hlsl::Backend::Auto, stopped);
            result
        })
    }
}
