//! Per-photo features extracted by the vision models, plus the on-disk
//! cache format. Features are stored as fractions of image width/height
//! so classification rules are resolution-independent.

use serde::{Deserialize, Serialize};

/// Bump when extraction semantics change; old cache entries are ignored.
pub const FEATURE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FaceInfo {
    /// Bounding box as fractions of image width/height.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub score: f64,
    /// Landmark geometry looks frontal (both eyes visible, nose centered).
    pub frontal: bool,
    /// Eye aspect ratios from face-mesh landmarks (None when not frontal
    /// or no face was found in the crop).
    pub ear_left: Option<f64>,
    pub ear_right: Option<f64>,
    /// Laplacian variance of the (expanded) face crop at full resolution.
    pub lap_var: f64,
    /// MUSIQ no-reference quality score (0-100) of the face crop;
    /// `None` for small faces (<70px) where it is not judged.
    pub musiq: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PersonInfo {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub score: f64,
    pub lap_var: f64,
    /// MUSIQ score of the person crop when no face was judged
    /// (fallback sharpness signal); otherwise `None`.
    pub musiq: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PhotoFeatures {
    pub file_name: String,
    pub size: u64,
    pub modified_unix: u64,
    pub version: u32,
    pub width_px: u32,
    pub height_px: u32,
    /// `YYYY-MM-DD HH:MM:SS` wall-clock taken time (EXIF), if any.
    pub taken: Option<String>,
    pub faces: Vec<FaceInfo>,
    pub persons: Vec<PersonInfo>,
    /// Laplacian variance of the whole 1024px working image.
    pub global_lap: f64,
    /// 64-bit difference hash of the working image.
    pub dhash: u64,
}

impl PhotoFeatures {
    pub fn matches(&self, file_name: &str, size: u64, modified_unix: u64) -> bool {
        self.version == FEATURE_VERSION
            && self.file_name == file_name
            && self.size == size
            && self.modified_unix == modified_unix
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OrganizeCache {
    pub version: u32,
    pub entries: Vec<PhotoFeatures>,
}

/// Stamp written into an organized folder (`.photorg/organize-meta.json`).
/// Re-running with an equal stamp is a no-op; an older stamp triggers
/// reconcile + re-run from `original/`; a newer stamp is refused.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OrganizeMeta {
    pub tool_version: String,
    pub feature_version: u32,
    pub rules_version: u32,
    pub organized_at_unix: u64,
}

impl OrganizeMeta {
    pub fn load(path: &std::path::Path) -> Option<OrganizeMeta> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, text)
    }
}

/// One photo in the manifest: its identity by content hash and the
/// categories it was placed in by the last successful --apply.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ManifestEntry {
    /// File name inside `original/`.
    pub file_name: String,
    pub sha256: String,
    pub size: u64,
    pub categories: Vec<String>,
}

/// `.photorg/organize-manifest.json` — written on successful --apply so
/// later runs can reconcile folder contents by content hash.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OrganizeManifest {
    pub version: u32,
    pub entries: Vec<ManifestEntry>,
}

impl OrganizeManifest {
    pub fn load(path: &std::path::Path) -> OrganizeManifest {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, text)
    }

    pub fn by_hash(&self, sha256: &str) -> Option<&ManifestEntry> {
        self.entries.iter().find(|e| e.sha256 == sha256)
    }
}

impl OrganizeCache {
    pub fn load(path: &std::path::Path) -> Option<OrganizeCache> {
        let text = std::fs::read_to_string(path).ok()?;
        let cache: OrganizeCache = serde_json::from_str(&text).ok()?;
        if cache.version != FEATURE_VERSION {
            return None;
        }
        Some(cache)
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, text)
    }

    pub fn find(&self, file_name: &str, size: u64, modified_unix: u64) -> Option<&PhotoFeatures> {
        self.entries
            .iter()
            .find(|e| e.matches(file_name, size, modified_unix))
    }
}
