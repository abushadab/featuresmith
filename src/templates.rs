//! The templates: the copy inside the program, or a folder given with `--templates`.

use std::path::{Path, PathBuf};

use crate::fsx;

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

pub enum Templates {
    Embedded,
    Dir(PathBuf),
}

/// Resolve `.` and `..` in a template path such as `agents/lead/../../shared/flows.md`.
pub fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

impl Templates {
    /// How a template is named in an error message.
    pub fn describe(&self, name: &str) -> String {
        match self {
            Templates::Embedded => format!("templates/{name}"),
            Templates::Dir(root) => root.join(name).display().to_string(),
        }
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        match self {
            Templates::Embedded => EMBEDDED
                .iter()
                .find(|(path, _)| *path == name)
                .map(|(_, data)| data.to_vec()),
            Templates::Dir(root) => std::fs::read(root.join(name)).ok(),
        }
    }

    pub fn read_text(&self, name: &str) -> Option<String> {
        match self {
            Templates::Embedded => String::from_utf8(self.read(name)?).ok(),
            Templates::Dir(root) => fsx::read_text(&root.join(name)).ok(),
        }
    }

    /// Every file below `dir`, as sorted paths relative to it.
    pub fn files(&self, dir: &str) -> Vec<String> {
        let mut files: Vec<String> = match self {
            Templates::Embedded => EMBEDDED
                .iter()
                .filter_map(|(path, _)| path.strip_prefix(dir)?.strip_prefix('/'))
                .map(str::to_string)
                .collect(),
            Templates::Dir(root) => {
                let base = root.join(dir);
                fsx::walk(&base)
                    .into_iter()
                    .filter(|path| base.join(path).is_file())
                    .filter(|path| path.components().all(|c| c.as_os_str() != "__pycache__"))
                    .map(|path| path.display().to_string())
                    .collect()
            }
        };
        files.sort_by(|a, b| Path::new(a).cmp(Path::new(b)));
        files
    }

    /// The direct subdirectories of `dir`, sorted.
    pub fn subdirs(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<String> = match self {
            Templates::Embedded => self
                .files(dir)
                .iter()
                .filter_map(|path| path.split_once('/'))
                .map(|(first, _)| first.to_string())
                .collect(),
            Templates::Dir(root) => std::fs::read_dir(root.join(dir))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
        };
        names.sort();
        names.dedup();
        names
    }

    pub fn is_dir(&self, dir: &str) -> bool {
        match self {
            Templates::Embedded => EMBEDDED.iter().any(|(path, _)| {
                path.strip_prefix(dir)
                    .is_some_and(|rest| rest.starts_with('/'))
            }),
            Templates::Dir(root) => root.join(dir).is_dir(),
        }
    }
}
