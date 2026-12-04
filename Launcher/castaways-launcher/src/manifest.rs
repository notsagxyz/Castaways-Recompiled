//! The pinned download list (toolchain.toml, compiled in).

use serde::Deserialize;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Tool,
    Dependency,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub url: String,
    #[serde(default)]
    pub mirrors: Vec<String>,
    pub size: Option<u64>,
    pub sha256: String,
    #[serde(default)]
    pub strip: bool,
    /// The one system that needs this entry ("windows", "macos"), or None for every system.
    #[serde(default)]
    pub os: Option<String>,
}

impl Entry {
    pub fn urls(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.url.as_str()).chain(self.mirrors.iter().map(String::as_str))
    }
}

#[derive(Deserialize)]
struct Manifest {
    file: Vec<Entry>,
}

/// The entries this system needs.
pub fn entries() -> Vec<Entry> {
    let mut manifest: Manifest = toml::from_str(include_str!("../toolchain.toml")).expect("toolchain.toml is invalid");
    manifest.file.retain(|entry| entry.os.as_deref().is_none_or(|os| os == std::env::consts::OS));
    for entry in &manifest.file {
        assert!(
            entry.sha256.len() == 64 && entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "toolchain.toml: bad sha256 for {}",
            entry.name
        );
    }
    manifest.file
}

/// Sum of the sizes the manifest knows, and how many entries have no size pinned.
pub fn download_size(entries: &[Entry]) -> (u64, usize) {
    let known = entries.iter().filter_map(|e| e.size).sum();
    let unknown = entries.iter().filter(|e| e.size.is_none()).count();
    (known, unknown)
}
