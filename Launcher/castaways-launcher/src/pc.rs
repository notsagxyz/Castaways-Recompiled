//! Can this PC build and run the game? System version, CPU level, memory, free disk space, and the
//! tools the build needs (.NET; on macOS also Apple's compiler).

use std::path::Path;

use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

pub struct Check {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
}

pub struct PcReport {
    pub checks: Vec<Check>,
    /// Parallel compile jobs for this PC, from cores and memory.
    pub jobs: usize,
    /// Jobs for the heavy translated-code shards (MKW_TRANSLATED_COMPILE_JOBS).
    pub translated_jobs: usize,
}

impl PcReport {
    pub fn can_build(&self) -> bool {
        self.checks.iter().all(|c| c.status != Status::Fail)
    }
}

/// Disk the first build needs besides the extracted disc: toolchain + sources (~1.0 GB measured)
/// and the build folder plus the installed game (0.7 GB + 0.1 GB measured on the first full
/// launcher run, 2026-11-28; rounded up for headroom).
pub const TOOLCHAIN_BYTES: u64 = 1_100 * 1024 * 1024;
pub const BUILD_BYTES: u64 = 1_200 * 1024 * 1024;
/// Peak memory of one clang job on a translated shard (estimate; the job count adapts to it).
const BYTES_PER_JOB: u64 = 2 * 1024 * 1024 * 1024;
const RESERVED_RAM: u64 = 3 * 1024 * 1024 * 1024;

pub fn probe(home: &Path, disc_bytes: u64) -> PcReport {
    let mut checks = Vec::new();

    #[cfg(not(target_os = "macos"))]
    {
        let (major, minor, build) = windows_version();
        checks.push(match (major, build) {
            (10, b) if b >= 22000 => Check { name: "Windows", status: Status::Ok, detail: format!("Windows 11 (build {b})") },
            (10, b) if b >= 10240 => Check { name: "Windows", status: Status::Ok, detail: format!("Windows 10 (build {b})") },
            _ => Check {
                name: "Windows",
                status: Status::Fail,
                detail: format!("Windows {major}.{minor} (build {build}); {}", tr("Windows 10 or 11 (64-bit) is required", "se necesita Windows 10 u 11 (64 bits)")),
            },
        });
    }
    #[cfg(target_os = "macos")]
    checks.extend(macos::checks());

    let v3 = cpu_has(&["avx2", "fma", "bmi1", "bmi2", "lzcnt", "movbe"]);
    let v2 = cpu_has(&["sse4.2", "popcnt", "ssse3"]);
    checks.push(if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            Check { name: "Processor", status: Status::Ok, detail: "Apple Silicon".into() }
        } else {
            Check { name: "Processor", status: Status::Fail, detail: tr("Intel Macs are not supported: the game needs an Apple Silicon Mac (M1 or newer)", "Las Mac con Intel no son compatibles: el juego necesita una Mac con Apple Silicon (M1 o posterior)").into() }
        }
    } else if v3 {
        Check { name: "Processor", status: Status::Ok, detail: "x86-64-v3 (AVX2, FMA, BMI2)".into() }
    } else if v2 {
        Check {
            name: "Processor",
            status: Status::Fail,
            detail: tr("No AVX2/FMA/BMI2. The game is built for x86-64-v3; an x86-64-v2 build is planned but not available yet", "Sin AVX2/FMA/BMI2. El juego se compila para x86-64-v3; una versión x86-64-v2 está planeada pero todavía no existe").into(),
        }
    } else {
        Check { name: "Processor", status: Status::Fail, detail: tr("This processor is too old (no SSE4.2)", "Este procesador es demasiado viejo (sin SSE4.2)").into() }
    });

    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (ram_bytes, _) = memory();
    let gb = |b: u64| b as f64 / (1024.0 * 1024.0 * 1024.0);
    checks.push(if ram_bytes >= 8 * 1024 * 1024 * 1024 - 512 * 1024 * 1024 {
        Check { name: "Memory", status: Status::Ok, detail: format!("{:.0} GB, {cores} {}", gb(ram_bytes), tr("threads", "hilos")) }
    } else {
        Check {
            name: "Memory",
            status: Status::Warn,
            detail: format!("{:.0} GB: {}", gb(ram_bytes), tr("the build will use fewer parallel jobs and take longer", "la compilación va a usar menos tareas en paralelo y tardar más")),
        }
    });

    let needed = TOOLCHAIN_BYTES + BUILD_BYTES + disc_bytes;
    let free_bytes = free_space(home);
    checks.push(match free_bytes {
        Some(free) if free >= needed => Check {
            name: "Disk space",
            status: Status::Ok,
            detail: format!("{:.1} GB {}, {} {:.1} GB {}", gb(free), tr("free", "libres"), tr("about", "se necesitan unos"), gb(needed), tr("needed", "")).trim_end().to_string(),
        },
        Some(free) => Check {
            name: "Disk space",
            status: Status::Fail,
            detail: format!("{:.1} GB {} {}, {} {:.1} GB {}", gb(free), tr("free on the drive of", "libres en la unidad de"), home.display(), tr("about", "se necesitan unos"), gb(needed), tr("needed", "")).trim_end().to_string(),
        },
        None => Check { name: "Disk space", status: Status::Warn, detail: tr("Could not read the free space", "No se pudo leer el espacio libre").into() },
    });

    checks.push(Check {
        name: "Graphics",
        status: Status::Ok,
        detail: if cfg!(target_os = "macos") { "Metal".into() } else { tr("Direct3D 12 or Vulkan; the game picks one when it starts", "Direct3D 12 o Vulkan; el juego elige uno al arrancar").into() },
    });

    checks.push(dotnet_check());

    let by_memory = (ram_bytes.saturating_sub(RESERVED_RAM) / BYTES_PER_JOB).max(1) as usize;
    let jobs = cores.min(by_memory).max(1);
    let translated_jobs = (jobs * 3 / 4).max(1);
    PcReport { checks, jobs, translated_jobs }
}

/// The translator is a .NET 8 program (run with roll-forward, so 8 or newer). Checked here so a
/// missing runtime shows up before the downloads, not halfway through the build.
fn dotnet_check() -> Check {
    const NAME: &str = ".NET";
    let missing = || Check {
        name: NAME,
        status: Status::Fail,
        detail: tr("The .NET Runtime 8 (or newer) is needed to translate the game: install it from dotnet.microsoft.com/download, then check again", "Se necesita .NET Runtime 8 (o más nuevo) para traducir el juego: instalalo desde dotnet.microsoft.com/download y volvé a comprobar").into(),
    };
    let Ok(dotnet) = crate::pipeline::dotnet() else { return missing() };
    let mut command = std::process::Command::new(dotnet);
    command.arg("--list-runtimes");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let Ok(output) = command.output() else { return missing() };
    // Lines look like "Microsoft.NETCore.App 8.0.11 [C:\Program Files\dotnet\shared\...]".
    let newest = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("Microsoft.NETCore.App "))
        .filter_map(|rest| rest.split_whitespace().next().map(str::to_owned))
        .filter(|version| version.split('.').next().and_then(|m| m.parse::<u32>().ok()).is_some_and(|m| m >= 8))
        .last();
    match newest {
        Some(version) => Check { name: NAME, status: Status::Ok, detail: format!(".NET Runtime {version}") },
        None => missing(),
    }
}

/// Rough first-build time. Measured 2026-11-28: the whole install (extract, translate, configure,
/// 889 build steps) took 7.5 min with 6 jobs, i.e. about 30 job-minutes of compiling plus ~2.5 min
/// that does not scale with the job count.
pub fn estimated_build_minutes(jobs: usize) -> u64 {
    const JOB_MINUTES: u64 = 30;
    JOB_MINUTES.div_ceil(jobs.max(1) as u64) + 3
}

fn cpu_has(features: &[&str]) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        features.iter().all(|f| match *f {
            "avx2" => std::arch::is_x86_feature_detected!("avx2"),
            "fma" => std::arch::is_x86_feature_detected!("fma"),
            "bmi1" => std::arch::is_x86_feature_detected!("bmi1"),
            "bmi2" => std::arch::is_x86_feature_detected!("bmi2"),
            "lzcnt" => std::arch::is_x86_feature_detected!("lzcnt"),
            "movbe" => std::arch::is_x86_feature_detected!("movbe"),
            "sse4.2" => std::arch::is_x86_feature_detected!("sse4.2"),
            "popcnt" => std::arch::is_x86_feature_detected!("popcnt"),
            "ssse3" => std::arch::is_x86_feature_detected!("ssse3"),
            _ => false,
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = features;
        false
    }
}

#[cfg(windows)]
fn windows_version() -> (u32, u32, u32) {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    // RtlGetVersion reports the real version; GetVersionEx lies to unmanifested programs.
    unsafe { RtlGetVersion(&mut info) };
    (info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn windows_version() -> (u32, u32, u32) {
    (0, 0, 0)
}

/// (total, available) physical memory in bytes.
#[cfg(windows)]
fn memory() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return (0, 0);
    }
    (status.ullTotalPhys, status.ullAvailPhys)
}

#[cfg(target_os = "macos")]
fn memory() -> (u64, u64) {
    let total = macos::run("sysctl", &["-n", "hw.memsize"]).and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    (total, 0)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn memory() -> (u64, u64) {
    (0, 0)
}

/// Free bytes on the drive that holds `path` (or its nearest existing parent).
#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut existing = path;
    while !existing.exists() {
        existing = existing.parent()?;
    }
    let wide: Vec<u16> = existing.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// Free bytes on the volume that holds `path` (or its nearest existing parent), from `df -k`.
#[cfg(not(windows))]
pub fn free_space(path: &Path) -> Option<u64> {
    let mut existing = path;
    while !existing.exists() {
        existing = existing.parent()?;
    }
    let output = std::process::Command::new("/bin/df").arg("-k").arg(existing).output().ok()?;
    // Header, then "Filesystem 1024-blocks Used Available Capacity ...".
    let text = String::from_utf8_lossy(&output.stdout);
    let available: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(available * 1024)
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{Check, Status, tr};

    /// The output of a system tool, if it ran and succeeded.
    pub fn run(program: &str, args: &[&str]) -> Option<String> {
        let output = std::process::Command::new(program).args(args).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub fn checks() -> Vec<Check> {
        let version = run("sw_vers", &["-productVersion"]).map(|v| v.trim().to_string()).unwrap_or_default();
        let major: u32 = version.split('.').next().and_then(|m| m.parse().ok()).unwrap_or(0);
        let system = match major {
            13.. => Check { name: "macOS", status: Status::Ok, detail: format!("macOS {version}") },
            11 | 12 => Check { name: "macOS", status: Status::Warn, detail: format!("macOS {version}: {}", tr("not tested; macOS 13 or newer is recommended", "no probado; se recomienda macOS 13 o más nuevo")) },
            _ => Check { name: "macOS", status: Status::Fail, detail: format!("macOS {version}; {}", tr("macOS 11 or newer is required", "se necesita macOS 11 o más nuevo")) },
        };
        let compiler = if crate::pipeline::apple_compiler_installed() {
            Check { name: "Compiler", status: Status::Ok, detail: "Apple Command Line Tools".into() }
        } else {
            Check {
                name: "Compiler",
                status: Status::Fail,
                detail: tr("Apple's Command Line Tools are needed to compile the game: open Terminal, run  xcode-select --install , then check again", "Se necesitan las Command Line Tools de Apple para compilar el juego: abrí Terminal, ejecutá  xcode-select --install  y volvé a comprobar").into(),
            }
        };
        vec![system, compiler]
    }
}
