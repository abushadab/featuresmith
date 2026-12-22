//! Put every file under `templates/` into the program.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).expect("templates directory");
    for entry in entries {
        let path = entry.expect("templates entry").path();
        if path.file_name().is_some_and(|name| name == "__pycache__") {
            continue;
        }
        println!("cargo::rerun-if-changed={}", path.display());
        if path.is_dir() {
            collect(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let templates = root.join("templates");
    println!("cargo::rerun-if-changed={}", templates.display());
    let mut files = Vec::new();
    collect(&templates, &mut files);
    files.sort();
    let mut code = String::from("pub static EMBEDDED: &[(&str, &[u8])] = &[\n");
    for path in files {
        let name = path.strip_prefix(&templates).expect("inside templates");
        let name = name.to_str().expect("template names are UTF-8");
        let full = path.to_str().expect("the source path is UTF-8");
        writeln!(code, "    ({name:?}, include_bytes!({full:?})),").expect("write to a string");
    }
    code.push_str("];\n");
    let target = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    std::fs::write(target.join("templates.rs"), code).expect("write the template table");
    println!(
        "cargo::rustc-env=TARGET_TRIPLE={}",
        std::env::var("TARGET").expect("set by cargo")
    );
}
