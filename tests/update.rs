//! `featuresmith update` from a local folder instead of GitHub.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use ring::digest::{SHA256, digest};
use support::{PROGRAM, Sandbox, executable, finish, text, write};

fn asset() -> String {
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-musl"
    };
    format!("featuresmith-{}-{system}", std::env::consts::ARCH)
}

fn sum(data: &[u8]) -> String {
    let hex: String = digest(&SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}  {}\n", asset())
}

struct Installed {
    sandbox: Sandbox,
    program: PathBuf,
    release: PathBuf,
}

/// The program installed in the sandbox's `~/.local/bin`, and an empty release folder.
fn installed(name: &str) -> Installed {
    let sandbox = Sandbox::new(name);
    let program = sandbox.root.join("home/.local/bin/featuresmith");
    fs::create_dir_all(program.parent().expect("parent")).expect("folder");
    fs::copy(PROGRAM, &program).expect("copy");
    let release = sandbox.root.join("release");
    fs::create_dir_all(&release).expect("folder");
    Installed {
        sandbox,
        program,
        release,
    }
}

impl Installed {
    fn publish(&self, content: &str) {
        executable(&self.release.join(asset()), content);
        write(
            &self.release.join(format!("{}.sha256", asset())),
            &sum(content.as_bytes()),
        );
    }

    fn update(&self) -> Output {
        finish(
            self.sandbox
                .command(&self.program)
                .arg("update")
                .env("FEATURESMITH_INSTALL_FROM", &self.release),
            "",
        )
    }

    /// The program is the one that was installed, and no temporary file is left beside it.
    fn untouched(&self) {
        assert!(fs::read(&self.program).expect("read") == fs::read(PROGRAM).expect("read"));
        self.alone();
    }

    fn alone(&self) {
        let folder: &Path = self.program.parent().expect("parent");
        assert_eq!(fs::read_dir(folder).expect("folder").count(), 1);
    }
}

const NEXT: &str = "#!/bin/sh\necho 'featuresmith 9.0.0'\n";

#[test]
fn a_newer_release_replaces_the_program() {
    let it = installed("update-newer");
    it.publish(NEXT);
    let done = it.update();
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert_eq!(
        text(&done.stdout),
        format!(
            "Updated {} from {} to 9.0.0.\n",
            it.program.display(),
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_eq!(fs::read_to_string(&it.program).expect("read"), NEXT);
    it.alone();
}

#[test]
fn the_same_release_changes_nothing() {
    let it = installed("update-same");
    let program = fs::read(PROGRAM).expect("read");
    fs::write(it.release.join(asset()), &program).expect("write");
    write(
        &it.release.join(format!("{}.sha256", asset())),
        &sum(&program),
    );
    let done = it.update();
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(text(&done.stdout).ends_with("is up to date.\n"));
    it.untouched();
}

#[test]
fn a_bad_download_installs_nothing() {
    let it = installed("update-bad");
    let refused = |message: &str| {
        let done = it.update();
        assert_eq!(done.status.code(), Some(1));
        assert!(
            text(&done.stderr).contains(message),
            "{}",
            text(&done.stderr)
        );
        it.untouched();
    };
    refused("No such file");
    it.publish(NEXT);
    write(
        &it.release.join(format!("{}.sha256", asset())),
        &sum(b"something else"),
    );
    refused("checksum");
    it.publish("#!/bin/sh\nexit 1\n");
    refused("does not run");
}
