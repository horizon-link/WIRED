//! In-app updates.
//!
//! Each release publishes `latest.json` (the newest version, its notes, and a
//! download per platform with its SHA-256 checksum). WIRED only downloads over
//! HTTPS from GitHub, and only installs a file whose checksum matches, so a
//! broken or cut-off download is refused.
//!
//! - Linux: the app installed by `install.sh` lives in `~/.local/share/wired`.
//!   Updating swaps in the new binary and restarts.
//! - Windows: the setup program runs silently, then WIRED starts again.

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

pub const MANIFEST_URL: &str =
    "https://github.com/horizon-link/WIRED/releases/latest/download/latest.json";
/// Points the updater somewhere else, for testing a release locally.
pub const URL_VAR: &str = "WIRED_UPDATE_URL";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;

#[derive(Deserialize, Clone, Debug)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub assets: HashMap<String, Asset>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Asset {
    pub url: String,
    /// SHA-256 of the file, in hex.
    pub sha256: String,
}

/// What the Settings screen shows.
#[derive(Serialize, Clone, Debug)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: Option<String>,
    pub available: bool,
    pub notes: Option<String>,
    pub date: Option<String>,
    /// Whether this copy can install updates by itself.
    pub can_install: bool,
    /// Why it can't, or why checking failed.
    pub reason: Option<String>,
}

pub enum Install {
    Linux { dir: PathBuf },
    Windows { exe: PathBuf },
    Unsupported(String),
}

/// After a successful download: what to do to finish.
pub enum Finish {
    /// The new binary is in place; start it.
    Restart(PathBuf),
    /// Run this setup program silently, then start `exe` again.
    RunInstaller { setup: PathBuf, exe: PathBuf },
}

pub fn manifest_url() -> String {
    std::env::var(URL_VAR).unwrap_or_else(|_| MANIFEST_URL.to_string())
}

pub fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else {
        None
    }
}

/// Where `install.sh` puts WIRED on Linux.
pub fn linux_install_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from(".local/share"));
    data.join("wired")
}

pub fn install_kind() -> Install {
    let Ok(exe) = std::env::current_exe().and_then(|p| p.canonicalize()) else {
        return Install::Unsupported("Couldn't find where WIRED is installed.".into());
    };
    if cfg!(target_os = "linux") {
        let dir = linux_install_dir();
        let installed = dir.join("wired").canonicalize().ok();
        if installed.as_deref() == Some(exe.as_path()) {
            return Install::Linux { dir };
        }
    }
    if cfg!(target_os = "windows")
        && exe
            .parent()
            .is_some_and(|d| d.join("uninstall.exe").exists())
    {
        return Install::Windows { exe };
    }
    Install::Unsupported(
        "This copy wasn't installed from a release, so it can't update itself. Download the newest version from the Releases page."
            .into(),
    )
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (
        semver::Version::parse(latest.trim_start_matches('v')),
        semver::Version::parse(current.trim_start_matches('v')),
    ) {
        (Ok(latest), Ok(current)) => latest > current,
        _ => false,
    }
}

/// Checks `bytes` against the SHA-256 checksum listed in the release.
pub fn verify(bytes: &[u8], expected: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let actual: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual.eq_ignore_ascii_case(expected.trim()) {
        Ok(())
    } else {
        Err("The download is damaged or incomplete, so it wasn't installed. Try again.".into())
    }
}

/// Pulls the `wired` program out of a Linux release archive.
pub fn binary_from_tarball(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let entries = archive
        .entries()
        .map_err(|e| format!("The download isn't a valid archive: {e}"))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| format!("The download isn't a valid archive: {e}"))?;
        let is_binary = entry.header().entry_type().is_file()
            && entry
                .path()
                .ok()
                .and_then(|p| p.file_name().map(|n| n == "wired"))
                .unwrap_or(false);
        if is_binary {
            let mut out = Vec::new();
            entry
                .by_ref()
                .take(MAX_DOWNLOAD)
                .read_to_end(&mut out)
                .map_err(|e| format!("Couldn't read the new version: {e}"))?;
            return Ok(out);
        }
    }
    Err("The download doesn't contain WIRED.".into())
}

/// Swaps in the new program. The rename is atomic, so a crash halfway leaves
/// either the old version or the new one, never a broken file.
pub fn replace_binary(dir: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let target = dir.join("wired");
    let staging = dir.join(".wired.new");
    let fail = |e: std::io::Error| format!("Couldn't install the update: {e}");
    fs::write(&staging, bytes).map_err(fail)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).map_err(fail)?;
    }
    fs::File::open(&staging)
        .and_then(|f| f.sync_all())
        .map_err(fail)?;
    fs::rename(&staging, &target).map_err(fail)?;
    Ok(target)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("WIRED/{CURRENT}"))
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn fetch_manifest(url: &str) -> Result<Manifest, String> {
    let response = client()?.get(url).send().await.map_err(|_| {
        "Couldn't reach GitHub to check for updates. Check your connection.".to_string()
    })?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("No releases have been published yet.".into());
    }
    if !response.status().is_success() {
        return Err(format!(
            "Checking for updates failed ({}).",
            response.status()
        ));
    }
    response
        .json::<Manifest>()
        .await
        .map_err(|_| "The release information couldn't be read.".to_string())
}

async fn download(url: &str) -> Result<Vec<u8>, String> {
    let response = client()?
        .get(url)
        .send()
        .await
        .map_err(|_| "The download didn't start. Check your connection.".to_string())?
        .error_for_status()
        .map_err(|e| {
            format!(
                "The download failed ({}).",
                e.status().map(|s| s.to_string()).unwrap_or_default()
            )
        })?;
    if response.content_length().is_some_and(|n| n > MAX_DOWNLOAD) {
        return Err("The download is unexpectedly large, so it was skipped.".into());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "The download was interrupted.".to_string())?;
    Ok(bytes.to_vec())
}

pub async fn check(url: &str) -> UpdateInfo {
    let (can_install, install_reason) = match install_kind() {
        Install::Unsupported(reason) => (false, Some(reason)),
        _ => (true, None),
    };
    match fetch_manifest(url).await {
        Ok(manifest) => UpdateInfo {
            current: CURRENT.into(),
            available: is_newer(&manifest.version, CURRENT),
            latest: Some(manifest.version.trim_start_matches('v').to_string()),
            notes: manifest.notes,
            date: manifest.date,
            can_install,
            reason: install_reason,
        },
        Err(reason) => UpdateInfo {
            current: CURRENT.into(),
            latest: None,
            available: false,
            notes: None,
            date: None,
            can_install,
            reason: Some(reason),
        },
    }
}

/// Downloads, verifies and puts the new version in place.
pub async fn install(url: &str) -> Result<Finish, String> {
    let kind = install_kind();
    if let Install::Unsupported(reason) = kind {
        return Err(reason);
    }
    let manifest = fetch_manifest(url).await?;
    if !is_newer(&manifest.version, CURRENT) {
        return Err("You already have the newest version.".into());
    }
    let platform = platform().ok_or("There's no update for this kind of computer.")?;
    let asset = manifest
        .assets
        .get(platform)
        .ok_or("This release doesn't include a download for this system.")?;
    let bytes = download(&asset.url).await?;
    verify(&bytes, &asset.sha256)?;

    match kind {
        Install::Linux { dir } => {
            let binary = binary_from_tarball(&bytes)?;
            Ok(Finish::Restart(replace_binary(&dir, &binary)?))
        }
        Install::Windows { exe } => {
            let setup = std::env::temp_dir().join(format!("wired-setup-{}.exe", manifest.version));
            fs::write(&setup, &bytes).map_err(|e| format!("Couldn't save the update: {e}"))?;
            Ok(Finish::RunInstaller { setup, exe })
        }
        Install::Unsupported(reason) => Err(reason),
    }
}

/// Starts the new version once this one has exited.
pub fn launch(finish: &Finish) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Couldn't restart WIRED: {e}");
    match finish {
        Finish::Restart(path) => {
            // Wait a moment so this copy has closed before the new one opens.
            std::process::Command::new("sh")
                .arg("-c")
                .arg("sleep 3; exec \"$0\"")
                .arg(path)
                .spawn()
                .map_err(fail)?;
        }
        #[cfg(windows)]
        Finish::RunInstaller { setup, exe } => {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::process::Command::new("cmd")
                .raw_arg(format!(
                    "/C timeout /t 3 /nobreak >nul & start \"\" /wait \"{}\" /S & start \"\" \"{}\"",
                    setup.display(),
                    exe.display()
                ))
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(fail)?;
        }
        #[cfg(not(windows))]
        Finish::RunInstaller { setup, exe } => {
            return Err(format!(
                "{} is a Windows installer for {}, so it can only run on Windows.",
                setup.display(),
                exe.display()
            ));
        }
    }
    Ok(())
}

// --- settings ------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    /// Look for a new version each time WIRED starts.
    pub check_on_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            check_on_start: true,
        }
    }
}

pub fn load_settings(path: &Path) -> Settings {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(path: &Path, settings: &Settings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(
        path,
        serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &[u8] = b"hello";
    const SAMPLE_SHA: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(!is_newer("0.2.0-beta.1", "0.2.0"));
    }

    #[test]
    fn accepts_a_matching_checksum() {
        assert!(verify(SAMPLE, SAMPLE_SHA).is_ok());
        assert!(verify(SAMPLE, &SAMPLE_SHA.to_uppercase()).is_ok());
    }

    #[test]
    fn refuses_a_damaged_file() {
        assert!(verify(b"hellp", SAMPLE_SHA).is_err());
        assert!(verify(b"hell", SAMPLE_SHA).is_err());
        assert!(verify(SAMPLE, "").is_err());
    }

    fn tarball(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for (path, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, path, *data).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn finds_the_program_in_a_release_archive() {
        let archive = tarball(&[
            ("wired-linux-x86_64-0.2.0/install.sh", b"#!/bin/sh"),
            ("wired-linux-x86_64-0.2.0/wired", b"\x7fELF new version"),
        ]);
        assert_eq!(
            binary_from_tarball(&archive).unwrap(),
            b"\x7fELF new version"
        );
        let without = tarball(&[("x/install.sh", b"#!/bin/sh")]);
        assert!(binary_from_tarball(&without).is_err());
        assert!(binary_from_tarball(b"not an archive").is_err());
    }

    #[test]
    fn swaps_the_program_in_place() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("wired"), b"old").unwrap();
        let path = replace_binary(dir.path(), b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert!(!dir.path().join(".wired.new").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
    }

    #[test]
    fn reads_the_release_manifest() {
        let manifest: Manifest = serde_json::from_str(
            r#"{"version":"0.2.0","date":"2026-12-20","notes":"Faster sync.",
                "assets":{"linux-x86_64":{"url":"https://x/a.tar.gz","sha256":"abc"}}}"#,
        )
        .unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.assets["linux-x86_64"].url, "https://x/a.tar.gz");
    }

    #[test]
    fn settings_default_to_checking_on_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert!(load_settings(&path).check_on_start);
        save_settings(
            &path,
            &Settings {
                check_on_start: false,
            },
        )
        .unwrap();
        assert!(!load_settings(&path).check_on_start);
    }
}
