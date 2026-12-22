//! Fast, verified self-updater for TokenRail.
//!
//! Checks GitHub Releases on demand (never polls in the background), verifies
//! SHA-256 checksums and macOS code signatures, swaps the `.app` bundle
//! atomically with rollback safety, and relaunches cleanly.

#[cfg(any(test, target_os = "macos"))]
use serde_json::Value;
#[cfg(any(test, target_os = "macos"))]
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(target_os = "macos")]
const RELEASE_API: &str = "https://api.github.com/repos/yessur3808/TokenRail/releases/latest";
#[cfg(any(test, target_os = "macos"))]
const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/yessur3808/TokenRail/releases/download/";
#[cfg(any(test, target_os = "macos"))]
const ASSET_ZIP: &str = "TokenRail-macOS.zip";
#[cfg(any(test, target_os = "macos"))]
const ASSET_SUMS: &str = "SHA256SUMS";

#[cfg(any(test, target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

#[cfg(any(test, target_os = "macos"))]
impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self(0, 0, 0))
    }

    /// Parses strict `MAJOR.MINOR.PATCH` (with optional leading `v`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
        let mut parts = s.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        let patch = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self(major, minor, patch))
    }
}

#[cfg(any(test, target_os = "macos"))]
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(any(test, target_os = "macos"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: Version,
    #[cfg(target_os = "macos")]
    pub zip_url: String,
    #[cfg(target_os = "macos")]
    pub sums_url: String,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Installing(String),
    ReadyToRelaunch(PathBuf),
    Failed(String),
}

#[cfg(any(test, target_os = "macos"))]
pub fn parse_release(json: &Value) -> Result<ReleaseInfo, String> {
    if json["draft"].as_bool() == Some(true) || json["prerelease"].as_bool() == Some(true) {
        return Err("Latest release is not a stable release".into());
    }
    let tag = json["tag_name"]
        .as_str()
        .ok_or("Missing release tag")?
        .to_string();
    let version = Version::parse(&tag).ok_or("Invalid release version tag")?;
    let assets = json["assets"].as_array().ok_or("Missing release assets")?;

    let mut zip_url = None;
    let mut sums_url = None;
    for asset in assets {
        let name = asset["name"].as_str().unwrap_or("");
        let url = asset["browser_download_url"].as_str().unwrap_or("");
        if !url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
            continue;
        }
        if name == ASSET_ZIP {
            zip_url = Some(url.to_string());
        } else if name == ASSET_SUMS {
            sums_url = Some(url.to_string());
        }
    }

    let zip_url = zip_url.ok_or("Release is missing TokenRail-macOS.zip")?;
    let sums_url = sums_url.ok_or("Release is missing SHA256SUMS")?;
    #[cfg(not(target_os = "macos"))]
    let _ = (&zip_url, &sums_url);

    Ok(ReleaseInfo {
        tag,
        version,
        #[cfg(target_os = "macos")]
        zip_url,
        #[cfg(target_os = "macos")]
        sums_url,
    })
}

#[cfg(any(test, target_os = "macos"))]
pub fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Result<String, String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(file) = parts.next() else { continue };
        let file = file.trim_start_matches('*');
        if file == asset_name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(format!("No valid SHA-256 entry found for {asset_name}"))
}

/// Walks up `.../TokenRail.app/Contents/MacOS/tokenrail` to find the enclosing `.app` bundle.
#[cfg(any(test, target_os = "macos"))]
pub fn detect_app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app = contents.parent()?;
    if app.extension()?.to_str()? != "app" {
        return None;
    }
    Some(app.to_path_buf())
}

#[cfg(target_os = "macos")]
pub fn default_install_target() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(bundle) = detect_app_bundle(&exe)
    {
        return bundle;
    }
    let system_app = PathBuf::from("/Applications/TokenRail.app");
    if system_app.exists() {
        return system_app;
    }
    if let Ok(home) = std::env::var("HOME") {
        let user_app = PathBuf::from(home).join("Applications/TokenRail.app");
        if user_app.exists() {
            return user_app;
        }
    }
    system_app
}

#[cfg(target_os = "macos")]
fn curl_path() -> &'static str {
    if Path::new("/usr/bin/curl").exists() {
        "/usr/bin/curl"
    } else {
        "curl"
    }
}

#[cfg(target_os = "macos")]
pub fn check_latest() -> Result<ReleaseInfo, String> {
    let out = Command::new(curl_path())
        .args([
            "-fsSL",
            "--connect-timeout",
            "8",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: TokenRail/{}", Version::current()),
            RELEASE_API,
        ])
        .output()
        .map_err(|e| format!("Could not run curl: {e}"))?;
    if !out.status.success() {
        return Err("Could not reach GitHub Releases".into());
    }
    let json: Value =
        serde_json::from_slice(&out.stdout).map_err(|_| "Invalid release metadata")?;
    parse_release(&json)
}

#[cfg(target_os = "macos")]
fn download_file(url: &str, dest: &Path) -> Result<(), String> {
    if !url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
        return Err("Untrusted download URL".into());
    }
    let status = Command::new(curl_path())
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "60",
            "--retry",
            "2",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|e| format!("Download failed: {e}"))?;
    if !status.success() {
        return Err("Download failed".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn sha256_file(path: &Path) -> Result<String, String> {
    let out = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .map_err(|e| format!("Checksum tool failed: {e}"))?;
    if !out.status.success() {
        return Err("Checksum calculation failed".into());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let hash = stdout
        .split_whitespace()
        .next()
        .ok_or("Empty checksum output")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Malformed checksum output".into());
    }
    Ok(hash.to_ascii_lowercase())
}

/// Downloads, verifies, and atomically installs `release` into `target_app`.
#[cfg(target_os = "macos")]
pub fn install_release(
    release: &ReleaseInfo,
    target_app: &Path,
    mut on_status: impl FnMut(&str),
) -> Result<PathBuf, String> {
    let parent = target_app
        .parent()
        .ok_or("Invalid application install path")?;
    if !parent.exists() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot access {}: {e}", parent.display()))?;
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let work = std::env::temp_dir().join(format!("tokenrail-update-{pid}-{stamp}"));
    std::fs::create_dir_all(&work).map_err(|e| format!("Temp dir error: {e}"))?;

    let result = (|| -> Result<PathBuf, String> {
        on_status(&format!("Downloading {}…", release.tag));
        let zip_path = work.join(ASSET_ZIP);
        let sums_path = work.join(ASSET_SUMS);

        // Download archive and checksums concurrently for faster updates.
        let zip_url = release.zip_url.clone();
        let sums_url = release.sums_url.clone();
        let (r_zip, r_sums) = std::thread::scope(|scope| {
            let h1 = scope.spawn(|| download_file(&zip_url, &zip_path));
            let h2 = scope.spawn(|| download_file(&sums_url, &sums_path));
            (
                h1.join().unwrap_or_else(|_| Err("Download panic".into())),
                h2.join()
                    .unwrap_or_else(|_| Err("Checksum download panic".into())),
            )
        });
        r_zip?;
        r_sums?;

        on_status("Verifying checksum…");
        let sums_text = std::fs::read_to_string(&sums_path)
            .map_err(|e| format!("Checksum read failed: {e}"))?;
        let expected = parse_sha256_for_asset(&sums_text, ASSET_ZIP)?;
        let actual = sha256_file(&zip_path)?;
        if actual != expected {
            return Err("Checksum mismatch — update aborted".into());
        }

        on_status("Extracting update…");
        let extract_dir = work.join("extract");
        std::fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;
        let status = Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(&zip_path)
            .arg(&extract_dir)
            .status()
            .map_err(|e| format!("Extraction failed: {e}"))?;
        if !status.success() {
            return Err("Failed to extract TokenRail-macOS.zip".into());
        }

        let extracted_app = extract_dir.join("TokenRail.app");
        if !extracted_app.join("Contents/MacOS/tokenrail").is_file() {
            return Err("Downloaded archive does not contain TokenRail.app".into());
        }

        let sig_ok = Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&extracted_app)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !sig_ok {
            return Err("App signature verification failed".into());
        }

        let _ = Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&extracted_app)
            .status();

        on_status("Installing update…");
        // Stage on the same filesystem as target_app so rename() is atomic on APFS.
        let staged_new = parent.join(format!(".TokenRail.app.new.{pid}"));
        let backup_old = parent.join(format!(".TokenRail.app.prev.{pid}"));
        let _ = std::fs::remove_dir_all(&staged_new);
        let _ = std::fs::remove_dir_all(&backup_old);

        let copy_ok = Command::new("/usr/bin/ditto")
            .arg(&extracted_app)
            .arg(&staged_new)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !copy_ok {
            let _ = std::fs::remove_dir_all(&staged_new);
            return Err(format!(
                "Cannot write to {} (move TokenRail.app to ~/Applications or run install.sh)",
                parent.display()
            ));
        }

        let had_existing = target_app.exists();
        if had_existing && let Err(e) = std::fs::rename(target_app, &backup_old) {
            let _ = std::fs::remove_dir_all(&staged_new);
            return Err(format!("Cannot replace {}: {e}", target_app.display()));
        }

        if let Err(e) = std::fs::rename(&staged_new, target_app) {
            if had_existing {
                let _ = std::fs::rename(&backup_old, target_app);
            }
            let _ = std::fs::remove_dir_all(&staged_new);
            return Err(format!("Install swap failed: {e}"));
        }

        if had_existing {
            let _ = std::fs::remove_dir_all(&backup_old);
        }
        Ok(target_app.to_path_buf())
    })();

    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Spawns a tiny detached helper that waits for this process to exit and launches the updated app.
#[cfg(target_os = "macos")]
pub fn relaunch_after_exit(app_path: &Path) -> Result<(), String> {
    let pid = std::process::id().to_string();
    Command::new("/bin/sh")
        .args([
            "-c",
            "pid=\"$1\"; app=\"$2\"; i=0; while kill -0 \"$pid\" 2>/dev/null && [ \"$i\" -lt 80 ]; do sleep 0.05; i=$((i+1)); done; /usr/bin/open -n \"$app\"",
            "_",
        ])
        .arg(pid)
        .arg(app_path)
        .spawn()
        .map_err(|e| format!("Relaunch failed: {e}"))?;
    Ok(())
}

/// CLI `tokenrail update [--force]` entry point.
#[cfg(target_os = "macos")]
pub fn run_cli_update(force: bool) -> Result<(), String> {
    let current = Version::current();
    let release = check_latest()?;
    if !force && release.version <= current {
        println!(
            "TokenRail {current} is already up to date (latest: {}).",
            release.tag
        );
        return Ok(());
    }
    let target = default_install_target();
    println!(
        "Updating TokenRail {current} -> {} ({})...",
        release.version,
        target.display()
    );
    let installed = install_release(&release, &target, |msg| println!("  {msg}"))?;
    // Gracefully stop any running sidebar process before launching the updated app.
    let _ = Command::new("/usr/bin/pkill")
        .args(["-x", "tokenrail"])
        .status();
    let _ = Command::new("/usr/bin/open")
        .args(["-n"])
        .arg(&installed)
        .status();
    println!(
        "Updated TokenRail to {} in {}",
        release.tag,
        installed.display()
    );
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn run_cli_update(force: bool) -> Result<(), String> {
    let _ = force;
    Err("Self-update installs the macOS app bundle and requires macOS.".into())
}
