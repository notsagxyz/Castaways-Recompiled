//! Published releases: this launcher's version, the source package it builds the game from, and
//! updates. A release on GitHub carries three files:
//!
//! - `CastawaysLauncher.exe`: the launcher itself (`CastawaysLauncher-macos-arm64` on macOS, plus
//!   `CastawaysLauncher-macos-arm64.zip` with the app bundle for a first download);
//! - `castaways-recompiled-source-v<version>.zip`: the port's own code (runtime, Aurora, the
//!   prebuilt translator, projects/castaway), never anything from the game;
//! - `SHA256SUMS.txt`: the SHA-256 of both.
//!
//! The launcher's build pins the source package's SHA-256 (release.ps1 sets
//! `CASTAWAYS_SOURCE_SHA256` / `CASTAWAYS_SOURCE_SIZE` while compiling), so the code it compiles is
//! exactly the code it was released with. A development build has no pin and builds from a
//! checkout instead (`--workspace`, or the repository it sits in).
//!
//! `CASTAWAYS_RELEASES` (the `.../releases` base URL) and `CASTAWAYS_RELEASES_API` (the
//! "latest release" JSON URL) point the launcher at another server, for testing an update.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::Deserialize;

use crate::download;
use crate::layout::Layout;
use crate::manifest::{Entry, Kind};
use crate::util::{self, Result};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "notsagxyz/Castaways-Recompiled";
/// The launcher binary of this system in a release (on macOS the bare executable, which replaces
/// the one inside the app bundle).
#[cfg(windows)]
const LAUNCHER_ASSET: &str = "CastawaysLauncher.exe";
#[cfg(target_os = "macos")]
const LAUNCHER_ASSET: &str = "CastawaysLauncher-macos-arm64";
#[cfg(not(any(windows, target_os = "macos")))]
const LAUNCHER_ASSET: &str = "CastawaysLauncher-unsupported-system";
const SUMS_ASSET: &str = "SHA256SUMS.txt";

fn releases_base() -> String {
    std::env::var("CASTAWAYS_RELEASES").unwrap_or_else(|_| format!("https://github.com/{REPO}/releases"))
}

fn latest_api() -> String {
    std::env::var("CASTAWAYS_RELEASES_API").unwrap_or_else(|_| format!("https://api.github.com/repos/{REPO}/releases/latest"))
}

/// The source package this launcher builds from, or None for a development build.
pub fn source_entry() -> Option<Entry> {
    let sha256 = option_env!("CASTAWAYS_SOURCE_SHA256")?.trim().to_ascii_lowercase();
    let size = option_env!("CASTAWAYS_SOURCE_SIZE").and_then(|s| s.trim().parse().ok());
    let file = format!("castaways-recompiled-source-v{VERSION}.zip");
    Some(Entry {
        name: format!("source-v{VERSION}"),
        kind: Kind::Tool,
        url: format!("{}/download/v{VERSION}/{file}", releases_base()),
        mirrors: Vec::new(),
        size,
        sha256,
        strip: false,
        os: None,
    })
}

#[derive(Deserialize, Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }

    /// The release notes, without blank lines, cut to a few lines for the window.
    pub fn notes(&self, max_lines: usize) -> String {
        let lines: Vec<&str> = self.body.as_deref().unwrap_or("").lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        let mut text = lines.iter().take(max_lines).copied().collect::<Vec<_>>().join("\n");
        if lines.len() > max_lines {
            text.push_str("\n…");
        }
        text
    }
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().trim_start_matches('v').split(['.', '-', '+']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((parse_version(candidate), parse_version(current)), (Some(a), Some(b)) if a > b)
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .user_agent(concat!("CastawaysLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn get_text(url: &str, timeout: Duration) -> Result<String> {
    let mut response = agent(timeout).get(url).header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("HTTP {status} from {url}"));
    }
    response.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// The newest release when it is newer than this launcher. None when this one is current, when
/// there is no connection, or when the repository cannot be read: an update check never gets in
/// the way of playing.
pub fn check(timeout: Duration) -> Option<Release> {
    let text = get_text(&latest_api(), timeout).ok()?;
    let release: Release = serde_json::from_str(&text).ok()?;
    is_newer(release.version(), VERSION).then_some(release)
}

/// Downloads the new launcher, checks it against the release's SHA256SUMS.txt and puts it in
/// place of this executable, which is renamed (Windows allows renaming a running program) and
/// deleted on the next start. Returns the path to start.
pub fn install_launcher(release: &Release, layout: &Layout, progress: impl FnMut(u64, Option<u64>), cancel: &AtomicBool) -> Result<PathBuf> {
    let asset = release.assets.iter().find(|a| a.name == LAUNCHER_ASSET).ok_or("This release has no launcher to download.")?;
    let sums = release.assets.iter().find(|a| a.name == SUMS_ASSET).ok_or("This release has no SHA256SUMS.txt.")?;
    let sums = get_text(&sums.browser_download_url, Duration::from_secs(30))?;
    let sha256 = sums
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let name = parts.next()?.trim_start_matches('*');
            (name == LAUNCHER_ASSET && hash.len() == 64).then(|| hash.to_ascii_lowercase())
        })
        .ok_or("SHA256SUMS.txt does not list the launcher.")?;
    let entry = Entry {
        name: format!("launcher-v{}", release.version()),
        kind: Kind::Tool,
        url: asset.browser_download_url.clone(),
        mirrors: Vec::new(),
        size: Some(asset.size),
        sha256,
        strip: false,
        os: None,
    };
    let downloaded = download::fetch(&entry, &layout.downloads(), progress, cancel)?;
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = old_path(&current);
    let _ = fs::remove_file(&old);
    fs::rename(&current, &old).map_err(|e| format!("Cannot replace the launcher: {e}"))?;
    if let Err(e) = fs::copy(&downloaded, &current) {
        let _ = fs::rename(&old, &current);
        return Err(format!("Cannot replace the launcher: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&current, fs::Permissions::from_mode(0o755)).map_err(|e| format!("Cannot replace the launcher: {e}"))?;
    }
    let _ = fs::remove_file(&downloaded);
    Ok(current)
}

fn old_path(exe: &Path) -> PathBuf {
    let stem = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "CastawaysLauncher".into());
    let extension = exe.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    exe.with_file_name(format!("{stem}.old{extension}"))
}

/// Deletes the previous launcher left behind by an update.
pub fn remove_old_launcher() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(old_path(&exe));
    }
}

/// Starts `exe` with this process's options plus `--updated`, which makes the new launcher go on
/// to update the game.
pub fn restart(exe: &Path) -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--updated" && a != "--play").collect();
    args.push("--updated".into());
    Command::new(exe).args(args).spawn().map(|_| ()).map_err(|e| format!("Cannot start the new launcher: {e}"))
}

/// Brings `target` to the downloaded source package without touching files whose content did not
/// change, so their timestamps stay and the next build only recompiles what the update changed.
pub fn sync_source(entry: &Entry, layout: &Layout, target: &Path, reporter_line: &dyn Fn(&str), progress: impl FnMut(u64, Option<u64>), cancel: &AtomicBool) -> Result<()> {
    if download::is_installed(entry, target) {
        return Ok(());
    }
    reporter_line(&format!("Downloading the game's code (version {VERSION})…"));
    let archive = download::fetch(entry, &layout.downloads(), progress, cancel)?;
    let staging = util::sibling(target, ".new");
    download::unpack(entry, &archive, &staging, cancel)?;
    reporter_line("Updating the code folder…");
    // The pin goes last: until it is written, an interrupted update is redone on the next run.
    let _ = fs::remove_file(target.join(download::PIN_MARKER));
    let changed = util::sync_tree(&staging, target, download::PIN_MARKER)?;
    fs::copy(staging.join(download::PIN_MARKER), target.join(download::PIN_MARKER)).map_err(|e| e.to_string())?;
    reporter_line(&format!("{changed} files changed."));
    let _ = util::remove_path(&staging);
    let _ = fs::remove_file(&archive);
    Ok(())
}
