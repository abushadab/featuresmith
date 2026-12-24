//! `install.sh` from a local folder.

mod support;

use std::fs;
use std::process::Output;

use ring::digest::{SHA256, digest};
use support::{PROGRAM, Sandbox, finish, text, write};

fn release(sandbox: &Sandbox, content: &[u8], checked: &[u8]) {
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-musl"
    };
    let name = format!("featuresmith-{}-{system}", std::env::consts::ARCH);
    let folder = sandbox.root.join("release");
    fs::create_dir_all(&folder).expect("folder");
    fs::write(folder.join(&name), content).expect("write");
    let sum: String = digest(&SHA256, checked)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    write(
        &folder.join(format!("{name}.sha256")),
        &format!("{sum}  {name}\n"),
    );
}

fn install(sandbox: &Sandbox, path: &str) -> Output {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh");
    finish(
        sandbox
            .command("sh")
            .arg(script)
            .env("PATH", path)
            .env("TMPDIR", &sandbox.root)
            .env("FEATURESMITH_INSTALL_FROM", sandbox.root.join("release")),
        "",
    )
}

#[test]
fn it_installs_the_checked_program_and_says_when_path_lacks_the_folder() {
    let sandbox = Sandbox::new("install-good");
    let program = fs::read(PROGRAM).expect("read");
    release(&sandbox, &program, &program);
    let installed = sandbox.root.join("home/.local/bin/featuresmith");

    let done = install(&sandbox, &sandbox.path_variable());
    assert!(done.status.success(), "{}", text(&done.stderr));
    let out = text(&done.stdout);
    let first = format!(
        "Installed featuresmith {} to {}\n",
        env!("CARGO_PKG_VERSION"),
        installed.display()
    );
    assert!(out.starts_with(&first), "{out}");
    assert!(
        out.contains("is not on your PATH") && out.contains("export PATH="),
        "{out}"
    );
    assert!(fs::read(&installed).expect("read") == program);
    assert_eq!(
        fs::read_dir(installed.parent().expect("parent"))
            .expect("folder")
            .count(),
        2,
        "the program and `feat`"
    );
    let short = installed.with_file_name("feat");
    assert_eq!(
        fs::read_link(&short).expect("link").as_os_str(),
        "featuresmith"
    );

    // Started by its short name, an update replaces the program and keeps the link.
    let newer = b"#!/bin/sh\necho featuresmith 9.9.9\n";
    release(&sandbox, newer, newer);
    let chained = sandbox.root.join("chained");
    std::os::unix::fs::symlink(&short, &chained).expect("link");
    let mut update = sandbox.command(&chained);
    let update = update
        .arg("update")
        .env("FEATURESMITH_INSTALL_FROM", sandbox.root.join("release"));
    let done = finish(update, "");
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(fs::read_link(&short).is_ok(), "the link was replaced");
    assert_eq!(fs::read(&installed).expect("read"), newer);
    release(&sandbox, &program, &program);

    let with = format!(
        "{}:{}/home/.local/bin",
        sandbox.path_variable(),
        sandbox.root.display()
    );
    let again = install(&sandbox, &with);
    assert!(text(&again.stdout).ends_with("Now run `feat` in your project.\n"));
    // Another `feat` that comes first is what the user would start.
    support::executable(&sandbox.root.join("bin/feat"), "#!/bin/sh\necho other\n");
    let again = install(&sandbox, &with);
    let out = text(&again.stdout);
    assert!(
        out.ends_with("Now run `featuresmith` in your project.\n"),
        "{out}"
    );
    // No temporary folder is left behind.
    let left = fs::read_dir(&sandbox.root)
        .expect("root")
        .filter(|e| {
            e.as_ref()
                .is_ok_and(|e| e.file_name().to_string_lossy().starts_with("featuresmith."))
        })
        .count();
    assert_eq!(left, 0);
}

#[test]
fn a_feat_of_someone_else_is_left_alone() {
    let program = fs::read(PROGRAM).expect("read");
    for (name, place) in [
        ("install-feat-here", "home/.local/bin/feat"),
        ("install-feat-path", "bin/feat"),
    ] {
        let sandbox = Sandbox::new(name);
        release(&sandbox, &program, &program);
        support::executable(&sandbox.root.join(place), "#!/bin/sh\necho other\n");
        let done = install(&sandbox, &sandbox.path_variable());
        assert!(done.status.success(), "{}", text(&done.stderr));
        let out = text(&done.stdout);
        assert!(out.contains("`feat` is already taken"), "{out}");
        assert!(out.contains("run `featuresmith` in your project"), "{out}");
        let kept = fs::read_to_string(sandbox.root.join(place)).expect("feat");
        assert!(kept.contains("echo other"), "{kept}");
        assert!(sandbox.root.join("home/.local/bin/featuresmith").is_file());
    }
}

#[test]
fn a_download_that_does_not_check_out_installs_nothing() {
    let sandbox = Sandbox::new("install-bad");
    let refused = |message: &str| {
        let done = install(&sandbox, &sandbox.path_variable());
        assert_eq!(done.status.code(), Some(1));
        assert!(
            text(&done.stderr).contains(message),
            "{}",
            text(&done.stderr)
        );
        assert!(!sandbox.root.join("home/.local/bin/featuresmith").exists());
    };
    refused("cannot read");
    release(
        &sandbox,
        b"#!/bin/sh\necho featuresmith 9\n",
        b"something else",
    );
    refused("does not match");
    release(&sandbox, b"#!/bin/sh\nexit 1\n", b"#!/bin/sh\nexit 1\n");
    refused("does not run");
    assert_eq!(
        fs::read_dir(sandbox.root.join("home/.local/bin"))
            .expect("folder")
            .count(),
        0
    );
}
