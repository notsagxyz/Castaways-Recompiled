//! Runs one build tool: output goes line by line to the log file and to a callback (for the
//! progress bar and the last-lines view); Cancel kills the process.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use crate::util::{CANCELLED, Result};

pub fn run(mut command: Command, log: &mut File, mut on_line: impl FnMut(&str), cancel: &AtomicBool) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // Its own process group, so Cancel can stop CMake, Ninja and every compiler under them at once.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let program = command.get_program().to_string_lossy().into_owned();
    let _ = writeln!(log, "> {program} {}", command.get_args().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot start {program}: {e}"))?;

    let (sender, receiver) = mpsc::channel::<String>();
    let mut readers = Vec::new();
    for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter()
        .flatten()
    {
        let sender = sender.clone();
        readers.push(std::thread::spawn(move || {
            // Tools print in whatever code page they like; decode lossily, line by line.
            for line in BufReader::new(stream).split(b'\n').map_while(|l| l.ok()) {
                let text = String::from_utf8_lossy(&line).trim_end_matches('\r').to_string();
                if sender.send(text).is_err() {
                    break;
                }
            }
        }));
    }
    drop(sender);

    let mut cancelled = false;
    loop {
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                let _ = writeln!(log, "{line}");
                on_line(&line);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !cancelled && cancel.load(Ordering::Relaxed) {
            cancelled = true;
            kill_tree(&mut child);
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    let status = child.wait().map_err(|e| format!("{program}: {e}"))?;
    let _ = log.flush();
    if cancelled {
        return Err(CANCELLED.to_string());
    }
    if !status.success() {
        return Err(format!("{} failed (exit code {}).", short_name(&program), status.code().unwrap_or(-1)));
    }
    Ok(())
}

/// CMake starts Ninja which starts clang: killing only the direct child would leave the rest
/// running with our pipes open.
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        // The group run() put the tool in has the tool's process id as its id.
        let _ = Command::new("/bin/kill").args(["-KILL", "--", &format!("-{}", child.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}

/// Puts the launcher in a job object that kills every process in it when the launcher exits, so
/// closing the window (or a crash) never leaves compilers running in the background.
pub fn kill_children_on_exit() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::*;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        // BREAKAWAY_OK lets the game itself leave the job (see pipeline::launch_game), so closing
        // the launcher never closes the game.
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        // The handle is deliberately leaked: it closes, and kills the job, when the process ends.
        AssignProcessToJobObject(job, GetCurrentProcess());
    }
}

fn short_name(program: &str) -> &str {
    program.rsplit(['/', '\\']).next().unwrap_or(program)
}
