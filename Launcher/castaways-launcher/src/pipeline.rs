//! The install pipeline: toolchain → extract → translate → configure → build → install.
//!
//! Every stage records the fingerprint of its inputs in launcher-state.json when it completes and
//! is skipped next time if the fingerprint is unchanged, so a cancelled or failed run resumes at
//! the first stage that did not finish. Nothing produced here ever leaves the user's PC.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::i18n::tr;
use crate::layout::{self, Layout, OperationLock};
use crate::state::State;
use crate::util::{self, CANCELLED, Result, check_cancel};
use crate::{config_file, disc, download, manifest, process};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Toolchain,
    Extract,
    Translate,
    Configure,
    Build,
    Install,
}

impl Stage {
    pub const ALL: [Stage; 6] = [Stage::Toolchain, Stage::Extract, Stage::Translate, Stage::Configure, Stage::Build, Stage::Install];

    pub fn key(self) -> &'static str {
        match self {
            Stage::Toolchain => "toolchain",
            Stage::Extract => "extract",
            Stage::Translate => "translate",
            Stage::Configure => "configure",
            Stage::Build => "build",
            Stage::Install => "install",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Stage::Toolchain => tr("Downloading the build tools and the code", "Descargando las herramientas y el código"),
            Stage::Extract => tr("Extracting the game data from your disc", "Extrayendo los datos del juego de tu disco"),
            Stage::Translate => tr("Translating the game code", "Traduciendo el código del juego"),
            Stage::Configure => tr("Preparing the build", "Preparando la compilación"),
            Stage::Build => tr("Compiling", "Compilando"),
            Stage::Install => tr("Installing", "Instalando"),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Stage::Toolchain => tr(
                "Check the internet connection. Retry resumes the download where it stopped.",
                "Revisá la conexión a internet. Reintentar sigue la descarga donde se cortó.",
            ),
            Stage::Extract => tr(
                "Check that there is enough free disk space and that the disc image can be read.",
                "Revisá que haya espacio libre en el disco y que la imagen del disco se pueda leer.",
            ),
            Stage::Translate => tr(
                "The translator stopped with an error. Copy the log and report it.",
                "El traductor se detuvo con un error. Copiá el registro y reportalo.",
            ),
            Stage::Configure | Stage::Build => tr(
                "Copy the log and report it. If an antivirus is scanning the build folder, adding an exclusion for it makes the build much faster.",
                "Copiá el registro y reportalo. Si un antivirus revisa la carpeta de la compilación, agregarla a sus exclusiones la hace mucho más rápida.",
            ),
            Stage::Install => tr("Close the game if it is running, then retry.", "Cerrá el juego si está abierto y reintentá."),
        }
    }
}

#[derive(Clone)]
pub enum Outcome {
    Success,
    Cancelled,
    Failed { stage: Stage, message: String, hint: String },
}

#[derive(Default, Clone)]
pub struct Progress {
    pub stage: Option<Stage>,
    pub completed: Vec<Stage>,
    /// Fraction of the current stage, when it is known.
    pub fraction: Option<f32>,
    pub detail: String,
    pub eta_secs: Option<u64>,
    pub tail: VecDeque<String>,
    pub log_path: Option<PathBuf>,
    pub outcome: Option<Outcome>,
}

pub type Shared = Arc<Mutex<Progress>>;

pub struct Options {
    pub layout: Layout,
    /// The source tree to build from. With `source` set it is the layout's source folder, which
    /// the toolchain stage fills from the release's source package.
    pub workspace: PathBuf,
    pub source: Option<manifest::Entry>,
    pub image: PathBuf,
    /// Use the checkout's toolchain/llvm-mingw, Dependencies/ and the CMake on PATH instead of
    /// downloading them (development only).
    pub dev_toolchain: bool,
    pub jobs: usize,
    pub translated_jobs: usize,
}

const TAIL_LINES: usize = 400;

struct Reporter<'a> {
    shared: &'a Shared,
    repaint: &'a (dyn Fn() + Sync),
    stage_start: Instant,
}

impl Reporter<'_> {
    fn update(&self, f: impl FnOnce(&mut Progress)) {
        if let Ok(mut p) = self.shared.lock() {
            f(&mut p);
        }
        (self.repaint)();
    }

    fn begin(&mut self, stage: Stage) {
        self.stage_start = Instant::now();
        self.update(|p| {
            p.stage = Some(stage);
            p.fraction = None;
            p.eta_secs = None;
            p.detail.clear();
        });
    }

    fn finish(&self, stage: Stage, skipped: bool) {
        self.update(|p| {
            p.completed.push(stage);
            if skipped {
                p.tail.push_back(format!("{}: up to date, skipped.", stage.title()));
            }
        });
    }

    /// Sets the fraction and derives the ETA from the rate since the stage began.
    fn fraction(&self, fraction: f32, detail: String) {
        let elapsed = self.stage_start.elapsed().as_secs_f32();
        let eta = (fraction > 0.02 && elapsed > 3.0).then(|| (elapsed / fraction * (1.0 - fraction)) as u64);
        self.update(|p| {
            p.fraction = Some(fraction.clamp(0.0, 1.0));
            p.eta_secs = eta;
            p.detail = detail;
        });
    }

    fn line(&self, text: &str) {
        self.update(|p| {
            if p.tail.len() >= TAIL_LINES {
                p.tail.pop_front();
            }
            p.tail.push_back(text.to_string());
        });
    }
}

struct Tools {
    /// The compiler's bin folder: the pinned llvm-mingw on Windows, Apple's Command Line Tools
    /// (/usr/bin, whose clang shims run the selected developer directory's) on macOS.
    llvm_bin: PathBuf,
    cmake: PathBuf,
    ninja: PathBuf,
    deps: PathBuf,
}

fn tools(opts: &Options) -> Tools {
    let layout = &opts.layout;
    if opts.dev_toolchain {
        #[cfg(windows)]
        let llvm_bin = opts.workspace.join("toolchain/llvm-mingw/bin");
        #[cfg(not(windows))]
        let llvm_bin = PathBuf::from("/usr/bin");
        let ninja = llvm_bin.join(exe_name("ninja"));
        Tools {
            cmake: util::find_on_path("cmake").unwrap_or_else(|| PathBuf::from("cmake")),
            ninja: if ninja.is_file() { ninja } else { util::find_on_path("ninja").unwrap_or_else(|| PathBuf::from("ninja")) },
            llvm_bin,
            deps: opts.workspace.join("Dependencies"),
        }
    } else {
        let toolchain = layout.toolchain();
        #[cfg(windows)]
        let (llvm_bin, cmake) = (toolchain.join("llvm-mingw/bin"), toolchain.join("cmake/bin/cmake.exe"));
        #[cfg(target_os = "macos")]
        let (llvm_bin, cmake) = (PathBuf::from("/usr/bin"), toolchain.join("cmake/CMake.app/Contents/bin/cmake"));
        #[cfg(not(any(windows, target_os = "macos")))]
        let (llvm_bin, cmake) = (PathBuf::from("/usr/bin"), toolchain.join("cmake/bin/cmake"));
        Tools { llvm_bin, cmake, ninja: toolchain.join("ninja").join(exe_name("ninja")), deps: layout.deps() }
    }
}

/// `name` with the system's executable suffix.
fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// macOS: is Apple's compiler installed? `xcode-select --install` puts it in place (free, no Apple
/// account needed); without it /usr/bin/clang is only a stub that offers that install.
#[cfg(target_os = "macos")]
pub fn apple_compiler_installed() -> bool {
    Command::new("xcode-select").arg("-p").output().is_ok_and(|o| o.status.success())
        && Command::new("/usr/bin/clang").arg("--version").output().is_ok_and(|o| o.status.success())
}

pub fn dotnet() -> Result<PathBuf> {
    if let Some(path) = util::find_on_path("dotnet") {
        return Ok(path);
    }
    // Where the official installers put it. A launcher started from Finder does not see the
    // shell's PATH, so on macOS this is the usual way it is found.
    #[cfg(windows)]
    let candidates = {
        let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        [program_files.join("dotnet/dotnet.exe")]
    };
    #[cfg(not(windows))]
    let candidates = [
        PathBuf::from("/usr/local/share/dotnet/dotnet"),
        PathBuf::from("/opt/homebrew/bin/dotnet"),
        PathBuf::from("/usr/local/bin/dotnet"),
    ];
    if let Some(path) = candidates.into_iter().find(|p| p.is_file()) {
        return Ok(path);
    }
    Err("The translator needs the .NET runtime (8 or newer), which was not found. Install it from https://dotnet.microsoft.com/download and retry.".into())
}

/// CMake and the translator want forward slashes; Windows accepts them everywhere.
fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub fn run(opts: &Options, shared: &Shared, cancel: &AtomicBool, repaint: &(dyn Fn() + Sync)) {
    let mut reporter = Reporter { shared, repaint, stage_start: Instant::now() };
    let outcome = match run_stages(opts, &mut reporter, cancel) {
        Ok(()) => Outcome::Success,
        Err((_, message)) if message == CANCELLED => Outcome::Cancelled,
        Err((stage, message)) => Outcome::Failed { stage, message, hint: stage.hint().to_string() },
    };
    reporter.update(|p| p.outcome = Some(outcome));
}

type StageResult = std::result::Result<(), (Stage, String)>;

fn run_stages(opts: &Options, reporter: &mut Reporter, cancel: &AtomicBool) -> StageResult {
    let layout = &opts.layout;
    let at = |stage: Stage| move |e: String| (stage, e);
    let _lock = OperationLock::acquire(layout).map_err(at(Stage::Toolchain))?;
    fs::create_dir_all(layout.logs()).map_err(|e| (Stage::Toolchain, e.to_string()))?;
    let log_path = layout.logs().join(format!("install-{}.log", util::now_secs()));
    let mut log = File::create(&log_path).map_err(|e| (Stage::Toolchain, format!("Cannot create the log: {e}")))?;
    reporter.update(|p| {
        *p = Progress { log_path: Some(log_path.clone()), ..Progress::default() };
    });
    let mut state = State::load(layout);
    let tools = tools(opts);

    // 1. Toolchain.
    reporter.begin(Stage::Toolchain);
    let entries = manifest::entries();
    let toolchain_fp = if opts.dev_toolchain {
        util::fingerprint(&[("dev", slash(&tools.llvm_bin)), ("deps", slash(&tools.deps)), ("cmake", slash(&tools.cmake))])
    } else {
        util::fingerprint(&entries.iter().map(|e| (e.name.as_str(), e.sha256.clone())).collect::<Vec<_>>())
    };
    if opts.dev_toolchain {
        for path in [&tools.llvm_bin, &tools.deps, &tools.cmake] {
            if !path.exists() {
                return Err((Stage::Toolchain, format!("Development toolchain not found: {}", path.display())));
            }
        }
        reporter.finish(Stage::Toolchain, true);
    } else {
        let skipped = fetch_toolchain(layout, &entries, reporter, cancel).map_err(at(Stage::Toolchain))?;
        let source_current = opts.source.as_ref().is_none_or(|e| download::is_installed(e, &opts.workspace));
        if let Some(entry) = &opts.source {
            crate::release::sync_source(
                entry,
                layout,
                &opts.workspace,
                &|line| reporter.line(line),
                |done, total| {
                    let total = total.unwrap_or(done.max(1));
                    reporter.fraction(done as f32 / total as f32, format!("{}: {} of {}", entry.name, util::human_bytes(done), util::human_bytes(total)))
                },
                cancel,
            )
            .map_err(at(Stage::Toolchain))?;
        }
        reporter.finish(Stage::Toolchain, skipped && source_current);
    }
    state.stages.insert(Stage::Toolchain.key().into(), toolchain_fp);
    state.save(layout).map_err(at(Stage::Toolchain))?;

    // 2. Extract (after checking the disc again: the image may have changed since it was chosen).
    reporter.begin(Stage::Extract);
    reporter.fraction(0.0, "Checking the disc image…".into());
    let report = disc::inspect(&opts.image).map_err(at(Stage::Extract))?;
    if !report.is_supported() {
        return Err((Stage::Extract, report.explanation()));
    }
    let data = layout.disc().join(&report.game_id);
    let image_meta = fs::metadata(&opts.image).map_err(|e| (Stage::Extract, e.to_string()))?;
    let extract_fp = util::fingerprint(&[
        ("image", slash(&std::path::absolute(&opts.image).unwrap_or(opts.image.clone()))),
        ("size", image_meta.len().to_string()),
        ("mtime", util::mtime_secs(&image_meta).to_string()),
        ("dol", report.dol_sha256.clone()),
    ]);
    if state.is_done(Stage::Extract.key(), &extract_fp) && data.join("sys/fst.bin").is_file() {
        reporter.finish(Stage::Extract, true);
    } else {
        state.stages.remove(Stage::Extract.key());
        let staging = util::sibling(&data, ".staging");
        util::remove_path(&staging).map_err(|e| (Stage::Extract, e.to_string()))?;
        disc::extract(
            &opts.image,
            &staging,
            |done, total| reporter.fraction(done as f32 / total.max(1) as f32, format!("{} of {}", util::human_bytes(done), util::human_bytes(total))),
            cancel,
        )
        .map_err(at(Stage::Extract))?;
        util::replace_dir(&staging, &data).map_err(at(Stage::Extract))?;
        reporter.finish(Stage::Extract, false);
    }
    state.stages.insert(Stage::Extract.key().into(), extract_fp);
    state.save(layout).map_err(at(Stage::Extract))?;

    // 3. Translate.
    reporter.begin(Stage::Translate);
    let translate_fp = translate(opts, &state, &report, &data, &mut log, reporter, cancel).map_err(at(Stage::Translate))?;
    state.stages.insert(Stage::Translate.key().into(), translate_fp.clone());
    state.save(layout).map_err(at(Stage::Translate))?;

    // 4. Configure.
    reporter.begin(Stage::Configure);
    let build_dir = layout.build().join("native");
    let generated = layout.build().join("generated");
    let args = configure_args(opts, &tools, &build_dir, &generated);
    let configure_fp = util::fingerprint(&[("args", args.join("\n")), ("translate", translate_fp)]);
    if state.is_done(Stage::Configure.key(), &configure_fp) && build_dir.join("build.ninja").is_file() {
        reporter.finish(Stage::Configure, true);
    } else {
        state.stages.remove(Stage::Configure.key());
        let mut command = tool_command(&tools.cmake, &tools);
        command.args(&args).current_dir(&opts.workspace);
        process::run(command, &mut log, |l| reporter.line(l), cancel).map_err(at(Stage::Configure))?;
        reporter.finish(Stage::Configure, false);
    }
    state.stages.insert(Stage::Configure.key().into(), configure_fp);
    state.save(layout).map_err(at(Stage::Configure))?;

    // 5. Build. Always run: Ninja itself knows what is out of date and a no-op takes seconds.
    reporter.begin(Stage::Build);
    let mut command = tool_command(&tools.cmake, &tools);
    command
        .args(["--build", &slash(&build_dir), "--target", "CastawaysRecompiled", "--parallel", &opts.jobs.to_string()])
        .current_dir(&opts.workspace);
    process::run(
        command,
        &mut log,
        |line| {
            reporter.line(line);
            if let Some((done, total)) = ninja_counter(line) {
                reporter.fraction(done as f32 / total.max(1) as f32, format!("{done} of {total} steps"));
            }
        },
        cancel,
    )
    .map_err(at(Stage::Build))?;
    reporter.finish(Stage::Build, false);

    // 6. Install through a staging folder, so a failure never breaks the installed game.
    reporter.begin(Stage::Install);
    install(layout, &build_dir, &data).map_err(at(Stage::Install))?;
    state.image = Some(std::path::absolute(&opts.image).unwrap_or(opts.image.clone()));
    state.installed_at = Some(util::now_secs());
    state.built_version = Some(crate::release::VERSION.to_string());
    state.stages.insert(Stage::Install.key().into(), util::now_secs().to_string());
    state.save(layout).map_err(at(Stage::Install))?;
    reporter.finish(Stage::Install, false);
    Ok(())
}

/// Returns true when every entry was already in place.
fn fetch_toolchain(layout: &Layout, entries: &[manifest::Entry], reporter: &Reporter, cancel: &AtomicBool) -> Result<bool> {
    let target = |entry: &manifest::Entry| match entry.kind {
        manifest::Kind::Tool => layout.toolchain().join(&entry.name),
        manifest::Kind::Dependency => layout.deps().join(&entry.name),
    };
    let missing: Vec<_> = entries.iter().filter(|e| !download::is_installed(e, &target(e))).collect();
    if missing.is_empty() {
        return Ok(true);
    }
    let total: u64 = missing.iter().map(|e| e.size.unwrap_or(50 * 1024 * 1024)).sum();
    let mut finished = 0u64;
    for entry in missing {
        check_cancel(cancel)?;
        reporter.line(&format!("Downloading {}…", entry.name));
        let archive = download::fetch(
            entry,
            &layout.downloads(),
            |done, _| {
                let overall = finished + done;
                reporter.fraction(
                    overall as f32 / total as f32,
                    format!("{}: {} of about {}", entry.name, util::human_bytes(overall), util::human_bytes(total)),
                )
            },
            cancel,
        )?;
        reporter.line(&format!("Unpacking {}…", entry.name));
        download::unpack(entry, &archive, &target(entry), cancel)?;
        // The unpacked tree carries the pin; the archive is no longer needed.
        let _ = fs::remove_file(&archive);
        finished += entry.size.unwrap_or(50 * 1024 * 1024);
    }
    Ok(false)
}

fn translator_dll(workspace: &Path) -> PathBuf {
    workspace.join("translator/src/Translator.Cli/bin/Release/net8.0/Translator.Cli.dll")
}

/// The workspace's project manifest with every path made absolute: the translation goes to the
/// launcher's build folder, never into the source tree.
fn derived_manifest(workspace: &Path, out_root: &Path) -> Result<String> {
    let source = fs::read_to_string(workspace.join("projects/castaway/manifest.yml")).map_err(|e| e.to_string())?;
    let mut replaced = [false; 3];
    let lines: Vec<String> = source
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let indent = &line[..line.len() - trimmed.len()];
            if trimmed.starts_with("workspace_root:") {
                replaced[0] = true;
                format!("{indent}workspace_root: \"{}\"", slash(workspace))
            } else if trimmed.starts_with("root: build/castaway") {
                replaced[1] = true;
                format!("{indent}root: \"{}\"", slash(out_root))
            } else if trimmed.starts_with("base_manifest: build/castaway/") {
                replaced[2] = true;
                format!("{indent}base_manifest: \"{}\"", slash(&out_root.join("base_manifest.json")))
            } else {
                line.to_string()
            }
        })
        .collect();
    if replaced.contains(&false) {
        return Err("projects/castaway/manifest.yml no longer has the expected workspace_root/output.root/base_manifest lines; update pipeline::derived_manifest.".into());
    }
    Ok(lines.join("\n") + "\n")
}

fn translate(
    opts: &Options,
    state: &State,
    report: &disc::DiscReport,
    data: &Path,
    log: &mut File,
    reporter: &Reporter,
    cancel: &AtomicBool,
) -> Result<String> {
    let ws = &opts.workspace;
    // Named "generated": the runtime includes "generated/RuntimeConfig.h" (see MKW_GENERATED_DIR).
    let out = opts.layout.build().join("generated");
    let manifest_text = derived_manifest(ws, &out)?;
    let dotnet = dotnet()?;
    let dll = translator_dll(ws);
    if !dll.is_file() {
        reporter.fraction(0.0, "Building the translator…".into());
        let mut command = Command::new(&dotnet);
        command
            .args(["build", &slash(&ws.join("translator/src/Translator.Cli/Translator.Cli.csproj")), "-c", "Release", "--nologo"])
            .current_dir(ws);
        process::run(command, log, |l| reporter.line(l), cancel)?;
    }
    let never = AtomicBool::new(false);
    let fp = util::fingerprint(&[
        ("dol", report.dol_sha256.clone()),
        ("translator", util::sha256_file(&dll, |_| {}, &never)?),
        ("manifest", util::sha256_hex(manifest_text.as_bytes())),
        ("function_map", util::sha256_file(&ws.join("projects/castaway/function_map.txt"), |_| {}, &never)?),
        ("natives", util::tree_listing_hash(&ws.join("runtime/src"))?),
    ]);
    let shards = out.join("build_shards/shards.cmake");
    if state.is_done(Stage::Translate.key(), &fp) && shards.is_file() {
        reporter.finish(Stage::Translate, true);
        return Ok(fp);
    }
    let manifest_path = opts.layout.build().join("translate-manifest.yml");
    util::write_atomic(&manifest_path, manifest_text.as_bytes())?;
    let manifest_arg = slash(&manifest_path);
    let dol = slash(&data.join("sys/main.dol"));
    let steps: [(&str, Vec<String>); 3] = [
        ("Translating functions", vec![
                "translate-recursive".into(),
                "0x8000403C".into(),
                "--project".into(),
                manifest_arg.clone(),
                // emit-build-shards reads this; without the option it is not written at all.
                "--output-metadata".into(),
                slash(&out.join("translation_metadata.json")),
                "--prune-stale".into(),
            ]),
        ("Generating data initialisers", vec!["generate-data-init".into(), "--project".into(), manifest_arg.clone()]),
        (
            "Writing the build graph",
            vec![
                "emit-build-shards".into(),
                "--project".into(),
                manifest_arg.clone(),
                "--base-metadata".into(),
                slash(&out.join("translation_metadata.json")),
                "--base-functions-dir".into(),
                slash(&out.join("functions")),
                "--native-source-dir".into(),
                slash(&ws.join("runtime/src")),
                "--out".into(),
                slash(&out.join("build_shards")),
            ],
        ),
    ];
    for (index, (label, args)) in steps.iter().enumerate() {
        reporter.fraction(index as f32 / steps.len() as f32, format!("{label}…"));
        let mut command = Command::new(&dotnet);
        command
            .arg(&dll)
            .args(args)
            .current_dir(ws)
            // Measured slower on this game (2026-10-20).
            .env("RECOMP_ABI_NONVOLATILE_LOCALS", "0")
            .env("RECOMP_ABI_VOLATILE_LOCALS", "0")
            .env("RECOMP_CASTAWAY_DOL", &dol)
            .env("DOTNET_ROLL_FORWARD", "Major");
        process::run(command, log, |l| reporter.line(l), cancel)?;
    }
    reporter.finish(Stage::Translate, false);
    Ok(fp)
}

/// The FetchContent names the runtime's CMake declares (see Launcher/NativeBuildFlags.ps1).
const DEPENDENCIES: [&str; 13] =
    ["SDL", "abseil-cpp", "dawn_prebuilt", "fmt", "freetype", "imgui", "libusb", "png", "sqlite3", "tracy", "xxhash", "zlib", "zstd"];

fn configure_args(opts: &Options, tools: &Tools, build_dir: &Path, generated: &Path) -> Vec<String> {
    let bin = |name: &str| slash(&tools.llvm_bin.join(name));
    let mut args = vec![
        "-S".into(),
        slash(&opts.workspace.join("runtime")),
        "-B".into(),
        slash(build_dir),
        "-G".into(),
        "Ninja".into(),
        format!("-DCMAKE_MAKE_PROGRAM={}", slash(&tools.ninja)),
    ];
    if cfg!(windows) {
        args.extend([
            format!("-DCMAKE_C_COMPILER={}", bin("x86_64-w64-mingw32-clang.exe")),
            format!("-DCMAKE_CXX_COMPILER={}", bin("x86_64-w64-mingw32-clang++.exe")),
            format!("-DCMAKE_RC_COMPILER={}", bin("x86_64-w64-mingw32-windres.exe")),
            "-DCMAKE_SYSTEM_PROCESSOR=x86_64".into(),
        ]);
    } else {
        // Apple Silicon only: the runtime has no Intel Mac backend (runtime/CMakeLists.txt).
        args.extend([
            format!("-DCMAKE_C_COMPILER={}", bin("clang")),
            format!("-DCMAKE_CXX_COMPILER={}", bin("clang++")),
            "-DCMAKE_OSX_ARCHITECTURES=arm64".into(),
        ]);
    }
    args.extend([
        "-DCMAKE_BUILD_TYPE=Release".into(),
        "-DAURORA_DAWN_PROVIDER=package".into(),
        "-DAURORA_SDL3_PROVIDER=vendor".into(),
        "-DCMAKE_POLICY_DEFAULT_CMP0168=NEW".into(),
        "-DFETCHCONTENT_FULLY_DISCONNECTED=ON".into(),
        format!("-DMKW_GENERATED_DIR={}", slash(generated)),
        format!("-DMKW_TRANSLATED_SHARD_MANIFEST={}", slash(&generated.join("build_shards/shards.cmake"))),
        format!("-DMKW_TRANSLATED_COMPILE_JOBS={}", opts.translated_jobs),
    ]);
    if cfg!(windows) {
        args.push("-DAWK:FILEPATH=".into());
    }
    for name in DEPENDENCIES {
        args.push(format!("-DFETCHCONTENT_SOURCE_DIR_{}={}", name.to_uppercase(), slash(&tools.deps.join(name))));
    }
    // Profile-guided optimisation with the profile shipped in projects/castaway (execution counts
    // per function from a training run; it holds no game code). Functions the profile does not
    // know are compiled normally. Its hash goes into the flags, so a new profile reconfigures and
    // recompiles everything it affects. Windows only: the profile is written by the pinned
    // llvm-mingw clang, and Apple's clang may not read that profile format version.
    let profile = opts.workspace.join("projects/castaway/castaway.profdata");
    if !cfg!(windows) {
        return args;
    }
    if let Ok(hash) = util::sha256_file(&profile, |_| {}, &AtomicBool::new(false)) {
        let flags = format!(
            "-fprofile-instr-use=\"{}\" -Wno-profile-instr-unprofiled -Wno-profile-instr-out-of-date -Wno-backend-plugin -DCASTAWAYS_PROFILE={}",
            slash(&profile),
            &hash[..12]
        );
        args.push(format!("-DCMAKE_C_FLAGS={flags}"));
        args.push(format!("-DCMAKE_CXX_FLAGS={flags}"));
    }
    args
}

/// A command whose PATH holds only the pinned toolchain and the system itself, so tools the user
/// happens to have installed (another MinGW, another CMake, Homebrew's) cannot leak into the build.
fn tool_command(program: &Path, tools: &Tools) -> Command {
    let mut command = Command::new(program);
    let mut path = vec![tools.llvm_bin.clone()];
    if let Some(dir) = tools.cmake.parent() {
        path.push(dir.to_path_buf());
    }
    if let Some(dir) = tools.ninja.parent() {
        path.push(dir.to_path_buf());
    }
    #[cfg(windows)]
    {
        let system_root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        path.extend([system_root.join("System32"), system_root.clone()]);
    }
    #[cfg(not(windows))]
    path.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    if let Ok(joined) = std::env::join_paths(path) {
        command.env("PATH", joined);
    }
    command
}

/// Ninja's "[123/737] Building CXX object ..." counter.
fn ninja_counter(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix('[')?;
    let (counter, _) = rest.split_once(']')?;
    let (done, total) = counter.split_once('/')?;
    Some((done.trim().parse().ok()?, total.trim().parse().ok()?))
}

fn install(layout: &Layout, build_dir: &Path, data: &Path) -> Result<()> {
    let exe = build_dir.join(layout::GAME_EXE);
    if !exe.is_file() {
        return Err(format!("The build did not produce {}", exe.display()));
    }
    let game = layout.game();
    let staging = util::sibling(&game, ".staging");
    util::remove_path(&staging).map_err(|e| e.to_string())?;
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(build_dir).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let wanted = name == layout::GAME_EXE.to_lowercase() || name.ends_with(".dll") || name.ends_with(".dylib") || name == "dsp_coef.bin";
        if wanted && path.is_file() {
            fs::copy(&path, staging.join(entry.file_name())).map_err(|e| format!("Cannot copy {}: {e}", path.display()))?;
        }
    }
    let bootstrap = build_dir.join("wii_bootstrap");
    if bootstrap.is_dir() {
        util::copy_tree(&bootstrap, &staging.join("wii_bootstrap"))?;
    }
    util::replace_dir(&staging, &game)?;
    layout.write_portable_marker()?;
    config_file::set_dvd_root(&layout.config_toml(), data)
}

/// Starts the installed game outside the launcher's job, so closing the launcher leaves it running.
/// Puts "Castaways Recompiled" on the user's desktop. It starts this launcher with `--play`: a
/// quick look for an update, then straight into the game (the window only opens when there is an
/// update). The launcher replaces itself in place, so the shortcut survives updates.
pub fn create_desktop_shortcut(layout: &Layout) -> Result<()> {
    if !layout.game_exe().is_file() {
        return Err("The game is not installed yet.".into());
    }
    if !cfg!(windows) {
        return Err("Desktop shortcuts are only made on Windows.".into());
    }
    let launcher = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = launcher.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut arguments = format!("--play --home \"{}\"", layout.home.display());
    if layout.portable {
        arguments.push_str(" --portable");
    }
    // WScript.Shell writes the .lnk; the values go in through the environment, so spaces and
    // quotes in them need no escaping. GetFolderPath follows a Desktop moved into OneDrive.
    const SCRIPT: &str = "$d = [Environment]::GetFolderPath('Desktop'); \
        $s = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $d 'Castaways Recompiled.lnk')); \
        $s.TargetPath = $env:CASTAWAYS_LAUNCHER; $s.Arguments = $env:CASTAWAYS_ARGUMENTS; \
        $s.WorkingDirectory = $env:CASTAWAYS_FOLDER; $s.IconLocation = $env:CASTAWAYS_LAUNCHER + ',0'; \
        $s.Description = 'Castaways Recompiled'; $s.Save()";
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
        .env("CASTAWAYS_LAUNCHER", &launcher)
        .env("CASTAWAYS_ARGUMENTS", &arguments)
        .env("CASTAWAYS_FOLDER", &folder);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(|e| format!("Cannot create the shortcut: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("Cannot create the shortcut: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

pub fn launch_game(layout: &Layout) -> Result<()> {
    let exe = layout.game_exe();
    if !exe.is_file() {
        return Err("The game is not installed yet.".into());
    }
    let spawn = |flags: u32| {
        let mut command = Command::new(&exe);
        command.current_dir(layout.game());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(flags);
        }
        let _ = flags;
        command.spawn()
    };
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    // Breakaway fails when the launcher itself was started inside a job that forbids it.
    spawn(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(0)).map(|_| ()).map_err(|e| format!("Cannot start the game: {e}"))
}
