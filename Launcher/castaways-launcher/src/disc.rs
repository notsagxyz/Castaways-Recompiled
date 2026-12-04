//! Reading the user's disc image with `nod` (ISO, WBFS, RVZ/WIA, CISO, GCZ, NFS): identification,
//! the main.dol check and extraction into the DATA layout the runtime's DVD layer expects
//! (`sys/` + `files/`, plus the partition's ticket/TMD/certificates).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use nod::{Disc, PartitionKind};

use crate::i18n::tr;
use crate::supported::{self, SupportedBuild};
use crate::util::{self, Result, check_cancel};

pub enum Verdict {
    Supported(&'static SupportedBuild),
    /// A Wii disc, but not one of the supported games/regions.
    WrongGame,
    /// The right game ID, but a main.dol we do not know (another revision, or a modified dump).
    UnknownDol(&'static SupportedBuild),
    NotWii,
}

pub struct DiscReport {
    pub path: PathBuf,
    pub format: String,
    pub game_id: String,
    pub title: String,
    pub disc_version: u8,
    pub dol_sha256: String,
    /// Sum of the sizes of the files on the data partition: what extraction writes.
    pub data_bytes: u64,
    pub file_count: usize,
    pub verdict: Verdict,
}

impl DiscReport {
    pub fn is_supported(&self) -> bool {
        matches!(self.verdict, Verdict::Supported(_))
    }

    /// One paragraph for the user explaining the verdict.
    pub fn explanation(&self) -> String {
        match &self.verdict {
            Verdict::Supported(build) => {
                format!("{} — {}. {}", build.title, build.region, tr("The game executable matches.", "El ejecutable del juego coincide."))
            }
            Verdict::WrongGame => format!(
                "{} {} ({}). {} {}. {}",
                tr("This disc is", "Este disco es"),
                self.game_id,
                self.title,
                tr("This release supports:", "Esta versión es compatible con:"),
                supported::describe_all(),
                tr("Use a dump of your own disc of a supported version.", "Usá una copia de tu propio disco de una versión compatible."),
            ),
            Verdict::UnknownDol(build) => format!(
                "{} {} ({}){}",
                tr("This is", "Es"),
                build.title,
                build.region,
                tr(
                    ", but its game executable (main.dol) is not a version this release knows. The dump may be modified or damaged; dump your disc again (Dolphin: right-click the game > Properties > Verify), or use an unmodified image.",
                    ", pero su ejecutable (main.dol) no es una versión que este launcher conozca. La copia puede estar modificada o dañada: volvé a copiar tu disco (Dolphin: clic derecho en el juego > Propiedades > Verificar) o usá una imagen sin modificar.",
                )
            ),
            Verdict::NotWii => tr("This image is not a Wii disc.", "Esta imagen no es un disco de Wii.").to_string(),
        }
    }
}

fn open(path: &Path) -> Result<Disc> {
    Disc::new(path).map_err(|e| format!("Cannot read the disc image: {e}"))
}

/// Identifies the image and checks it against the supported builds. Reads only the disc header,
/// the data partition's metadata and its main.dol, so it takes seconds even for compressed images.
pub fn inspect(path: &Path) -> Result<DiscReport> {
    let disc = open(path)?;
    let header = disc.header();
    let game_id = header.game_id_str().to_string();
    let title = header.game_title_str().to_string();
    let disc_version = header.disc_version;
    let format = disc.meta().format.to_string();
    if !header.is_wii() {
        return Ok(DiscReport {
            path: path.to_path_buf(),
            format,
            game_id,
            title,
            disc_version,
            dol_sha256: String::new(),
            data_bytes: 0,
            file_count: 0,
            verdict: Verdict::NotWii,
        });
    }
    let mut partition =
        disc.open_partition_kind(PartitionKind::Data).map_err(|e| format!("Cannot open the game partition: {e}"))?;
    let meta = partition.meta().map_err(|e| format!("Cannot read the game partition: {e}"))?;
    let dol_sha256 = util::sha256_hex(&meta.raw_dol);
    let fst = meta.fst().map_err(|e| format!("The disc's file table is invalid: {e}"))?;
    let (mut data_bytes, mut file_count) = (0u64, 0usize);
    for (_, node, _) in fst.iter() {
        if node.is_file() {
            data_bytes += node.length();
            file_count += 1;
        }
    }
    let verdict = match supported::by_game_id(&game_id) {
        None => Verdict::WrongGame,
        Some(build) if build.dol_sha256 == dol_sha256 => Verdict::Supported(build),
        Some(build) => Verdict::UnknownDol(build),
    };
    Ok(DiscReport { path: path.to_path_buf(), format, game_id, title, disc_version, dol_sha256, data_bytes, file_count, verdict })
}

/// Extracts the data partition into `dest` (which must not exist yet). `progress(done, total)`
/// counts file bytes.
pub fn extract(path: &Path, dest: &Path, mut progress: impl FnMut(u64, u64), cancel: &AtomicBool) -> Result<()> {
    let disc = open(path)?;
    let mut partition =
        disc.open_partition_kind(PartitionKind::Data).map_err(|e| format!("Cannot open the game partition: {e}"))?;
    let meta = partition.meta().map_err(|e| format!("Cannot read the game partition: {e}"))?;

    let sys = dest.join("sys");
    let files = dest.join("files");
    for dir in [&sys, &files] {
        fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    }
    let write = |path: PathBuf, data: &[u8]| -> Result<()> {
        fs::write(&path, data).map_err(|e| format!("Cannot write {}: {e}", path.display()))
    };
    write(sys.join("boot.bin"), &meta.raw_boot[..])?;
    write(sys.join("bi2.bin"), &meta.raw_bi2[..])?;
    write(sys.join("apploader.img"), &meta.raw_apploader)?;
    write(sys.join("fst.bin"), &meta.raw_fst)?;
    write(sys.join("main.dol"), &meta.raw_dol)?;
    for (name, data) in [
        ("ticket.bin", &meta.raw_ticket),
        ("tmd.bin", &meta.raw_tmd),
        ("cert.bin", &meta.raw_cert_chain),
        ("h3.bin", &meta.raw_h3_table),
    ] {
        if let Some(data) = data {
            write(dest.join(name), data)?;
        }
    }

    let fst = meta.fst().map_err(|e| format!("The disc's file table is invalid: {e}"))?;
    let total: u64 = fst.iter().filter(|(_, n, _)| n.is_file()).map(|(_, n, _)| n.length()).sum();
    let mut done = 0u64;
    // Directory nodes store the index one past their last child; a stack of (end, path) rebuilds
    // the tree from the flat node list.
    let mut stack: Vec<(usize, PathBuf)> = Vec::new();
    let mut buffer = vec![0u8; 1 << 20];
    for (index, node, name) in fst.iter() {
        while stack.last().is_some_and(|(end, _)| *end <= index) {
            stack.pop();
        }
        let name = name.map_err(|e| format!("Bad file name in the disc's file table: {e}"))?;
        if name.contains(['/', '\\']) || name == ".." || name == "." {
            return Err(format!("Refusing unsafe file name in the disc's file table: {name}"));
        }
        let parent = stack.last().map_or_else(|| files.clone(), |(_, p)| p.clone());
        let target = parent.join(name.as_ref());
        if node.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("Cannot create {}: {e}", target.display()))?;
            stack.push((node.length() as usize, target));
            continue;
        }
        check_cancel(cancel)?;
        let mut stream = partition.open_file(node).map_err(|e| format!("Cannot read {name} from the disc: {e}"))?;
        let mut out = File::create(&target).map_err(|e| format!("Cannot write {}: {e}", target.display()))?;
        loop {
            let n = stream.read(&mut buffer).map_err(|e| format!("Cannot read {name} from the disc: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n]).map_err(|e| format!("Cannot write {}: {e}", target.display()))?;
            done += n as u64;
            progress(done, total);
            check_cancel(cancel)?;
        }
    }
    Ok(())
}
