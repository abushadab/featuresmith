//! A throwaway world for running the program: its own HOME, Claude config folder, PATH and a fake
//! `claude`. Nothing a test does can reach the real ones.

#![allow(dead_code)] // each test binary uses its own part

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use serde_json::{Value, json};

pub const PROGRAM: &str = env!("CARGO_BIN_EXE_featuresmith");

/// The system tools the program, the fake claude and install.sh may use. `npx` is left out, so
/// results do not depend on the machine having it.
const TOOLS: [&str; 23] = [
    "awk",
    "cat",
    "chmod",
    "cp",
    "cut",
    "dirname",
    "env",
    "git",
    "grep",
    "head",
    "mkdir",
    "mktemp",
    "mv",
    "ps",
    "rm",
    "sed",
    "sh",
    "sha256sum",
    "shasum",
    "sleep",
    "tr",
    "uname",
    "wc",
];

const FAKE_CLAUDE: &str = r#"#!/bin/sh
# A scripted stand-in for `claude`: turn N prints <root>/fake/N.jsonl.
root=$(cd "$(dirname "$0")/.." && pwd)
if [ "$1" = "--version" ]; then echo "9.9.9 (Claude Code)"; exit 0; fi
fake="$root/fake"
mkdir -p "$fake"
n=$(cat "$fake/counter" 2>/dev/null || echo 0)
echo $((n + 1)) > "$fake/counter"
sid=""
prev=""
for a in "$@"; do
    case "$prev" in --session-id|--resume) sid="$a" ;; esac
    prev="$a"
done
{
    for a in "$@"; do printf 'arg: %s\n' "$a" | head -c 300; echo; done
    echo "cwd: $(pwd)"
    echo "bg_ceiling: $CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS"
    echo "stdin: $(head -c 10)"
} > "$fake/invocation-$n"
[ -f "$fake/$n.sleep" ] && exec sleep "$(cat "$fake/$n.sleep")"
[ -f "$fake/$n.jsonl" ] && sed "s/__SID__/$sid/g" "$fake/$n.jsonl"
[ -f "$fake/$n.stderr" ] && cat "$fake/$n.stderr" >&2
[ -f "$fake/$n.exit" ] && exit "$(cat "$fake/$n.exit")"
exit 0
"#;

pub struct Sandbox {
    pub root: PathBuf,
    pub project: PathBuf,
}

pub fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("create folders");
    std::fs::write(path, content).expect("write file");
}

pub fn executable(path: &Path, content: &str) {
    write(path, content);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn system_tool(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/bin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.is_file())
}

impl Sandbox {
    /// A fresh world under the test build folder; `name` must be unique among all tests.
    pub fn new(name: &str) -> Self {
        Self::with_project(name, "project")
    }

    pub fn with_project(name: &str, project: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("create sandbox");
        let root = base.canonicalize().expect("sandbox path").join("r");
        let project = root.join(project);
        for dir in ["bin", "sysbin", "home", "claude", "fake"] {
            std::fs::create_dir_all(root.join(dir)).expect("create sandbox");
        }
        std::fs::create_dir_all(&project).expect("create project");
        for tool in TOOLS {
            if let Some(found) = system_tool(tool) {
                symlink(found, root.join("sysbin").join(tool)).expect("link tool");
            }
        }
        executable(&root.join("bin/claude"), FAKE_CLAUDE);
        Self { root, project }
    }

    pub fn path_variable(&self) -> String {
        format!("{0}/bin:{0}/sysbin", self.root.display())
    }

    /// `program` with a clean environment pointing into the sandbox.
    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", self.path_variable())
            .env("HOME", self.root.join("home"))
            .env("CLAUDE_CONFIG_DIR", self.root.join("claude"))
            // The sandbox lies inside this repository; git must not find it.
            .env("GIT_CEILING_DIRECTORIES", &self.root)
            .env("TZ", "UTC")
            .env("LANG", "C.UTF-8")
            .current_dir(&self.root);
        command
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.run_with(args, "")
    }

    pub fn run_with(&self, args: &[&str], stdin: &str) -> Output {
        finish(self.command(PROGRAM).args(args), stdin)
    }

    pub fn git_init(&self, path: &Path) {
        let done = self
            .command("git")
            .args(["init", "-q"])
            .arg(path)
            .status()
            .expect("git");
        assert!(done.success(), "git init failed");
    }

    /// A git project with a config of `extra` lines after the usual ones.
    pub fn configured(name: &str, extra: &str) -> Self {
        let sandbox = Self::new(name);
        sandbox.git_init(&sandbox.project);
        sandbox.write_config(extra);
        sandbox
    }

    pub fn write_config(&self, extra: &str) {
        let root = self.root.display();
        write(
            &self.project.join(".featuresmith/config.yml"),
            &format!(
                "project_name: Example\ntools:\n  playwright: false\nclaude_executable: {root}/bin/claude\nclaude_projects_root: {root}/claude/projects\n{extra}"
            ),
        );
    }

    /// Record that the user accepted this project's config on this machine, as an answer at the
    /// question does.
    pub fn approve(&self) {
        let path = self.project.join(".featuresmith/config.yml");
        let config = featuresmith::config::load(&self.project)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let record = json!({
            "project": config.project_dir.display().to_string(),
            "approved": featuresmith::guard::risks(&config),
        });
        let hash = ring::digest::digest(
            &ring::digest::SHA256,
            config.project_dir.as_os_str().as_encoded_bytes(),
        );
        let name: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        write(
            &self
                .root
                .join("home/.local/state/featuresmith/projects")
                .join(format!("{name}.json")),
            &record.to_string(),
        );
    }

    pub fn server(&self, agent: &str) -> Server {
        Server::start(self, agent)
    }
}

pub fn finish(command: &mut Command, stdin: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start program");
    // A program that exits before reading closes the pipe; that is its own business.
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes());
    child.wait_with_output().expect("wait for program")
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A running `featuresmith serve`, spoken to over stdio.
pub struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    next_id: u64,
    pub initialized: Value,
}

impl Server {
    fn start(sandbox: &Sandbox, agent: &str) -> Self {
        let mut child = sandbox
            .command(PROGRAM)
            .args(["serve", "--agent", agent, "--project"])
            .arg(&sandbox.project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start server");
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("stdout"));
        let mut server = Self {
            child,
            input,
            output,
            next_id: 0,
            initialized: Value::Null,
        };
        server.initialized = server.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "golden", "version": "1"}}),
        );
        server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        server
    }

    fn send(&mut self, message: &Value) {
        let input = self.input.as_mut().expect("server input");
        writeln!(input, "{message}").expect("write to server");
        input.flush().expect("write to server");
    }

    /// Send a request and return its `result` (or `error`).
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            let read = self.output.read_line(&mut line).expect("read from server");
            assert!(read > 0, "the server closed the connection");
            let mut reply: Value = serde_json::from_str(&line).expect("server sends JSON");
            if reply["id"] == id {
                let key = if reply.get("result").is_some() {
                    "result"
                } else {
                    "error"
                };
                return reply[key].take();
            }
        }
    }

    pub fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}

/// Kill the fake claude of a session this test started, even when an assertion fails.
pub struct Sessions<'a> {
    pub server: &'a mut Server,
    pub ids: Vec<String>,
}

impl Drop for Sessions<'_> {
    fn drop(&mut self) {
        for id in &self.ids {
            self.server.call("pause_session", json!({"session_id": id}));
        }
    }
}

/// The structured answer of a tool call.
pub fn answer(result: &Value) -> Value {
    result["structuredContent"].clone()
}

/// Poll until `done` answers true, for at most ten seconds.
pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}
