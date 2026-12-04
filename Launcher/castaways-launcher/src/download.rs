//! Verified downloads: resumable (HTTP Range), retried with backoff over the entry's mirrors,
//! checked by size and SHA-256, then unpacked into a staging folder that is renamed into place.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::manifest::Entry;
use crate::util::{self, CANCELLED, Result, check_cancel};

/// Marker written into an unpacked entry; holds the archive's SHA-256.
pub const PIN_MARKER: &str = ".castaways-pin";
const ATTEMPTS: u32 = 4;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .user_agent(concat!("CastawaysLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn is_installed(entry: &Entry, target: &Path) -> bool {
    fs::read_to_string(target.join(PIN_MARKER)).is_ok_and(|pin| pin.trim() == entry.sha256)
}

fn archive_path(entry: &Entry, downloads: &Path) -> PathBuf {
    downloads.join(format!("{}-{}.archive", entry.name, &entry.sha256[..12]))
}

fn verify(entry: &Entry, path: &Path, cancel: &AtomicBool) -> Result<()> {
    let len = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if let Some(size) = entry.size
        && len != size
    {
        return Err(format!("{}: size is {len} bytes, expected {size}", entry.name));
    }
    let actual = util::sha256_file(path, |_| {}, cancel)?;
    if actual != entry.sha256 {
        return Err(format!("{}: SHA-256 mismatch (got {actual})", entry.name));
    }
    Ok(())
}

/// Downloads `entry` into `downloads` (or reuses a verified copy) and returns the archive path.
/// `progress(done, total)` reports bytes of this entry.
pub fn fetch(
    entry: &Entry,
    downloads: &Path,
    mut progress: impl FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    fs::create_dir_all(downloads).map_err(|e| format!("Cannot create {}: {e}", downloads.display()))?;
    let final_path = archive_path(entry, downloads);
    if final_path.is_file() {
        if verify(entry, &final_path, cancel).is_ok() {
            return Ok(final_path);
        }
        let _ = fs::remove_file(&final_path);
    }
    let part = util::sibling(&final_path, ".part");
    let agent = agent();
    let mut failures = Vec::new();
    for attempt in 0..ATTEMPTS {
        for url in entry.urls() {
            check_cancel(cancel)?;
            match fetch_once(&agent, entry, url, &part, &mut progress, cancel) {
                Ok(()) => match verify(entry, &part, cancel) {
                    Ok(()) => {
                        fs::rename(&part, &final_path).map_err(|e| format!("Cannot store {}: {e}", entry.name))?;
                        return Ok(final_path);
                    }
                    Err(e) => {
                        // A complete file with the wrong hash cannot be resumed into a good one.
                        let _ = fs::remove_file(&part);
                        failures.push(format!("{url}: {e}"));
                    }
                },
                Err(e) if e == CANCELLED => return Err(e),
                Err(e) => failures.push(format!("{url}: {e}")),
            }
        }
        // Back off 2 s, 4 s, 8 s between rounds; the partial file is kept and resumed.
        if attempt + 1 < ATTEMPTS {
            for _ in 0..(2u64 << attempt) * 10 {
                check_cancel(cancel)?;
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    Err(format!(
        "Could not download {} after {ATTEMPTS} attempts. Check the internet connection and try again.\n{}",
        entry.name,
        failures.join("\n")
    ))
}

fn fetch_once(
    agent: &ureq::Agent,
    entry: &Entry,
    url: &str,
    part: &Path,
    progress: &mut impl FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
) -> Result<()> {
    let existing = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if entry.size.is_some_and(|size| existing >= size) {
        return Ok(()); // complete already; the caller verifies it
    }
    let mut request = agent.get(url);
    if existing > 0 {
        request = request.header("Range", &format!("bytes={existing}-"));
    }
    let response = request.call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let resumed = match status {
        206 => true,
        200 => false,
        416 => return Ok(()), // nothing left to send: the part is complete (or wrong; verify decides)
        _ => return Err(format!("HTTP {status}")),
    };
    let length: Option<u64> =
        response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let start = if resumed { existing } else { 0 };
    let total = entry.size.or(length.map(|l| l + start));
    let mut file = OpenOptions::new().create(true).write(true).truncate(false).open(part).map_err(|e| e.to_string())?;
    file.set_len(start).map_err(|e| e.to_string())?;
    file.seek(io::SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut reader = response.into_body().into_reader();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done = start;
    progress(done, total);
    loop {
        check_cancel(cancel)?;
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        progress(done, total);
    }
    file.sync_all().map_err(|e| e.to_string())?;
    if let Some(total) = total
        && done < total
    {
        return Err(format!("connection closed at {done} of {total} bytes"));
    }
    Ok(())
}

/// Unpacks a verified archive into `target` through a staging folder. Zip, tar.gz and tar.bz2 are
/// recognised by their first bytes. Hard links are skipped, and on Windows symbolic links too (none
/// of the Windows build inputs need them, and creating them needs a privilege users usually lack).
pub fn unpack(entry: &Entry, archive: &Path, target: &Path, cancel: &AtomicBool) -> Result<()> {
    let staging = util::sibling(target, ".staging");
    util::remove_path(&staging).map_err(|e| format!("Cannot clear {}: {e}", staging.display()))?;
    fs::create_dir_all(&staging).map_err(|e| format!("Cannot create {}: {e}", staging.display()))?;

    let mut magic = [0u8; 4];
    File::open(archive).and_then(|mut f| f.read_exact(&mut magic)).map_err(|e| format!("{}: {e}", archive.display()))?;
    let open = || File::open(archive).map(BufReader::new).map_err(|e| format!("{}: {e}", archive.display()));
    match magic {
        [b'P', b'K', 3, 4] => unzip(open()?, &staging, cancel)?,
        [0x1f, 0x8b, _, _] => untar(flate2::read::GzDecoder::new(open()?), &staging, cancel)?,
        [b'B', b'Z', b'h', _] => untar(bzip2::read::BzDecoder::new(open()?), &staging, cancel)?,
        _ => return Err(format!("{}: unknown archive format", entry.name)),
    }

    // Upstream release archives wrap everything in one versioned folder.
    let mut source = staging.clone();
    if entry.strip {
        let children: Vec<_> = fs::read_dir(&staging).map_err(|e| e.to_string())?.flatten().collect();
        if let [only] = children.as_slice()
            && only.path().is_dir()
        {
            source = only.path();
        }
    }
    fs::write(source.join(PIN_MARKER), &entry.sha256).map_err(|e| e.to_string())?;
    util::replace_dir(&source, target)?;
    let _ = util::remove_path(&staging);
    Ok(())
}

fn unzip(reader: BufReader<File>, dest: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut zip = zip::ZipArchive::new(reader).map_err(|e| format!("Bad zip archive: {e}"))?;
    for index in 0..zip.len() {
        check_cancel(cancel)?;
        let mut file = zip.by_index(index).map_err(|e| format!("Bad zip archive: {e}"))?;
        if file.is_symlink() {
            continue;
        }
        // enclosed_name() rejects absolute paths and `..` escapes.
        let Some(relative) = file.enclosed_name() else { continue };
        let path = dest.join(relative);
        if file.is_dir() {
            fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(&path).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        io::copy(&mut file, &mut out).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        // Keeps the executable bit (ninja-mac.zip holds one bare executable).
        #[cfg(unix)]
        if let Some(mode) = file.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(mode & 0o777)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn untar(reader: impl Read, dest: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries().map_err(|e| format!("Bad tar archive: {e}"))? {
        check_cancel(cancel)?;
        let mut entry = entry.map_err(|e| format!("Bad tar archive: {e}"))?;
        let kind = entry.header().entry_type();
        // macOS packages (the CMake app, framework-style libraries) rely on their symbolic links,
        // and creating one there needs no privilege.
        if kind.is_hard_link() || (kind.is_symlink() && cfg!(windows)) {
            continue;
        }
        // unpack_in() refuses entries that would land outside `dest`.
        entry.unpack_in(dest).map_err(|e| format!("Cannot unpack: {e}"))?;
    }
    Ok(())
}
