//! Where everything lives on the user's PC, the source workspace, and the one-operation lock.
//!
//! The home folder holds the big pieces (toolchain, extracted disc, build, installed game; about
//! 5 GB). It defaults to `%LOCALAPPDATA%\CastawaysRecompiled\` and can be moved to any drive; the
//! choice is remembered in `launcher-location.txt` there. Moving it does not move the player's
//! settings and saves: the runtime keeps `Config.toml`, `NAND\` and `Cache\` in
//! `%LOCALAPPDATA%\CastawaysRecompiled\` wherever the game executable is. On macOS that folder is
//! `~/Library/Application Support/CastawaysRecompiled/`.
//!
//! A portable install (`--portable`) is the exception: the launcher drops `portable.txt` in the
//! home and the runtime, finding it two levels above the game executable, keeps its state in
//! `<home>\UserData\` instead.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use crate::util::Result;

pub const APP_DIR: &str = "CastawaysRecompiled";
#[cfg(windows)]
pub const GAME_EXE: &str = "CastawaysRecompiled.exe";
#[cfg(not(windows))]
pub const GAME_EXE: &str = "CastawaysRecompiled";
const PORTABLE_MARKER: &str = "portable.txt";
const LOCATION_FILE: &str = "launcher-location.txt";

#[derive(Clone)]
pub struct Layout {
    pub home: PathBuf,
    pub portable: bool,
}

impl Layout {
    /// The folder the runtime keeps the player's settings in (runtime_config.h,
    /// ApplicationDataDirectory): `%LOCALAPPDATA%` on Windows, `~/Library/Application Support` on
    /// macOS.
    pub fn default_home() -> PathBuf {
        #[cfg(target_os = "macos")]
        let base = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"));
        #[cfg(not(target_os = "macos"))]
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        base.unwrap_or_else(|| PathBuf::from(".")).join(APP_DIR)
    }

    /// `home` from the command line, else the remembered location, else the default.
    pub fn new(home: Option<PathBuf>, portable: bool) -> Layout {
        let home = home
            .or_else(|| {
                let saved = std::fs::read_to_string(Self::default_home().join(LOCATION_FILE)).ok()?;
                let saved = PathBuf::from(saved.trim());
                saved.is_absolute().then_some(saved)
            })
            .unwrap_or_else(Self::default_home);
        Layout { home: std::path::absolute(&home).unwrap_or(home), portable }
    }

    /// Remembers this home for the next start. The note lives in the default home on purpose:
    /// it is the one place the launcher can always find.
    pub fn remember(&self) -> Result<()> {
        let default = Self::default_home();
        std::fs::create_dir_all(&default).map_err(|e| e.to_string())?;
        let file = default.join(LOCATION_FILE);
        if self.home == default {
            let _ = std::fs::remove_file(file);
            return Ok(());
        }
        std::fs::write(file, self.home.to_string_lossy().as_bytes()).map_err(|e| format!("Cannot remember the data folder: {e}"))
    }

    pub fn toolchain(&self) -> PathBuf { self.home.join("toolchain") }
    pub fn downloads(&self) -> PathBuf { self.toolchain().join("_downloads") }
    pub fn deps(&self) -> PathBuf { self.toolchain().join("deps") }
    pub fn disc(&self) -> PathBuf { self.home.join("disc") }
    pub fn build(&self) -> PathBuf { self.home.join("build") }
    pub fn game(&self) -> PathBuf { self.home.join("game") }
    /// The released source package, kept at one path across updates so builds stay incremental.
    pub fn source(&self) -> PathBuf { self.home.join("source") }
    pub fn game_exe(&self) -> PathBuf { self.game().join(GAME_EXE) }
    pub fn logs(&self) -> PathBuf { self.home.join("logs") }
    pub fn state_file(&self) -> PathBuf { self.home.join("launcher-state.json") }

    /// Where the runtime reads Config.toml from for the game installed in `game()`.
    pub fn user_data(&self) -> PathBuf {
        if self.portable { self.home.join("UserData") } else { Self::default_home() }
    }
    pub fn config_toml(&self) -> PathBuf { self.user_data().join("Config.toml") }

    pub fn write_portable_marker(&self) -> Result<()> {
        if !self.portable {
            return Ok(());
        }
        std::fs::create_dir_all(&self.home).map_err(|e| e.to_string())?;
        std::fs::write(
            self.home.join(PORTABLE_MARKER),
            "Castaways Recompiled portable install: the game keeps its settings and saves in UserData\\.\n",
        )
        .map_err(|e| format!("Cannot write the portable marker: {e}"))
    }
}

/// The source tree the build runs from: the runtime, Aurora, the translator and
/// projects/castaway. A release ships it next to the launcher; in a checkout it is the repository.
pub fn find_workspace(explicit: Option<PathBuf>) -> Option<PathBuf> {
    let is_workspace = |dir: &Path| {
        dir.join("runtime/CMakeLists.txt").is_file()
            && dir.join("projects/castaway/manifest.yml").is_file()
            && dir.join("translator/src/Translator.Cli").is_dir()
    };
    if let Some(dir) = explicit {
        return is_workspace(&dir).then(|| std::path::absolute(&dir).unwrap_or(dir));
    }
    let starts = [std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)), std::env::current_dir().ok()];
    for start in starts.into_iter().flatten() {
        let mut dir = Some(start.as_path());
        while let Some(current) = dir {
            if is_workspace(current) {
                return Some(current.to_path_buf());
            }
            dir = current.parent();
        }
    }
    None
}

/// Held for the whole of an install: the lock file is opened with no sharing, so a second
/// launcher cannot open it until this one exits (Windows releases it even after a crash).
pub struct OperationLock {
    _file: File,
}

impl OperationLock {
    pub fn acquire(layout: &Layout) -> Result<OperationLock> {
        std::fs::create_dir_all(&layout.home).map_err(|e| format!("Cannot create {}: {e}", layout.home.display()))?;
        let path = layout.home.join("launcher.lock");
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        options
            .open(&path)
            .map(|file| OperationLock { _file: file })
            .map_err(|_| "Another Castaways Recompiled launcher is already building in this folder. Close it or wait for it to finish.".to_string())
    }
}
