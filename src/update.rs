//! `featuresmith update`: replace this program with the latest release, checked by SHA-256.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use ring::digest::{SHA256, digest};

use crate::error::{Error, Result};
use crate::http::{self, Failure};
use crate::{bail, exec, fsx};

const RELEASES: &str = "https://github.com/abushadab/featuresmith/releases/latest/download";
/// A folder to install from instead of GitHub, as `install.sh` takes it.
const FROM_VARIABLE: &str = "FEATURESMITH_INSTALL_FROM";
const TIMEOUT: Duration = Duration::from_secs(300);
const MAX_PROGRAM_BYTES: u64 = 200 << 20;

/// The release file for this machine. Linux releases are static musl programs.
fn asset() -> Result<String> {
    let arch = std::env::consts::ARCH;
    let system = match std::env::consts::OS {
        "linux" => "unknown-linux-musl",
        "macos" => "apple-darwin",
        other => bail!("There are no Featuresmith releases for {other}."),
    };
    Ok(format!("featuresmith-{arch}-{system}"))
}

fn download(name: &str) -> Result<Vec<u8>> {
    if let Some(folder) = std::env::var_os(FROM_VARIABLE).filter(|v| !v.is_empty()) {
        let path = Path::new(&folder).join(name);
        return fs::read(&path).map_err(|e| fsx::os_error(&e, &path));
    }
    let url = format!("{RELEASES}/{name}");
    http::get(&url, &[], TIMEOUT, MAX_PROGRAM_BYTES).map_err(|failure| {
        Error::new(match failure {
            Failure::Status(code) => format!("Cannot download {url}: HTTP {code}"),
            Failure::Other(text) => format!("Cannot download {url}: {text}"),
        })
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Check `data` against a `sha256sum` line.
fn verify(data: &[u8], checksum_file: &[u8], name: &str) -> Result<()> {
    let text = String::from_utf8_lossy(checksum_file);
    let expected = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if expected.len() != 64 || hex(digest(&SHA256, data).as_ref()) != expected {
        bail!("The checksum of {name} does not match; nothing was installed.");
    }
    Ok(())
}

fn version_of(program: &Path) -> Result<String> {
    let output = Command::new(program)
        .arg("version")
        .output()
        .map_err(|e| Error::new(format!("The downloaded program does not run: {e}")))?;
    let text = String::from_utf8_lossy(&output.stdout);
    match text.split_whitespace().nth(1) {
        Some(version) if output.status.success() => Ok(version.to_string()),
        _ => bail!("The downloaded program does not run; nothing was installed."),
    }
}

pub fn run(out: &mut impl Write) -> Result<()> {
    let name = asset()?;
    let data = download(&name)?;
    verify(&data, &download(&format!("{name}.sha256"))?, &name)?;
    let current = exec::current_program();
    if fs::read(&current).is_ok_and(|bytes| bytes == data) {
        crate::wait::say(
            out,
            &format!("featuresmith {} is up to date.", crate::render::VERSION),
        );
        return Ok(());
    }
    // Closed at once: a program still open for writing cannot be started.
    let (temp, _) = fsx::temp_sibling(&current).map_err(|e| fsx::os_error(&e, &current))?;
    let installed = (|| -> Result<String> {
        let write = || -> std::io::Result<()> {
            fs::write(&temp, &data)?;
            fs::set_permissions(&temp, fs::Permissions::from_mode(0o755))
        };
        write().map_err(|e| fsx::os_error(&e, &temp))?;
        let version = version_of(&temp)?;
        fs::rename(&temp, &current).map_err(|e| fsx::os_error(&e, &current))?;
        Ok(version)
    })();
    if installed.is_err() {
        let _ = fs::remove_file(&temp);
    }
    let version = installed?;
    crate::wait::say(
        out,
        &format!(
            "Updated {} from {} to {version}.",
            current.display(),
            crate::render::VERSION
        ),
    );
    Ok(())
}
