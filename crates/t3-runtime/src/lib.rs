use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

const PINNED: &str = include_str!("../../../UPSTREAM_VERSION");
const DEFAULT_BASE_URL: &str = "https://github.com/pingdotgg/t3code/releases/download";
const ATTEMPTS: u32 = 4;

pub fn upstream_version() -> &'static str {
    PINNED.trim()
}

pub fn home_dir() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

pub fn t3_home() -> PathBuf {
    let raw = std::env::var("T3CODE_HOME").unwrap_or_default();
    let raw = raw.trim();
    if raw.is_empty() {
        return home_dir().join(".t3");
    }
    if raw == "~" {
        return home_dir();
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return home_dir().join(rest);
    }
    std::path::absolute(raw).unwrap_or_else(|_| PathBuf::from(raw))
}

pub fn platform_key() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("windows", "aarch64") => Some("win32-arm64"),
        ("windows", "x86_64") => Some("win32-x64"),
        _ => None,
    }
}

pub fn executable_name() -> &'static str {
    if cfg!(windows) {
        "t3.exe"
    } else {
        "t3"
    }
}

pub fn version_dir(t3_home: &Path, version: &str) -> PathBuf {
    t3_home.join("runtime").join("versions").join(version)
}

fn is_complete(dir: &Path, version: &str) -> bool {
    std::fs::read_to_string(dir.join(".install-complete"))
        .is_ok_and(|marker| marker.trim() == version)
        && dir.join(executable_name()).is_file()
}

pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

pub struct Download {
    pub version: String,
    pub received: u64,
    pub total: Option<u64>,
}

pub async fn ensure_upstream(
    t3_home: &Path,
    mut progress: impl FnMut(&Download),
) -> Result<PathBuf> {
    let version = upstream_version();
    let dir = version_dir(t3_home, version);
    if is_complete(&dir, version) {
        return Ok(dir.join(executable_name()));
    }
    let Some(key) = platform_key() else {
        return find_on_path(executable_name()).with_context(|| {
            format!(
                "the T3 Code server {version} has no release build for {}-{}; install it and put `t3` on PATH, or pass --upstream <path>",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        });
    };
    install(&dir, version, key, &mut progress)
        .await
        .with_context(|| {
            format!(
                "installing the T3 Code server {version} into {}",
                dir.display()
            )
        })?;
    Ok(dir.join(executable_name()))
}

async fn install(
    dir: &Path,
    version: &str,
    key: &str,
    progress: &mut impl FnMut(&Download),
) -> Result<()> {
    let extension = if cfg!(windows) { "zip" } else { "tar.gz" };
    let archive = format!("t3-{version}-{key}.{extension}");
    let base = std::env::var("T3CODE_RELEASE_BASE_URL")
        .ok()
        .filter(|base| !base.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
    let base = base.trim_end_matches('/');
    let client = reqwest::Client::builder()
        .user_agent(concat!("t3code-rs/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let sums = get(&client, &format!("{base}/v{version}/SHA256SUMS"))
        .await?
        .text()
        .await?;
    let expected = expected_checksum(&sums, &archive)
        .with_context(|| format!("{archive} is not listed in the release's SHA256SUMS"))?;

    let parent = dir.parent().context("runtime folder has no parent")?;
    tokio::fs::create_dir_all(parent).await?;
    let staging = PathBuf::from(format!("{}.staging-{}", dir.display(), unique()));
    tokio::fs::create_dir(&staging).await?;
    let result = async {
        let file = staging.join(&archive);
        let actual = download(
            &client,
            &format!("{base}/v{version}/{archive}"),
            &file,
            version,
            progress,
        )
        .await?;
        if actual != expected {
            bail!("checksum mismatch for {archive}");
        }
        extract(&file, &staging).await?;
        tokio::fs::remove_file(&file).await?;
        validate(&staging.join(executable_name())).await?;
        tokio::fs::write(staging.join(".install-complete"), format!("{version}\n")).await?;
        publish(&staging, dir, version)
    }
    .await;
    let _ = std::fs::remove_dir_all(&staging);
    result
}

fn expected_checksum(sums: &str, archive: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == archive && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn unique() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    format!("{}-{nanos:x}", std::process::id())
}

fn transient(status: reqwest::StatusCode) -> bool {
    status.as_u16() == 408 || status.as_u16() == 429 || status.is_server_error()
}

async fn get(client: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let mut attempt = 1;
    let response = loop {
        match client.get(url).send().await {
            Ok(response) if attempt == ATTEMPTS || !transient(response.status()) => break response,
            Ok(_) => {}
            Err(error) if attempt == ATTEMPTS => return Err(error.into()),
            Err(_) => {}
        }
        tokio::time::sleep(Duration::from_millis(500 << (attempt - 1))).await;
        attempt += 1;
    };
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("{url} does not exist");
    }
    if !response.status().is_success() {
        bail!("GET {url} returned HTTP {}", response.status().as_u16());
    }
    Ok(response)
}

async fn download(
    client: &reqwest::Client,
    url: &str,
    file: &Path,
    version: &str,
    progress: &mut impl FnMut(&Download),
) -> Result<String> {
    let mut response = get(client, url).await?;
    let total = response.content_length();
    let mut out = tokio::fs::File::create(file).await?;
    let mut hash = Sha256::new();
    let mut received = 0u64;
    progress(&Download {
        version: version.to_owned(),
        received,
        total,
    });
    while let Some(chunk) = response.chunk().await? {
        hash.update(&chunk);
        out.write_all(&chunk).await?;
        received += chunk.len() as u64;
        progress(&Download {
            version: version.to_owned(),
            received,
            total,
        });
    }
    out.flush().await?;
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

async fn extract(file: &Path, into: &Path) -> Result<()> {
    let tar = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        PathBuf::from(root).join("System32").join("tar.exe")
    } else {
        PathBuf::from("tar")
    };
    let status = tokio::process::Command::new(tar)
        .arg("-xf")
        .arg(file)
        .arg("-C")
        .arg(into)
        .arg("--strip-components=1")
        .stdin(Stdio::null())
        .status()
        .await?;
    if !status.success() {
        bail!("could not extract {}", file.display());
    }
    Ok(())
}

async fn validate(executable: &Path) -> Result<()> {
    let mut command = tokio::process::Command::new(executable);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .context("the downloaded server did not answer --version within 30 s")??;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        bail!(
            "the downloaded server does not run: {}",
            detail.trim().lines().last().unwrap_or("--version failed")
        );
    }
    Ok(())
}

fn publish(staging: &Path, dir: &Path, version: &str) -> Result<()> {
    match std::fs::rename(staging, dir) {
        Ok(()) => return Ok(()),
        Err(_) if is_complete(dir, version) => return Ok(()),
        Err(error) if !dir.exists() => return Err(error.into()),
        Err(_) => {}
    }
    let lock = PathBuf::from(format!("{}.lock", dir.display()));
    if let Err(error) = std::fs::create_dir(&lock) {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            bail!(
                "another process is installing {version}. If none is running, delete {} and try again.",
                lock.display()
            );
        }
        return Err(error.into());
    }
    let stale = PathBuf::from(format!("{}.stale", staging.display()));
    let result = (|| {
        if is_complete(dir, version) {
            return Ok(());
        }
        std::fs::rename(dir, &stale)?;
        match std::fs::rename(staging, dir) {
            Ok(()) => Ok(()),
            Err(_) if is_complete(dir, version) => Ok(()),
            Err(error) => Err(error.into()),
        }
    })();
    let _ = std::fs::remove_dir_all(&lock);
    let _ = std::fs::remove_dir_all(&stale);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_pinned_version() {
        let version = upstream_version();
        assert!(!version.is_empty());
        assert_eq!(version.split('.').count(), 3);
    }

    #[test]
    fn finds_the_archive_checksum_in_either_sha256sum_mode() {
        let hash = "a".repeat(64);
        let sums = format!(
            "{} *t3-0.1.16-win32-x64.zip\n{hash}  t3-0.1.16-linux-x64.tar.gz\n",
            "b".repeat(64)
        );
        assert_eq!(
            expected_checksum(&sums, "t3-0.1.16-linux-x64.tar.gz"),
            Some(hash)
        );
        assert_eq!(
            expected_checksum(&sums, "t3-0.1.16-win32-x64.zip"),
            Some("b".repeat(64))
        );
        assert_eq!(
            expected_checksum(&sums, "t3-0.1.16-darwin-arm64.tar.gz"),
            None
        );
    }

    #[test]
    fn installed_versions_need_the_marker_and_the_executable() {
        let dir = std::env::temp_dir().join(format!("t3-runtime-test-{}", unique()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_complete(&dir, "0.1.16"));
        std::fs::write(dir.join(".install-complete"), "0.1.16\n").unwrap();
        assert!(!is_complete(&dir, "0.1.16"));
        std::fs::write(dir.join(executable_name()), "").unwrap();
        assert!(is_complete(&dir, "0.1.16"));
        assert!(!is_complete(&dir, "0.1.17"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
