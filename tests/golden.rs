//! Replays the scripted sequences recorded from the Python version (`tests/golden/`) and compares
//! what this program answers and writes with them, byte for byte. The intended differences are
//! listed in `tests/golden/DIFFERENCES.md`; `normalize` holds the ones that need code.

mod support;

use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use chrono::{Duration, SecondsFormat, Utc};
use featuresmith::pyfmt::shell_quote;
use regex::Regex;
use serde_json::{Map, Value, json};
use support::{PROGRAM, Sandbox, Server, text};

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

struct Run {
    servers: HashMap<String, Server>,
    uuids: Vec<String>,
    log: Vec<Value>,
    trees: Vec<(String, String)>,
    /// Last, so it is removed after the servers that use it have ended, also when a test fails.
    sandbox: Sandbox,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

/// A JSON value with object keys in code point order.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let ordered: BTreeMap<&String, &Value> = map.iter().collect();
            Value::Object(
                ordered
                    .into_iter()
                    .map(|(k, v)| (k.clone(), sorted(v)))
                    .collect(),
            )
        }
        Value::Array(items) => items.iter().map(sorted).collect(),
        other => other.clone(),
    }
}

fn mode(path: &Path) -> String {
    let meta = path.symlink_metadata().expect("metadata");
    format!("0o{:o}", meta.permissions().mode() & 0o7777)
}

/// Every path below `base`, in path component order.
fn tree(base: &Path) -> Vec<PathBuf> {
    let mut paths = featuresmith::fsx::walk(base);
    paths.sort();
    paths
}

fn registry_dump(path: &Path) -> Value {
    let db = rusqlite::Connection::open(path).expect("open registry");
    let mut statement = db
        .prepare("SELECT * FROM subagent_slots ORDER BY id")
        .expect("query");
    let columns = statement.column_count();
    let rows: Vec<Value> = statement
        .query_map([], |row| {
            (0..columns)
                .map(|at| {
                    Ok(match row.get_ref(at)? {
                        rusqlite::types::ValueRef::Integer(n) => json!(n),
                        rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                        _ => Value::Null,
                    })
                })
                .collect::<rusqlite::Result<Value>>()
        })
        .expect("rows")
        .collect::<rusqlite::Result<_>>()
        .expect("rows");
    let mut statement = db
        .prepare("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
        .expect("schema");
    let schema: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("schema")
        .map(|sql| {
            sql.expect("schema")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let number: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("version");
    let journal: String = db
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .expect("journal");
    json!({"rows": rows, "schema": schema, "user_version": number, "journal": journal})
}

impl Run {
    fn expand(&self, value: &str) -> String {
        let mut value = value
            .replace("<PROJECT>", &self.sandbox.project.display().to_string())
            .replace("<ROOT>", &self.sandbox.root.display().to_string());
        for (n, uuid) in self.uuids.iter().enumerate().rev() {
            value = value.replace(&format!("<UUID{}>", n + 1), uuid);
        }
        value
    }

    fn expand_value(&self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::from(self.expand(s)),
            Value::Array(items) => items.iter().map(|v| self.expand_value(v)).collect(),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), self.expand_value(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn path(&self, step: &Value, key: &str) -> PathBuf {
        PathBuf::from(self.expand(step[key].as_str().expect("path")))
    }

    fn normalize(&mut self, text: &str) -> String {
        let root = self.sandbox.root.display().to_string();
        let mut text = text
            .replace(&shell_quote(PROGRAM), "<FEATURESMITH>")
            .replace(PROGRAM, "<FEATURESMITH>")
            .replace(&format!("{root}/sysbin/"), "/usr/bin/")
            .replace(&root, "<ROOT>");
        let uuid = regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}");
        for found in uuid.find_iter(&text) {
            let found = found.as_str().to_string();
            // IDs made of one repeated digit are written out in the scenarios.
            let digits: Vec<char> = found.chars().filter(|c| *c != '-').collect();
            let repeated = digits.iter().all(|c| *c == digits[0]);
            if !repeated && !self.uuids.contains(&found) {
                self.uuids.push(found);
            }
        }
        for (n, value) in self.uuids.iter().enumerate() {
            text = text.replace(value, &format!("<UUID{}>", n + 1));
        }
        for (pattern, replacement) in [
            (
                r"\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d+)?)?(Z|[+-]\d\d:\d\d)",
                "<TIME>",
            ),
            (
                r#"(\\?"(?:pid|pid_start_ticks|created_ns)\\?": ?)\d+"#,
                "${1}<N>",
            ),
            (r"\(pid \d+\)", "(pid <N>)"),
            (r"Process \d+ ", "Process <N> "),
        ] {
            text = regex(pattern).replace_all(&text, replacement).into_owned();
        }
        text
    }

    fn deep(&mut self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::from(self.normalize(s)),
            Value::Array(items) => items.iter().map(|v| self.deep(v)).collect(),
            Value::Object(map) => {
                let mut out = Map::new();
                for (key, item) in map {
                    let pid = ["pid", "pid_start_ticks"].contains(&key.as_str()) && item.is_i64();
                    let item = if pid { json!("<N>") } else { self.deep(item) };
                    out.insert(key.clone(), item);
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    }

    fn server(&mut self, agent: &str) -> &mut Server {
        let sandbox = &self.sandbox;
        self.servers
            .entry(agent.to_string())
            .or_insert_with(|| sandbox.server(agent))
    }

    fn fake(&self, responses: &[Value]) {
        let fake = self.sandbox.root.join("fake");
        let _ = std::fs::remove_dir_all(&fake);
        std::fs::create_dir_all(&fake).expect("fake folder");
        for (n, response) in responses.iter().enumerate() {
            let init = response
                .get("init_session_id")
                .cloned()
                .unwrap_or(json!("__SID__"));
            // ASCII only, as Python's json.dumps writes it.
            let line = |value: Value| {
                let mut out = String::new();
                for c in value.to_string().chars() {
                    if c.is_ascii() {
                        out.push(c);
                    } else {
                        for unit in c.encode_utf16(&mut [0; 2]) {
                            out += &format!("\\u{unit:04x}");
                        }
                    }
                }
                out + "\n"
            };
            let is_error = response["is_error"].as_bool().unwrap_or(false);
            let result = |text: &Value| {
                let subtype = if is_error {
                    "error_during_execution"
                } else {
                    "success"
                };
                line(
                    json!({"type": "result", "subtype": subtype, "is_error": is_error,
                            "result": text, "session_id": "__SID__"}),
                )
            };
            let mut out = line(json!({"type": "system", "subtype": "init", "session_id": init}));
            if !response["no_result"].as_bool().unwrap_or(false) {
                out += &result(response.get("result").unwrap_or(&json!("")));
                for extra in response["extra"].as_array().into_iter().flatten() {
                    out += &line(json!({"type": "system", "subtype": "task_notification"}));
                    out += &result(extra);
                }
            }
            support::write(&fake.join(format!("{n}.jsonl")), &out);
            for key in ["sleep", "exit", "stderr"] {
                if let Some(value) = response.get(key) {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_string);
                    support::write(&fake.join(format!("{n}.{key}")), &format!("{value}\n"));
                }
            }
        }
    }

    fn transcript(&self, step: &Value) {
        let mut lines = Vec::new();
        for record in step["records"].as_array().expect("records") {
            let age = record["age"].as_f64().expect("age");
            let stamp = Utc::now() - Duration::milliseconds((age * 1000.0) as i64);
            let mut message = json!({"usage": record["usage"]});
            if let Some(model) = record.get("model") {
                message["model"] = model.clone();
            }
            let stamp = stamp.to_rfc3339_opts(SecondsFormat::Micros, true);
            lines.push(
                json!({"type": "assistant", "timestamp": stamp, "message": message}).to_string(),
            );
        }
        if step["compacted"].as_bool().unwrap_or(false) {
            lines.push(json!({"type": "system", "subtype": "compact_boundary"}).to_string());
        }
        lines.push("{partial".to_string());
        let name = format!(
            "agent-{}.jsonl",
            step["transcript"].as_str().expect("agent")
        );
        let path = self
            .sandbox
            .root
            .join("claude/projects/slug/session/subagents")
            .join(name);
        support::write(&path, &(lines.join("\n") + "\n"));
    }

    fn cli(&mut self, step: &Value) {
        let written: Vec<&str> = step["cli"]
            .as_array()
            .expect("arguments")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let args: Vec<String> = written.iter().map(|a| self.expand(a)).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let stdin = self.expand(step["stdin"].as_str().unwrap_or_default());
        let done = self.sandbox.run_with(&args, &stdin);
        let (mut out, mut err) = (text(&done.stdout), text(&done.stderr));
        if written[0] == "doctor" {
            let own =
                regex(r"^\[ *(ok|warn|FAIL)\] (python|uv|uvx|featuresmith|git identity)(:|$)");
            let count = regex(r"^\d+ problem\(s\)$");
            let kept: Vec<String> = out
                .lines()
                .filter(|line| !own.is_match(line))
                .map(|line| count.replace(line, "<N> problem(s)").into_owned())
                .collect();
            out = kept.join("\n") + "\n";
        }
        if written[0].ends_with("does-not-exist") {
            err = "<usage error>\n".to_string();
        }
        let entry = json!({
            "cli": written.join(" "),
            "exit": done.status.code(),
            "stdout": self.normalize(&out),
            "stderr": self.normalize(&err),
        });
        self.log.push(entry);
    }

    fn dump(&mut self, what: &str) {
        let mut files: Vec<(String, Value)> = Vec::new();
        if what == "state" {
            let base = self.sandbox.project.join(".featuresmith/state");
            for relative in tree(&base) {
                let path = base.join(&relative);
                let name = relative.display().to_string();
                let meta = path.symlink_metadata().expect("metadata");
                if meta.is_symlink() {
                    let target = std::fs::read_link(&path).expect("link");
                    files.push((name, json!({"link": target.display().to_string()})));
                } else if meta.is_dir() {
                    files.push((format!("{name}/"), json!({})));
                } else if name.ends_with("registry.sqlite3") {
                    files.push((name, registry_dump(&path)));
                } else if !name.ends_with("registry.sqlite3-wal")
                    && !name.ends_with("registry.sqlite3-shm")
                {
                    let content = text(&std::fs::read(&path).expect("read"));
                    files.push((name, json!({"mode": mode(&path), "text": content})));
                }
            }
            let fake = self.sandbox.root.join("fake");
            let mut invocations = Map::new();
            for relative in tree(&fake) {
                let name = relative.display().to_string();
                if name.starts_with("invocation-") {
                    let content = std::fs::read_to_string(fake.join(&relative)).expect("read");
                    invocations.insert(name, Value::from(content));
                }
            }
            if !invocations.is_empty() {
                files.push(("<fake claude>".to_string(), Value::Object(invocations)));
            }
        } else {
            let claude = self.sandbox.root.join("claude");
            for relative in tree(&claude) {
                let name = relative.display().to_string();
                if name.starts_with(".claude.json") {
                    let path = claude.join(&relative);
                    let content = std::fs::read_to_string(&path).expect("read");
                    files.push((name, json!({"mode": mode(&path), "text": content})));
                }
            }
        }
        let files = Value::Object(files.into_iter().collect());
        // IDs name files, so learn them from the contents before the keys are rewritten.
        self.normalize(&files.to_string());
        let normalized = self.normalize(&sorted(&files).to_string());
        let files: Value = serde_json::from_str(&normalized).expect("normalized dump is JSON");
        self.log.push(json!({"dump": what, "files": files}));
    }

    fn dump_tree(&mut self, name: &str) {
        let base = self.sandbox.project.join(".featuresmith");
        let mut paths: Vec<String> = tree(&base)
            .into_iter()
            .filter(|p| base.join(p).is_file())
            .map(|p| p.display().to_string())
            // The version stamp is new; see DIFFERENCES.md.
            .filter(|p| !["config.yml", "agents/version.json"].contains(&p.as_str()))
            .collect();
        paths.sort();
        let mut out = String::new();
        for relative in paths {
            let content = std::fs::read_to_string(base.join(&relative)).expect("read");
            out += &format!(
                "=================== {relative}\n{}",
                self.normalize(&content)
            );
        }
        self.trees.push((name.to_string(), out));
    }

    fn step(&mut self, step: &Value) {
        let has = |key: &str| step.get(key).is_some();
        if has("write") {
            let path = self.path(step, "write");
            support::write(
                &path,
                &self.expand(step["content"].as_str().expect("content")),
            );
            if let Some(mode) = step["mode"].as_u64() {
                let permissions = std::fs::Permissions::from_mode(mode as u32);
                std::fs::set_permissions(&path, permissions).expect("chmod");
            }
        } else if has("git_init") {
            let path = self.path(step, "git_init");
            self.sandbox.git_init(&path);
        } else if has("mkdir") {
            std::fs::create_dir_all(self.path(step, "mkdir")).expect("mkdir");
        } else if has("remove") {
            std::fs::remove_file(self.path(step, "remove")).expect("remove");
        } else if has("symlink") {
            let path = self.path(step, "symlink");
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            symlink(self.path(step, "target"), path).expect("symlink");
        } else if let Some(seconds) = step["sleep"].as_f64() {
            std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
        } else if let Some(responses) = step["fake"].as_array() {
            self.fake(responses);
        } else if has("transcript") {
            self.transcript(step);
        } else if let Some(agent) = step["list_tools"].as_str() {
            let mut reply = self.server(agent).request("tools/list", json!({}));
            let mut tools = reply["tools"].take();
            for tool in tools.as_array_mut().expect("tools") {
                tool.as_object_mut().expect("tool").remove("_meta");
            }
            self.log.push(json!({"list_tools": agent, "tools": tools}));
        } else if let Some(agent) = step["call"].as_str() {
            let name = step["tool"].as_str().expect("tool").to_string();
            let arguments = self.expand_value(&step["args"]);
            let reply = self.server(agent).call(&name, arguments);
            let answer = reply["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("{reply}"));
            let mut entry = json!({
                "call": name,
                "isError": reply["isError"].as_bool().unwrap_or(false),
                "text": self.normalize(answer),
            });
            if let Some(structured) = reply.get("structuredContent") {
                entry["structured"] = self.deep(structured);
            }
            self.log.push(entry);
        } else if has("cli") {
            self.cli(step);
        } else if let Some(path) = step["exists"].as_str() {
            let exists = Path::new(&self.expand(path)).exists();
            self.log.push(json!({"exists": path, "value": exists}));
        } else if let Some(what) = step["dump"].as_str() {
            self.dump(what);
        } else if let Some(name) = step["dump_tree"].as_str() {
            self.dump_tree(name);
        } else {
            panic!("unknown step {step}");
        }
    }
}

/// Fail with the first differing place, which is what one needs to fix it.
fn assert_same(name: &str, expected: &str, actual: &str) {
    if expected == actual {
        return;
    }
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.actual"));
    std::fs::write(&out, actual).expect("write actual");
    let line = expected
        .lines()
        .zip(actual.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
    let show = |text: &str| -> String {
        let lines: Vec<&str> = text.lines().skip(line.saturating_sub(3)).take(7).collect();
        lines.join("\n").chars().take(2500).collect()
    };
    panic!(
        "{name} differs at line {} (full output in {})\n--- expected\n{}\n--- actual\n{}",
        line + 1,
        out.display(),
        show(expected),
        show(actual)
    );
}

fn replay(name: &str) {
    // The goldens were recorded under this umask; file modes are part of them.
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
    let file = golden_dir().join("scenarios").join(format!("{name}.json"));
    let scenario: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("scenario")).expect("JSON");
    let project = scenario["project"].as_str().expect("project");
    let mut run = Run {
        sandbox: Sandbox::with_project(&format!("golden-{name}"), project),
        servers: HashMap::new(),
        uuids: Vec::new(),
        log: Vec::new(),
        trees: Vec::new(),
    };
    for (index, step) in scenario["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .enumerate()
    {
        if std::env::var_os("GOLDEN_TRACE").is_some() {
            eprintln!("step {index}: {step}");
        }
        run.step(step);
    }
    run.servers.clear();
    for (tree, actual) in &run.trees {
        let path = golden_dir().join("render").join(format!("{tree}.txt"));
        let expected = std::fs::read_to_string(path).expect("golden tree");
        assert_same(tree, &expected, actual);
    }
    let actual =
        serde_json::to_string_pretty(&sorted(&Value::Array(run.log))).expect("JSON") + "\n";
    let path = golden_dir()
        .join("transcripts")
        .join(format!("{name}.json"));
    let expected = std::fs::read_to_string(path).expect("golden transcript");
    assert_same(name, &expected, &actual);
}

macro_rules! scenarios {
    ($($test:ident => $name:literal),* $(,)?) => {
        $(#[test]
        fn $test() {
            replay($name);
        })*

        /// No recorded scenario is left out of the list above.
        #[test]
        fn every_scenario_is_replayed() {
            let listed = [$($name),*];
            for entry in std::fs::read_dir(golden_dir().join("scenarios")).expect("scenarios") {
                let file = entry.expect("entry").file_name().into_string().expect("name");
                let name = file.trim_end_matches(".json");
                assert!(listed.contains(&name), "{name} is not replayed");
            }
        }
    };
}

scenarios! {
    spec => "spec",
    design => "design",
    build => "build",
    lead => "lead",
    trust => "trust",
    hook => "hook",
    cli => "cli",
    render_full_saver_preprod => "render-full-saver-preprod",
    render_full_saver_production => "render-full-saver-production",
    render_full_deep_preprod => "render-full-deep-preprod",
    render_full_deep_production => "render-full-deep-production",
    render_minimal_saver_preprod => "render-minimal-saver-preprod",
    render_minimal_saver_production => "render-minimal-saver-production",
    render_minimal_deep_preprod => "render-minimal-deep-preprod",
    render_minimal_deep_production => "render-minimal-deep-production",
    render_odd_names => "render-odd-names",
    render_missing_docs => "render-missing-docs",
    render_only_design_and_serena => "render-only-design-and-serena",
    render_only_runtime_guide => "render-only-runtime-guide",
}
