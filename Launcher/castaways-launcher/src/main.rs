//! Castaways Recompiled launcher.
//!
//! Builds the game on the user's PC from the user's own disc image: checks the disc and the PC,
//! downloads a pinned toolchain, extracts, translates and compiles locally, installs the result
//! and starts it.
//!
//! Without arguments it opens the window. Subcommands run the same code headless (for tests and
//! scripted use): `check-disc`, `check-pc`, `fetch`, `install`, `play`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
mod beach_video;
mod config_file;
mod disc;
mod download;
mod gui;
mod i18n;
mod layout;
mod manifest;
mod pc;
mod pipeline;
mod process;
mod release;
mod state;
mod supported;
mod util;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use layout::Layout;

const USAGE: &str = "\
Castaways Recompiled launcher

USAGE:
  CastawaysLauncher [OPTIONS] [IMAGE]           open the launcher window (with IMAGE chosen)
  CastawaysLauncher [OPTIONS] check-disc IMAGE  identify a disc image and check main.dol
  CastawaysLauncher [OPTIONS] check-pc          check Windows, CPU, memory and disk space
  CastawaysLauncher [OPTIONS] fetch [NAME...]   download and unpack pinned tools (all if none named)
  CastawaysLauncher extract IMAGE DIR           extract the game data (sys/ + files/) into DIR
  CastawaysLauncher [OPTIONS] install IMAGE     run the whole build without the window
  CastawaysLauncher [OPTIONS] play              start the installed game
  CastawaysLauncher check-update                say whether a newer release is published
  CastawaysLauncher [OPTIONS] update            replace this launcher with the newest release
  CastawaysLauncher [OPTIONS] fetch-source      download this release's source package

OPTIONS:
  --home DIR         data folder for the toolchain, disc data, build and game (about 5 GB;
                     default: the last one chosen, else %LOCALAPPDATA%\\CastawaysRecompiled)
  --portable         keep the game's settings and saves in DIR\\UserData instead of
                     %LOCALAPPDATA%\\CastawaysRecompiled
  --workspace DIR    build from this checkout instead of the release's source package
  --dev-toolchain    use the checkout's toolchain/llvm-mingw, Dependencies/ and the CMake on PATH
  --play             start the game right away when it is up to date (the desktop shortcut);
                     opens the window when there is an update
";

struct Cli {
    home: Option<PathBuf>,
    portable: bool,
    workspace: Option<PathBuf>,
    dev_toolchain: bool,
    play: bool,
    /// Set by the previous launcher after it replaced itself: go on to update the game.
    updated: bool,
    command: Vec<String>,
}

fn parse(args: Vec<String>) -> Result<Cli, String> {
    let mut cli = Cli { home: None, portable: false, workspace: None, dev_toolchain: false, play: false, updated: false, command: Vec::new() };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => cli.home = Some(args.next().ok_or("--home needs a folder")?.into()),
            "--portable" => cli.portable = true,
            "--workspace" => cli.workspace = Some(args.next().ok_or("--workspace needs a folder")?.into()),
            "--dev-toolchain" => cli.dev_toolchain = true,
            "--play" => cli.play = true,
            "--updated" => cli.updated = true,
            "-h" | "--help" | "help" => cli.command = vec!["help".into()],
            _ if arg.starts_with("--") => return Err(format!("Unknown option {arg}")),
            _ => cli.command.push(arg),
        }
    }
    Ok(cli)
}

/// The release build is a GUI program; subcommands borrow the console they were started from.
fn attach_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() -> ExitCode {
    process::kill_children_on_exit();
    let cli = match parse(std::env::args().skip(1).collect()) {
        Ok(cli) => cli,
        Err(e) => {
            attach_console();
            eprintln!("{e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let layout = Layout::new(cli.home.clone(), cli.portable);
    // What the game is built from: a checkout named on the command line, else the release's
    // source package (kept in the data folder), else the checkout the launcher sits in.
    let workspace: Option<(PathBuf, Option<manifest::Entry>)> = match (&cli.workspace, release::source_entry()) {
        (Some(_), _) => layout::find_workspace(cli.workspace.clone()).map(|w| (w, None)),
        (None, Some(entry)) => Some((layout.source(), Some(entry))),
        (None, None) => layout::find_workspace(None).map(|w| (w, None)),
    };
    // No command, or a lone disc image path (an image dropped on the launcher's icon): the window.
    let image = match cli.command.as_slice() {
        [single] if std::path::Path::new(single).is_file() => Some(PathBuf::from(single)),
        _ => None,
    };
    let Some((command, rest)) = cli.command.split_first().filter(|_| image.is_none()) else {
        release::remove_old_launcher();
        let mut update = None;
        if cli.play && layout.game_exe().is_file() && !needs_rebuild(&layout) {
            // The desktop shortcut: a quick look for an update, then straight into the game.
            update = release::check(std::time::Duration::from_secs(4));
            if update.is_none() && pipeline::launch_game(&layout).is_ok() {
                return ExitCode::SUCCESS;
            }
        }
        let config = gui::Config { layout, workspace, dev_toolchain: cli.dev_toolchain, image, update, updated: cli.updated };
        return match gui::run(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                rfd::MessageDialog::new().set_title("Castaways Recompiled").set_description(format!("The launcher window could not open: {e}")).show();
                ExitCode::FAILURE
            }
        };
    };
    attach_console();
    let result = match command.as_str() {
        "help" => {
            println!("{USAGE}");
            Ok(())
        }
        "check-disc" => rest.first().ok_or("check-disc needs an image path".to_string()).and_then(|p| check_disc(p.into())),
        "check-pc" => {
            check_pc(&layout);
            Ok(())
        }
        "fetch" => fetch(&layout, rest),
        "extract" => match rest {
            [image, dir] => extract(image.into(), dir.into()),
            _ => Err("extract needs an image path and a destination folder".into()),
        },
        "install" => match (rest.first(), workspace) {
            (None, _) => Err("install needs an image path".into()),
            (_, None) => Err("The source package (runtime/, translator/, projects/castaway/) was not found; pass --workspace.".into()),
            (Some(image), Some((workspace, source))) => install(layout, workspace, source, image.into(), cli.dev_toolchain),
        },
        "play" => pipeline::launch_game(&layout),
        "check-update" => {
            match release::check(std::time::Duration::from_secs(15)) {
                Some(found) => println!("Version {} is available (this is {}).", found.version(), release::VERSION),
                None => println!("Version {} is the newest one (or the releases could not be read).", release::VERSION),
            }
            Ok(())
        }
        "update" => match release::check(std::time::Duration::from_secs(15)) {
            None => {
                println!("Version {} is the newest one (or the releases could not be read).", release::VERSION);
                Ok(())
            }
            Some(found) => release::install_launcher(&found, &layout, |_, _| {}, &AtomicBool::new(false)).map(|exe| {
                println!("Updated to {}: {}", found.version(), exe.display());
            }),
        },
        "fetch-source" => match (release::source_entry(), &workspace) {
            (Some(entry), Some((folder, _))) => {
                let line = |text: &str| println!("{text}");
                release::sync_source(&entry, &layout, folder, &line, |_, _| {}, &AtomicBool::new(false))
                    .map(|()| println!("Source for version {} in {}", release::VERSION, folder.display()))
            }
            _ => Err("This is a development build: it builds from a checkout, not from a release.".into()),
        },
        other => Err(format!("Unknown command {other}\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn check_disc(path: PathBuf) -> Result<(), String> {
    let started = std::time::Instant::now();
    let report = disc::inspect(&path)?;
    println!("image:        {}", report.path.display());
    println!("format:       {}", report.format);
    println!("game id:      {}", report.game_id);
    println!("title:        {}", report.title);
    println!("revision:     {}", report.disc_version);
    println!("main.dol:     {}", report.dol_sha256);
    println!("game data:    {} files, {}", report.file_count, util::human_bytes(report.data_bytes));
    println!("checked in:   {:.1} s", started.elapsed().as_secs_f32());
    println!("verdict:      {}", report.explanation());
    if report.is_supported() { Ok(()) } else { Err("unsupported disc".into()) }
}

fn extract(image: PathBuf, dir: PathBuf) -> Result<(), String> {
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let started = std::time::Instant::now();
    let cancel = AtomicBool::new(false);
    let mut last = 0u64;
    disc::extract(
        &image,
        &dir,
        |done, total| {
            if done - last >= 64 * 1024 * 1024 || done == total {
                last = done;
                eprint!("\r{} / {}   ", util::human_bytes(done), util::human_bytes(total));
            }
        },
        &cancel,
    )?;
    eprintln!("\rextracted in {:.1} s -> {}", started.elapsed().as_secs_f32(), dir.display());
    Ok(())
}

fn check_pc(layout: &Layout) {
    let report = pc::probe(&layout.home, 0);
    for check in &report.checks {
        let mark = match check.status {
            pc::Status::Ok => "ok  ",
            pc::Status::Warn => "warn",
            pc::Status::Fail => "FAIL",
        };
        println!("[{mark}] {:<11} {}", check.name, check.detail);
    }
    println!("jobs: {} (translated shards: {}), estimated first build: ~{} min", report.jobs, report.translated_jobs, pc::estimated_build_minutes(report.jobs));
}

fn fetch(layout: &Layout, names: &[String]) -> Result<(), String> {
    let entries: Vec<_> = manifest::entries().into_iter().filter(|e| names.is_empty() || names.contains(&e.name)).collect();
    if entries.is_empty() {
        return Err(format!("No manifest entry named {}", names.join(", ")));
    }
    let _lock = layout::OperationLock::acquire(layout)?;
    let cancel = AtomicBool::new(false);
    for entry in entries {
        let target = match entry.kind {
            manifest::Kind::Tool => layout.toolchain().join(&entry.name),
            manifest::Kind::Dependency => layout.deps().join(&entry.name),
        };
        if download::is_installed(&entry, &target) {
            println!("{:<14} already installed", entry.name);
            continue;
        }
        let started = std::time::Instant::now();
        let mut last = 0u64;
        let mut announced = false;
        let archive = download::fetch(
            &entry,
            &layout.downloads(),
            |done, total| {
                // The first report carries the bytes already on disk.
                if !announced {
                    announced = true;
                    if done > 0 && done < total.unwrap_or(u64::MAX) {
                        eprintln!("{:<14} resuming at {}", entry.name, util::human_bytes(done));
                    }
                }
                if done - last >= 8 * 1024 * 1024 || Some(done) == total {
                    last = done;
                    eprint!("\r{:<14} {} / {}   ", entry.name, util::human_bytes(done), total.map_or("?".into(), util::human_bytes));
                }
            },
            &cancel,
        )?;
        download::unpack(&entry, &archive, &target, &cancel)?;
        let _ = std::fs::remove_file(&archive);
        eprintln!("\r{:<14} verified and unpacked in {:.1} s -> {}", entry.name, started.elapsed().as_secs_f32(), target.display());
    }
    Ok(())
}

/// True when the installed game was built by another launcher version than this release.
pub fn needs_rebuild(layout: &Layout) -> bool {
    release::source_entry().is_some() && state::State::load(layout).built_version.as_deref() != Some(release::VERSION)
}

fn install(layout: Layout, workspace: PathBuf, source: Option<manifest::Entry>, image: PathBuf, dev_toolchain: bool) -> Result<(), String> {
    let report = pc::probe(&layout.home, 0);
    let options = pipeline::Options { layout, workspace, source, image, dev_toolchain, jobs: report.jobs, translated_jobs: report.translated_jobs };
    let shared: pipeline::Shared = Arc::new(Mutex::new(pipeline::Progress::default()));
    let cancel = AtomicBool::new(false);
    // Print stage changes and new log lines as they arrive.
    let printed = Mutex::new((None::<pipeline::Stage>, 0usize, -1i32));
    let print = || {
        let Ok(progress) = shared.try_lock() else { return };
        let Ok(mut seen) = printed.lock() else { return };
        if progress.stage != seen.0 {
            if let Some(stage) = progress.stage {
                eprintln!("== {}", stage.title());
            }
            seen.0 = progress.stage;
        }
        let new = progress.tail.len().saturating_sub(seen.1.min(progress.tail.len()));
        for line in progress.tail.iter().skip(progress.tail.len() - new) {
            eprintln!("   {line}");
        }
        seen.1 = progress.tail.len();
        if let Some(fraction) = progress.fraction {
            let percent = (fraction * 100.0) as i32;
            if percent / 10 != seen.2 / 10 {
                eprintln!("   {percent}% {}", progress.detail);
                seen.2 = percent;
            }
        }
    };
    pipeline::run(&options, &shared, &cancel, &print);
    let progress = shared.lock().map_err(|e| e.to_string())?.clone();
    if let Some(log) = &progress.log_path {
        eprintln!("log: {}", log.display());
    }
    match progress.outcome {
        Some(pipeline::Outcome::Success) => {
            println!("Installed: {}", options.layout.game_exe().display());
            Ok(())
        }
        Some(pipeline::Outcome::Failed { stage, message, hint }) => Err(format!("{} failed: {message}\n{hint}", stage.title())),
        Some(pipeline::Outcome::Cancelled) => Err("cancelled".into()),
        None => Err("the pipeline ended without a result".into()),
    }
}
