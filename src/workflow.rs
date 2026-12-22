//! What the build, spec, lead and handoff tools share: chats, locking, path rules and IDs.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::{bail, fsx, pyfmt};

pub const MAX_AUTHOR_LENGTH: usize = 100;
pub const MAX_MESSAGE_SIZE: usize = 50 * 1024;
pub const WORKFLOW_ID_PATTERN: &str = "^[a-z0-9][a-z0-9-]{1,120}$";
pub const TASK_ID_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9._-]{0,120}$";

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static WORKFLOW_ID: LazyLock<Regex> = LazyLock::new(|| pattern(WORKFLOW_ID_PATTERN));
static TASK_ID: LazyLock<Regex> = LazyLock::new(|| pattern(TASK_ID_PATTERN));
static CHAT_HEADER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\*\*(.+?)\s+-\s+(.+?)\*\*$"));
static SCOPE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?s)^(?P<description>.*?)(?:\s+Goal:\s*(?P<goal>.*?))?(?:\s+Scope:\s*(?P<scope>.*))?$",
    )
});

pub fn is_task_id(id: &str) -> bool {
    TASK_ID.is_match(id)
}

pub fn validate_task_id(id: &str) -> Result<()> {
    if !is_task_id(id) {
        bail!("task_id must match {TASK_ID_PATTERN}");
    }
    Ok(())
}

pub fn validate_author(author: &str) -> Result<()> {
    if pyfmt::strip(author).is_empty() {
        bail!("Author name cannot be empty");
    }
    if author.chars().count() > MAX_AUTHOR_LENGTH {
        bail!("Author name too long (max {MAX_AUTHOR_LENGTH} chars)");
    }
    if author.contains(['\n', '\r']) {
        bail!("Author name cannot contain newlines");
    }
    Ok(())
}

pub fn validate_message(message: &str) -> Result<()> {
    if pyfmt::strip(message).is_empty() {
        bail!("Message cannot be empty");
    }
    if message.len() > MAX_MESSAGE_SIZE {
        bail!("Message too large (max {MAX_MESSAGE_SIZE} bytes)");
    }
    Ok(())
}

/// A file that must exist and must not be a symlink. `noun` names its kind in messages.
pub fn read_required(path: &Path, noun: &str) -> Result<String> {
    if !path.exists() {
        bail!("Missing {noun} file: {}", fsx::file_name(path));
    }
    if fsx::is_symlink(path) {
        bail!(
            "{noun} file must not be a symlink: {}",
            fsx::file_name(path)
        );
    }
    fsx::read_text(path).map_err(|e| fsx::os_error(&e, path))
}

/// Append one timestamped entry. The caller holds the lock.
pub fn append_chat_unlocked(path: &Path, author: &str, message: &str, noun: &str) -> Result<()> {
    let existing = read_required(path, noun)?;
    let rendered = format!(
        "**{author} - {}**\n\n{}",
        pyfmt::now_iso(),
        pyfmt::strip(message)
    );
    let content = format!("{}\n\n---\n\n{rendered}\n", pyfmt::rstrip(&existing));
    fsx::atomic_write(path, content.as_bytes())
}

pub struct Message {
    pub index: i64,
    pub author: String,
    pub timestamp: String,
    pub content: String,
}

impl Message {
    pub fn to_json(&self) -> Value {
        json!({"index": self.index, "author": self.author, "timestamp": self.timestamp, "content": self.content})
    }
}

pub fn parse_chat(text: &str) -> Vec<Message> {
    let lines = pyfmt::splitlines(text);
    let starts: Vec<(usize, regex::Captures<'_>)> = lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| Some((at, CHAT_HEADER.captures(line)?)))
        .collect();
    let blank = |line: &&str| pyfmt::strip(line).is_empty();
    let rule = |line: &&str| pyfmt::strip(line) == "---";
    starts
        .iter()
        .enumerate()
        .map(|(offset, (at, header))| {
            let end = starts
                .get(offset + 1)
                .map_or(lines.len(), |(next, _)| *next);
            let mut body = &lines[at + 1..end];
            while body.first().is_some_and(blank) {
                body = &body[1..];
            }
            while body.first().is_some_and(rule) {
                body = &body[1..];
                while body.first().is_some_and(blank) {
                    body = &body[1..];
                }
            }
            while body.last().is_some_and(blank) {
                body = &body[..body.len() - 1];
            }
            while body.last().is_some_and(rule) {
                body = &body[..body.len() - 1];
                while body.last().is_some_and(blank) {
                    body = &body[..body.len() - 1];
                }
            }
            Message {
                index: offset as i64 + 1,
                author: pyfmt::strip(&header[1]).to_string(),
                timestamp: pyfmt::strip(&header[2]).to_string(),
                content: pyfmt::strip(&body.join("\n")).to_string(),
            }
        })
        .collect()
}

/// Which messages a `read_*` tool was asked for.
#[derive(Clone, Copy)]
pub struct Selection {
    pub count: i64,
    pub range: Option<(i64, i64)>,
}

impl Selection {
    pub fn new(count: i64, start: Option<i64>, end: Option<i64>) -> Result<Self> {
        let range = if start.is_some() || end.is_some() {
            if count != 5 {
                bail!("count cannot be mixed with start/end");
            }
            let (Some(start), Some(end)) = (start, end) else {
                bail!("start and end must be provided together");
            };
            if start < 1 {
                bail!("start must be >= 1");
            }
            if end < start {
                bail!("end must be >= start");
            }
            Some((start, end))
        } else if count < 1 {
            bail!("count must be >= 1");
        } else {
            None
        };
        Ok(Self { count, range })
    }

    pub fn pick<'a>(&self, messages: &'a [Message]) -> Vec<&'a Message> {
        match self.range {
            Some((start, end)) => messages
                .iter()
                .filter(|m| start <= m.index && m.index <= end)
                .collect(),
            None => {
                let skip = messages.len().saturating_sub(self.count as usize);
                messages.iter().skip(skip).collect()
            }
        }
    }

    /// The selection with its description, as keys to add to a tool answer.
    pub fn describe(&self, messages: &[Message]) -> Vec<(&'static str, Value)> {
        let selected = self.pick(messages);
        let (mode, start, end) = match self.range {
            Some((start, end)) => ("range", json!(start), json!(end)),
            None => (
                "recent",
                json!(selected.first().map(|m| m.index)),
                json!(selected.last().map(|m| m.index)),
            ),
        };
        vec![
            ("mode", json!(mode)),
            ("start", start),
            ("end", end),
            ("count", json!(messages.len())),
            ("returned", json!(selected.len())),
            ("messages", selected.iter().map(|m| m.to_json()).collect()),
        ]
    }
}

/// The header of a new workflow chat.
pub fn chat_header(
    id_label: &str,
    id: &str,
    title: &str,
    scope_body: &str,
    project_name: &str,
    project_root: &Path,
) -> String {
    let body = pyfmt::strip(scope_body);
    let captures = SCOPE.captures(body);
    let section = |name: &str| {
        captures
            .as_ref()
            .and_then(|c| c.name(name))
            .map_or("", |m| pyfmt::strip(m.as_str()))
    };
    let description = if captures.is_some() {
        section("description")
    } else {
        body
    };
    let optional = |label: &str, value: &str| {
        if value.is_empty() {
            String::new()
        } else {
            format!("\n\n**{label}:** {value}")
        }
    };
    format!(
        "# Chat\n\n**{id_label}:** {id}\n**Title:** {title}\n**Project:** {project_name}\n**Project root:** `{}`\n\n**Description:** {description}{}{}\n\n---\n",
        project_root.display(),
        optional("Goal", section("goal")),
        optional("Scope", section("scope")),
    )
}

/// A directory of `<id>/` workflow folders: workitems, specflows or intents.
pub struct Store {
    /// For example `Build workitem`.
    pub label: &'static str,
    pub id_label: &'static str,
    pub root: PathBuf,
}

fn contains(base: &Path, path: &Path) -> bool {
    fsx::resolve(path).starts_with(fsx::resolve(base))
}

impl Store {
    pub fn validate_id(&self, id: &str) -> Result<()> {
        if !WORKFLOW_ID.is_match(id) {
            bail!("{} must match {WORKFLOW_ID_PATTERN}", self.id_label);
        }
        Ok(())
    }

    pub fn dir(&self, id: &str) -> Result<PathBuf> {
        self.validate_id(id)?;
        let path = self.root.join(id);
        if !contains(&self.root, &path) {
            bail!("Invalid {} path", self.label);
        }
        Ok(path)
    }

    pub fn file(&self, directory: &Path, name: &str) -> Result<PathBuf> {
        let path = directory.join(name);
        if fsx::is_symlink(&path) && path.exists() {
            bail!("{} file must not be a symlink: {name}", self.label);
        }
        Ok(path)
    }

    pub fn child_dir(&self, directory: &Path, parts: &[&str]) -> Result<PathBuf> {
        let path = parts
            .iter()
            .fold(directory.to_path_buf(), |path, part| path.join(part));
        if !contains(directory, &path) {
            bail!("Invalid {} child path", self.label);
        }
        if fsx::is_symlink(&path) && path.exists() {
            bail!(
                "{} child path must not be a symlink: {}",
                self.label,
                parts.join("/")
            );
        }
        Ok(path)
    }

    pub fn require_files(&self, directory: &Path) -> Result<()> {
        if !directory.is_dir() {
            bail!(
                "{} does not exist: {}",
                self.label,
                fsx::file_name(directory)
            );
        }
        let path = self.file(directory, "chat.md")?;
        if !path.exists() {
            bail!("Missing {} file: chat.md", self.label);
        }
        if !path.is_file() {
            bail!("{} path is not a file: chat.md", self.label);
        }
        Ok(())
    }

    pub fn read(&self, path: &Path) -> Result<String> {
        read_required(path, self.label)
    }

    pub fn read_chat(&self, directory: &Path, name: &str) -> Result<Vec<Message>> {
        Ok(parse_chat(&self.read(&self.file(directory, name)?)?))
    }

    pub fn append(&self, path: &Path, author: &str, message: &str) -> Result<()> {
        append_chat_unlocked(path, author, message, self.label)
    }

    pub fn lock(&self, id: &str) -> Result<fsx::FileLock> {
        self.validate_id(id)?;
        fsx::lock(&self.root.join(".locks").join(format!("{id}.lock")))
    }

    /// Create `<root>/<id>/` atomically under the lock.
    pub fn create(&self, id: &str, files: &[(&str, String)], subdirs: &[&str]) -> Result<PathBuf> {
        let _lock = self.lock(id)?;
        fsx::create_dir_all(&self.root)?;
        let target = self.dir(id)?;
        if target.exists() {
            bail!("{} already exists: {id}", self.label);
        }
        let temp = self.root.join(format!(".{id}.tmp"));
        let remove = |dir: &Path| fs::remove_dir_all(dir).map_err(|e| fsx::os_error(&e, dir));
        if temp.exists() {
            remove(&temp)?;
        }
        fsx::create_dir_all(&temp)?;
        let filled = (|| -> Result<()> {
            for (name, text) in files {
                fsx::atomic_write(&temp.join(name), text.as_bytes())?;
            }
            for name in subdirs {
                fsx::create_dir_all(&temp.join(name))?;
            }
            fs::rename(&temp, &target).map_err(|e| fsx::os_error(&e, &target))
        })();
        if let Err(error) = filled {
            let _ = remove(&temp);
            return Err(error);
        }
        Ok(target)
    }
}

/// `(files, directories)` directly inside a new workflow folder.
pub fn listing(directory: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let entries = fs::read_dir(directory).map_err(|e| fsx::os_error(&e, directory))?;
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for entry in entries {
        let path = entry.map_err(|e| Error::new(e.to_string()))?.path();
        if path.is_dir() {
            dirs.push(fsx::file_name(&path));
        } else {
            files.push(fsx::file_name(&path));
        }
    }
    files.sort();
    dirs.sort();
    Ok((files, dirs))
}

/// A path argument: absolute stays, a relative one is read against `base`. Symlinks are not resolved.
pub fn abs_ref(value: &str, base: &Path) -> Result<PathBuf> {
    let trimmed = pyfmt::strip(value);
    let path = Path::new(trimmed.trim_matches('`'));
    if path.components().any(|c| c == Component::ParentDir) {
        bail!("path must not contain '..': {trimmed}");
    }
    Ok(fsx::normalize(&base.join(path)))
}
