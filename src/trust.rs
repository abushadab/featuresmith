//! Workspace trust: Claude Code ignores a project's permissions until its git root is trusted.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::{bail, config, fsx, json};

const KEY: &str = "hasTrustDialogAccepted";
pub const BACKUP_SUFFIX: &str = ".featuresmith-bak";

/// The file Claude Code keeps trust in.
pub fn claude_json_path() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(_) => config::claude_config_dir().join(".claude.json"),
        None => fsx::home_dir().join(".claude.json"),
    }
}

fn git_line(path: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !line.is_empty()).then_some(line)
}

/// The enclosing git repository root, or `path` itself outside a repository.
pub fn git_root(path: &Path) -> PathBuf {
    let path = fsx::resolve(path);
    match git_line(&path, &["rev-parse", "--show-toplevel"]) {
        Some(top) => fsx::resolve(Path::new(&top)),
        None => path,
    }
}

/// For a linked worktree, the main checkout's root (Claude Code keys trust on it).
fn main_checkout_root(path: &Path) -> Option<PathBuf> {
    let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let common = fsx::resolve(Path::new(&git_line(&fsx::resolve(path), &args)?));
    (fsx::file_name(&common) == ".git").then(|| common.parent().map(Path::to_path_buf))?
}

/// The git roots to trust: the project's, `repo_root`'s when different, and for a linked worktree
/// also its main checkout, which is the path Claude Code actually checks.
pub fn roots(project_dir: &Path, repo_root: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for path in [Some(project_dir), repo_root].into_iter().flatten() {
        for root in [Some(git_root(path)), main_checkout_root(path)]
            .into_iter()
            .flatten()
        {
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

/// Parse the file. A half-written file is retried once; an unreadable one is never replaced.
fn read(path: &Path, retry: bool) -> Result<Map<String, Value>> {
    let mut attempts = if retry { 2 } else { 1 };
    loop {
        attempts -= 1;
        let text = match fs::read(path) {
            Ok(bytes) => String::from_utf8(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
            Err(e) => bail!(
                "Cannot read {}: {}",
                path.display(),
                fsx::os_error(&e, path)
            ),
        };
        let parsed = match &text {
            Ok(text) if text.trim().is_empty() => return Ok(Map::new()),
            Ok(text) => json::parse_keeping(text).ok(),
            Err(_) => None,
        };
        match parsed {
            Some(Value::Object(map)) => return Ok(map),
            Some(_) => bail!(
                "{} does not hold a JSON object; refusing to touch it",
                path.display()
            ),
            None if attempts > 0 => sleep(Duration::from_millis(300)), // Claude Code may be mid-write
            None => bail!("{} is not valid JSON; refusing to touch it", path.display()),
        }
    }
}

fn is_trusted(data: &Map<String, Value>, root: &Path) -> bool {
    data.get("projects")
        .and_then(|projects| projects.get(root.display().to_string()))
        .is_some_and(|entry| entry[KEY] == true)
}

/// Which roots are already trusted. Writes nothing.
pub fn state(roots: &[PathBuf]) -> Result<Vec<(PathBuf, bool)>> {
    let data = read(&claude_json_path(), false)?;
    Ok(roots
        .iter()
        .map(|r| (r.clone(), is_trusted(&data, r)))
        .collect())
}

pub struct Report {
    path: PathBuf,
    /// `(root, was already trusted)`.
    results: Vec<(PathBuf, bool)>,
    /// Set when this call made the one-time backup.
    backup: Option<PathBuf>,
}

impl Report {
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .results
            .iter()
            .map(|(root, already)| {
                let verb = if *already {
                    "already trusted"
                } else {
                    "trusted"
                };
                format!("{verb}: {}", root.display())
            })
            .collect();
        if let Some(backup) = &self.backup {
            lines.push(format!(
                "backup of {}: {}",
                fsx::file_name(&self.path),
                backup.display()
            ));
        }
        lines
    }
}

/// Follow symlinks, so a linked config file stays a link.
fn real_path(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    for _ in 0..40 {
        let Ok(target) = fs::read_link(&path) else {
            break;
        };
        path = path
            .parent()
            .map_or(target.clone(), |parent| parent.join(&target));
    }
    fsx::resolve(&path)
}

fn write_atomically(path: &Path, data: &Map<String, Value>) -> Result<()> {
    let real = real_path(path);
    if let Some(parent) = real.parent() {
        fsx::create_dir_all(parent)?;
    }
    let mode = fs::metadata(&real).map_or(0o600, |m| m.permissions().mode() & 0o7777);
    let (temp, mut file) = fsx::temp_sibling(&real).map_err(|e| fsx::os_error(&e, &real))?;
    let written = (|| -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(data)?;
        file.write_all(json::restore(&text).as_bytes())?;
        file.write_all(b"\n")?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.sync_all()?;
        fs::rename(&temp, &real)
    })();
    written.map_err(|e| {
        let _ = fs::remove_file(&temp);
        fsx::os_error(&e, &real)
    })
}

/// Copy the original once, keeping its mode and time. A backup is there whole or not at all.
fn back_up(real: &Path) -> Result<Option<PathBuf>> {
    let backup = real.with_file_name(format!("{}{BACKUP_SUFFIX}", fsx::file_name(real)));
    if !real.exists() || backup.exists() {
        return Ok(None);
    }
    let failed = |e: std::io::Error| {
        Error::new(format!(
            "Cannot back up {} to {}: {}",
            real.display(),
            backup.display(),
            fsx::os_error(&e, &backup)
        ))
    };
    let (temp, _) = fsx::temp_sibling(&backup).map_err(failed)?;
    let copied = (|| -> std::io::Result<()> {
        fs::copy(real, &temp)?;
        // Reading is enough for both, and works when the copy is read-only like its original.
        let file = File::open(&temp)?;
        // The time is a nicety; some filesystems will not set it.
        let _ = fs::metadata(real)?
            .modified()
            .and_then(|time| file.set_modified(time));
        file.sync_all()?;
        fs::rename(&temp, &backup)
    })();
    copied.map_err(|e| {
        let _ = fs::remove_file(&temp);
        failed(e)
    })?;
    Ok(Some(backup))
}

/// Mark every root trusted. Changes only `projects[<root>].hasTrustDialogAccepted`, keeps one
/// backup of the original file, writes through a temp file and rename, then re-reads to verify. If a
/// concurrent Claude Code write removed the change, it tries once more.
pub fn ensure_trusted(roots: &[PathBuf]) -> Result<Report> {
    ensure_trusted_in(claude_json_path(), roots, write_atomically)
}

/// `ensure_trusted` with the file and the writer given, so tests can play a concurrent writer.
fn ensure_trusted_in(
    target: PathBuf,
    roots: &[PathBuf],
    write: impl Fn(&Path, &Map<String, Value>) -> Result<()>,
) -> Result<Report> {
    let data = read(&target, true)?;
    let results: Vec<(PathBuf, bool)> = roots
        .iter()
        .map(|r| (r.clone(), is_trusted(&data, r)))
        .collect();
    let pending: Vec<&PathBuf> = results
        .iter()
        .filter(|(_, done)| !done)
        .map(|(r, _)| r)
        .collect();
    let mut backup = None;
    if !pending.is_empty() {
        backup = back_up(&real_path(&target))?;
        for attempt in 0..2 {
            let mut data = read(&target, true)?;
            add_trust(&mut data, &pending, &target)?;
            write(&target, &data)
                .map_err(|e| Error::new(format!("Cannot write {}: {e}", target.display())))?;
            let written = read(&target, true)?;
            if pending.iter().all(|root| is_trusted(&written, root)) {
                break;
            }
            if attempt > 0 {
                bail!(
                    "Could not record workspace trust in {}: another process kept overwriting it. \
                     Close other Claude Code sessions and run `featuresmith trust` again.",
                    target.display()
                );
            }
            sleep(Duration::from_millis(200));
        }
    }
    Ok(Report {
        path: target,
        results,
        backup,
    })
}

fn add_trust(data: &mut Map<String, Value>, roots: &[&PathBuf], target: &Path) -> Result<()> {
    let projects = data.entry("projects").or_insert_with(|| json!({}));
    let Some(projects) = projects.as_object_mut() else {
        bail!(
            "'projects' in {} is not an object; refusing to touch it",
            target.display()
        );
    };
    for root in roots {
        let entry = projects
            .entry(root.display().to_string())
            .or_insert_with(|| json!({}));
        let Some(entry) = entry.as_object_mut() else {
            bail!(
                "projects[{}] in {} is not an object; refusing to touch it",
                root.display(),
                target.display()
            );
        };
        entry.insert(KEY.to_string(), Value::Bool(true));
    }
    Ok(())
}

pub fn explain_failure(error: &Error, project_dir: &Path) -> String {
    format!(
        "{error}. Headless sessions need the workspace trusted. Fix the file, or run `claude` once \
         in {} and accept the trust dialog.",
        project_dir.display()
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A writer whose first `clobbered` writes are undone at once, as by Claude Code rewriting
    /// its file from stale state.
    fn run(name: &str, clobbered: u32) -> (Result<Report>, u32, PathBuf) {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/tmp")
            .join(name);
        fs::create_dir_all(&folder).expect("folder");
        let target = folder.join(".claude.json");
        fs::write(&target, "{}").expect("write");
        let writes = Cell::new(0);
        let done = ensure_trusted_in(target.clone(), &[PathBuf::from("/work/x")], |path, data| {
            write_atomically(path, data)?;
            writes.set(writes.get() + 1);
            if writes.get() <= clobbered {
                fs::write(path, "{}").expect("clobber");
            }
            Ok(())
        });
        (done, writes.get(), target)
    }

    #[test]
    fn a_clobbered_write_is_retried_once() {
        let (done, writes, target) = run("trust-clobbered-once", 1);
        assert!(done.is_ok() && writes == 2);
        let data = read(&target, false).expect("read");
        assert!(is_trusted(&data, Path::new("/work/x")));
    }

    #[test]
    fn it_gives_up_after_one_retry() {
        let (done, writes, _) = run("trust-clobbered-always", 9);
        let error = done.err().expect("an error").to_string();
        assert!(error.contains("kept overwriting"), "{error}");
        assert_eq!(writes, 2);
    }
}
