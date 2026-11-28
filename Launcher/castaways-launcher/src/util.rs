//! Small helpers shared by the stages: hashing, sizes, atomic directory swaps.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

pub type Result<T> = std::result::Result<T, String>;

/// Error returned when the user pressed Cancel; stages stop at the next chunk boundary.
pub const CANCELLED: &str = "Cancelled.";

pub fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) { Err(CANCELLED.to_string()) } else { Ok(()) }
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Hashes a file in 1 MiB chunks, reporting bytes read so far.
pub fn sha256_file(path: &Path, mut progress: impl FnMut(u64), cancel: &AtomicBool) -> Result<String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        check_cancel(cancel)?;
        let n = file.read(&mut buffer).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        done += n as u64;
        progress(done);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Fingerprint of an ordered list of labelled parts; stable across runs and platforms.
pub fn fingerprint(parts: &[(&str, String)]) -> String {
    let mut hasher = Sha256::new();
    for (key, value) in parts {
        hasher.update(key.as_bytes());
        hasher.update([0]);
        hasher.update(value.as_bytes());
        hasher.update([0]);
    }
    hex::encode(hasher.finalize())
}

/// Hash of every file name, size and modification time under `root` (sorted), used where hashing
/// the contents would be too slow, e.g. the runtime's native source index.
pub fn tree_listing_hash(root: &Path) -> Result<String> {
    let mut entries = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let read = fs::read_dir(&dir).map_err(|e| format!("Cannot list {}: {e}", dir.display()))?;
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                entries.push(format!("{rel}\t{}\t{}", meta.len(), mtime_secs(&meta)));
            }
        }
    }
    entries.sort();
    Ok(sha256_hex(entries.join("\n").as_bytes()))
}

pub fn mtime_secs(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

pub fn human_duration(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h {} min", seconds / 3600, (seconds % 3600) / 60),
    }
}

/// Removes a path whether it is a file, a directory or missing.
pub fn remove_path(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Puts `staging` in place of `target` with renames only, so a reader never sees a half-written
/// target: the old target is moved aside first and deleted after the swap.
pub fn replace_dir(staging: &Path, target: &Path) -> Result<()> {
    let parent = target.parent().ok_or("Target has no parent folder")?;
    fs::create_dir_all(parent).map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    let old = sibling(target, &format!(".old-{}", now_secs()));
    let had_old = target.exists();
    if had_old {
        fs::rename(target, &old).map_err(|e| {
            format!("Cannot move {} aside (is the game or a file in it still open?): {e}", target.display())
        })?;
    }
    if let Err(e) = fs::rename(staging, target) {
        if had_old {
            let _ = fs::rename(&old, target);
        }
        return Err(format!("Cannot move {} into place: {e}", staging.display()));
    }
    if had_old {
        let _ = remove_path(&old);
    }
    Ok(())
}

/// `<dir>/<name><suffix>` next to `path`.
pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{name}{suffix}"))
}

/// Writes a file through a temporary sibling and a rename.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    }
    let temporary = sibling(path, ".tmp");
    let mut file = File::create(&temporary).map_err(|e| format!("Cannot write {}: {e}", temporary.display()))?;
    file.write_all(data).and_then(|_| file.sync_all()).map_err(|e| format!("Cannot write {}: {e}", temporary.display()))?;
    drop(file);
    fs::rename(&temporary, path).map_err(|e| format!("Cannot replace {}: {e}", path.display()))
}

/// Makes `to` hold exactly the files of `from`: copies the files that are new or whose bytes
/// differ, deletes the ones `from` no longer has, and leaves identical files (and their
/// timestamps) alone. `skip` (a file name) is neither copied nor deleted. Returns how many files
/// were written or deleted.
pub fn sync_tree(from: &Path, to: &Path, skip: &str) -> Result<usize> {
    fs::create_dir_all(to).map_err(|e| format!("Cannot create {}: {e}", to.display()))?;
    let mut changed = 0;
    let mut wanted = std::collections::HashSet::new();
    for entry in fs::read_dir(from).map_err(|e| format!("Cannot list {}: {e}", from.display()))?.flatten() {
        let name = entry.file_name();
        if name == skip {
            continue;
        }
        wanted.insert(name.clone());
        let source = entry.path();
        let target = to.join(&name);
        if source.is_dir() {
            if target.exists() && !target.is_dir() {
                remove_path(&target).map_err(|e| e.to_string())?;
            }
            changed += sync_tree(&source, &target, skip)?;
            continue;
        }
        if target.is_dir() {
            remove_path(&target).map_err(|e| e.to_string())?;
        }
        let same = match (fs::metadata(&source), fs::metadata(&target)) {
            (Ok(a), Ok(b)) if a.len() == b.len() => fs::read(&source).ok().zip(fs::read(&target).ok()).is_some_and(|(x, y)| x == y),
            _ => false,
        };
        if !same {
            fs::copy(&source, &target).map_err(|e| format!("Cannot copy {}: {e}", source.display()))?;
            changed += 1;
        }
    }
    for entry in fs::read_dir(to).map_err(|e| format!("Cannot list {}: {e}", to.display()))?.flatten() {
        let name = entry.file_name();
        if name != skip && !wanted.contains(&name) {
            remove_path(&entry.path()).map_err(|e| format!("Cannot delete {}: {e}", entry.path().display()))?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Recursively copies a directory tree.
pub fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| format!("Cannot create {}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("Cannot list {}: {e}", from.display()))?.flatten() {
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            fs::copy(&source, &target).map_err(|e| format!("Cannot copy {}: {e}", source.display()))?;
        }
    }
    Ok(())
}

/// Finds an executable on PATH (Windows: tries the name as given and with .exe).
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for candidate in [dir.join(name), dir.join(format!("{name}.exe"))] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
