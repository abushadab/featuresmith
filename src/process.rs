//! Detached processes and their identity. A signal is only sent to a PID whose start time still
//! matches the one recorded at launch.

use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use rustix::process::{Pid, Signal, kill_process, setsid};

use crate::error::{Error, Result};
use crate::fsx;

/// The CRC-32 the first version used for `ps` start times (zlib's).
pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// The fields of `/proc/<pid>/stat` after the command name; the first one is the state.
fn proc_stat(pid: u32) -> Option<Vec<String>> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(')')?;
    Some(rest.split_whitespace().map(str::to_string).collect())
}

/// A stable identity of a process's start: `/proc` start ticks on Linux, the `ps` start time where
/// there is no `/proc` (macOS).
pub fn start_ticks(pid: u32) -> Option<u64> {
    if Path::new("/proc").is_dir() {
        return proc_stat(pid)?.get(19)?.parse().ok();
    }
    ps_start_ticks(pid)
}

fn ps_start_ticks(pid: u32) -> Option<u64> {
    let output = Command::new("ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        // The text is the identity, so it must not depend on who asks: another terminal can have
        // another language, and a laptop travels between time zones.
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .ok()?;
    let started = String::from_utf8_lossy(&output.stdout);
    let started = started.trim();
    (output.status.success() && !started.is_empty()).then(|| u64::from(crc32(started.as_bytes())))
}

/// Whether `pid` is the same live (not zombie) process that was recorded.
pub fn alive(pid: Option<u32>, ticks: Option<u64>) -> bool {
    let Some(pid) = pid.filter(|p| *p > 0) else {
        return false;
    };
    let Some(current) = start_ticks(pid) else {
        return false;
    };
    ticks.is_none_or(|ticks| ticks == current)
        && proc_stat(pid).is_none_or(|fields| fields.first().is_none_or(|state| state != "Z"))
}

/// Ask exactly this process to stop, as Ctrl-C would.
pub fn interrupt(pid: u32) -> Result<()> {
    let target = i32::try_from(pid).ok().and_then(Pid::from_raw);
    let target = target.ok_or_else(|| Error::new(format!("Invalid process id {pid}")))?;
    kill_process(target, Signal::INT)
        .map_err(|e| Error::new(format!("Cannot signal process {pid}: {e}")))
}

/// End exactly this process at once; for one that was started a moment ago and cannot be kept.
pub fn kill(pid: u32) -> Result<()> {
    let target = i32::try_from(pid).ok().and_then(Pid::from_raw);
    let target = target.ok_or_else(|| Error::new(format!("Invalid process id {pid}")))?;
    kill_process(target, Signal::KILL)
        .map_err(|e| Error::new(format!("Cannot signal process {pid}: {e}")))
}

/// Start `command` in its own session, with no stdin and its output in two files. It outlives the
/// caller; while the caller lives a thread reaps it.
pub fn spawn_detached(
    mut command: Command,
    stdout: &Path,
    stderr: &Path,
) -> Result<(u32, Option<u64>)> {
    let program = Path::new(command.get_program()).to_path_buf();
    let open = |path: &Path| -> Result<File> {
        if let Some(parent) = path.parent() {
            fsx::create_dir_all(parent)?;
        }
        File::create(path).map_err(|e| fsx::os_error(&e, path))
    };
    command
        .stdin(Stdio::null())
        .stdout(open(stdout)?)
        .stderr(open(stderr)?);
    detach(&mut command);
    let mut child = command.spawn().map_err(|e| fsx::os_error(&e, &program))?;
    let pid = child.id();
    let ticks = start_ticks(pid);
    std::thread::spawn(move || child.wait());
    Ok((pid, ticks))
}

/// A new session, so the child survives the terminal and the caller's process group.
#[allow(unsafe_code)]
fn detach(command: &mut Command) {
    // SAFETY: `pre_exec` is unsafe because the closure runs between fork and exec, where only
    // async-signal-safe calls are allowed. It makes one system call, `setsid`, which is one, and it
    // neither allocates nor takes a lock. The standard library has no safe way to start a session.
    unsafe {
        command.pre_exec(|| {
            setsid()?;
            Ok(())
        });
    }
}
