use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VersionRule {
    Fabric(String),
    Quilt(String),
    Maven(String),
    All(Vec<VersionRule>),
    Any(Vec<VersionRule>),
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DependencyTarget {
    #[default]
    Mod,
    Java,
    Loader,
}

impl From<&str> for DependencyTarget {
    fn from(id: &str) -> Self {
        match id.to_ascii_lowercase().as_str() {
            "java" => Self::Java,
            "fabricloader" | "fabric-loader" | "quilt_loader" | "quilt-loader" | "forge"
            | "neoforge" | "fml" | "javafml" | "lowcodefml" => Self::Loader,
            _ => Self::Mod,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ModDependency {
    #[serde(default)]
    pub target: DependencyTarget,
    pub id: String,
    #[serde(default)]
    pub version_requirement: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub incompatible: bool,
    #[serde(default)]
    pub rule: Option<VersionRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ModMetadata {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub mc_versions: Vec<String>,
    /// Structured constraints when simple alternatives cannot express them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mc_rule: Option<VersionRule>,
    #[serde(default)]
    pub additional_mods: Vec<ModMetadata>,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default)]
    pub inferred_mc: bool,
    #[serde(default)]
    pub filename_only: bool,
    #[serde(default)]
    pub dependencies: Vec<ModDependency>,
    #[serde(default)]
    pub provides: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default = "default_mod_kind")]
    pub kind: String,
}

fn default_mod_kind() -> String {
    "Mod".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModFile {
    pub file_name: String,
    pub path: PathBuf,
    pub size: u64,
    pub sha1: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
    pub metadata: ModMetadata,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub disabled: bool,
}
