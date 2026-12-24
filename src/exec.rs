//! Find helper programs even when PATH is minimal (apps launched from the Dock or a desktop).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::fsx;

/// Where the official installer puts Claude Code, checked when PATH does not have it.
const FALLBACK_DIRS: [&str; 4] = [
    "~/.local/bin",
    "~/.cargo/bin",
    "/opt/homebrew/bin",
    "/usr/local/bin",
];

fn is_program(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// The program on PATH, as `command -v` would find it.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return is_program(Path::new(name)).then(|| PathBuf::from(name));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_program(candidate))
}

/// An absolute path for `name` when one can be found, else `name` unchanged.
pub fn resolve_executable(name: &str) -> String {
    if name.contains('/') {
        return name.to_string();
    }
    which(name)
        .or_else(|| {
            FALLBACK_DIRS
                .iter()
                .map(|dir| fsx::expand_user(dir).join(name))
                .find(|candidate| is_program(candidate))
        })
        .map_or_else(|| name.to_string(), |path| path.display().to_string())
}

/// The path of this program, which rendered files call.
pub fn current_program() -> PathBuf {
    let path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("featuresmith"));
    // Linux appends this when the file was replaced while the program runs (an update).
    let mut path = match path.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
        Some(original) => PathBuf::from(original),
        None => path,
    };
    // macOS gives the name that was typed. `feat` is a link, and an update must not replace it.
    // The system refuses to start a program behind a longer chain.
    for _ in 0..32 {
        match (std::fs::read_link(&path), path.parent()) {
            (Ok(target), Some(folder)) => path = folder.join(target),
            _ => break,
        }
    }
    path
}
