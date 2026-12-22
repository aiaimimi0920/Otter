//! Additive W3-6 preferences for pure-local Vault Markdown direct export and AI visual optimization.
use serde::Serialize;

pub const DEFAULT_VAULT_TEMPLATE: &str = "![[{{name}}]]";
pub const VAULT_PRESET_OBSIDIAN: &str = "![[{{name}}]]";
pub const VAULT_PRESET_MARKDOWN: &str = "![{{stem}}](./assets/{{name}})";
pub const MAX_VAULT_DIR_LEN: usize = 1024;
pub const MAX_VAULT_TEMPLATE_LEN: usize = 512;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VaultImageFormat {
    #[default]
    Png,
    Webp,
}

impl VaultImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }
}

crate::impl_json_enum! {
    for VaultImageFormat {
        "png" => Png,
        "webp" => Webp,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultExportPrefs {
    pub directory: String,
    pub template: String,
    pub format: VaultImageFormat,
}

impl Default for VaultExportPrefs {
    fn default() -> Self {
        Self {
            directory: String::new(),
            template: DEFAULT_VAULT_TEMPLATE.to_owned(),
            format: VaultImageFormat::Png,
        }
    }
}

impl VaultExportPrefs {
    pub fn is_configured(&self) -> bool {
        !self.directory.trim().is_empty()
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let dir = self.directory.trim();
        if !dir.is_empty() {
            if dir.len() > MAX_VAULT_DIR_LEN {
                return Err("vault_directory_too_long");
            }
            if dir.bytes().any(|b| b < 0x20 || b == 0x7f) {
                return Err("vault_directory_control_char");
            }
            if dir.starts_with(r"\\") || dir.starts_with("//") {
                return Err("vault_directory_unc_or_device_rejected");
            }
            let bytes = dir.as_bytes();
            let drive_abs = bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && (bytes[2] == b'\\' || bytes[2] == b'/');
            if !drive_abs {
                return Err("vault_directory_must_be_local_absolute");
            }
            // Share the file boundary's component and DOS device checks, including trailing dots.
            let base = dir.trim_end_matches(['\\', '/']);
            if base.len() > 2 {
                crate::cli_protocol::validate_local_abs_path(base)
                    .map_err(|_| "vault_invalid_directory")?;
            }
        }
        let tpl = &self.template;
        if tpl.trim().is_empty() {
            return Err("vault_template_empty");
        }
        if tpl.len() > MAX_VAULT_TEMPLATE_LEN {
            return Err("vault_template_too_long");
        }
        if tpl.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err("vault_template_control_char");
        }
        Ok(())
    }

    /// Single-pass substitution of `{{name}}` and `{{stem}}` (no double substitution).
    pub fn format_markdown(&self, file_name: &str, stem: &str) -> String {
        let mut out = String::with_capacity(self.template.len() + file_name.len());
        let mut rest = self.template.as_str();
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("{{name}}") {
                out.push_str(file_name);
                rest = after;
            } else if let Some(after) = rest.strip_prefix("{{stem}}") {
                out.push_str(stem);
                rest = after;
            } else {
                let ch = rest.chars().next().expect("non-empty");
                out.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
        out
    }
}

crate::impl_json_object! {
    for VaultExportPrefs (deny_unknown) {
        def "directory" => directory: String,
        def "template" => template: String [default DEFAULT_VAULT_TEMPLATE.to_owned()],
        def "format" => format: VaultImageFormat,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum AiMaxLongEdge {
    #[serde(rename = "original")]
    Original,
    #[default]
    #[serde(rename = "optimal-1568")]
    Optimal1568,
    #[serde(rename = "compact-1092")]
    Compact1092,
}

impl AiMaxLongEdge {
    pub fn limit_px(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::Optimal1568 => Some(1568),
            Self::Compact1092 => Some(1092),
        }
    }
}

crate::impl_json_enum! {
    for AiMaxLongEdge {
        "original" => Original,
        "optimal-1568" => Optimal1568,
        "compact-1092" => Compact1092,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiVisionPrefs {
    pub max_long_edge: AiMaxLongEdge,
    pub trim_solid_margins: bool,
}

impl Default for AiVisionPrefs {
    fn default() -> Self {
        Self {
            max_long_edge: AiMaxLongEdge::Optimal1568,
            trim_solid_margins: true,
        }
    }
}

impl AiVisionPrefs {
    pub fn validate(&self) -> Result<(), &'static str> {
        Ok(())
    }
}

crate::impl_json_object! {
    for AiVisionPrefs (deny_unknown) {
        def "maxLongEdge" => max_long_edge: AiMaxLongEdge,
        def "trimSolidMargins" => trim_solid_margins: bool [default true],
    }
}
