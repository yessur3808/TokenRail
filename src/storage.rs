use crate::model::Store;
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub fn today() -> i32 {
    // Map the local calendar day to a stable ordinal even across DST transitions.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut local = std::mem::zeroed();
        libc::localtime_r(&now, &mut local);
        (now + local.tm_gmtoff).div_euclid(86400) as i32
    }
}

/// Converts a Unix timestamp (seconds since epoch) to the local calendar day ordinal.
pub fn day_from_unix(secs: i64) -> i32 {
    unsafe {
        let t = secs as libc::time_t;
        let mut local = std::mem::zeroed();
        libc::localtime_r(&t, &mut local);
        (secs + local.tm_gmtoff).div_euclid(86400) as i32
    }
}

/// Fraction of the current local day elapsed (`0.0..=1.0`), used for daily burn-rate pace.
#[cfg(any(test, target_os = "macos"))]
pub fn day_progress() -> f64 {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut local = std::mem::zeroed();
        libc::localtime_r(&now, &mut local);
        let secs = local.tm_hour * 3600 + local.tm_min * 60 + local.tm_sec;
        (secs as f64 / 86400.0).clamp(0.0, 1.0)
    }
}
pub fn directory() -> PathBuf {
    std::env::var_os("TOKENRAIL_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = PathBuf::from(std::env::var_os("HOME").expect("Missing HOME"));
            #[cfg(target_os = "linux")]
            return std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".local/share"))
                .join("tokenrail");
            #[cfg(not(target_os = "linux"))]
            home.join("Library/Application Support/TokenRail")
        })
}

pub fn read(dir: &Path) -> Result<Store, String> {
    match fs::read(dir.join("usage.json")) {
        Ok(data) => {
            let mut db: Store =
                serde_json::from_slice(&data).map_err(|e| format!("Invalid usage file: {e}"))?;
            if let Ok(bytes) = fs::read(dir.join("account-usage.json"))
                && let Ok(view) = serde_json::from_slice::<
                    std::collections::BTreeMap<String, Option<crate::model::AccountWindow>>,
                >(&bytes)
            {
                let now = unsafe { libc::time(std::ptr::null_mut()) } as i64;
                for m in &mut db.live {
                    if let Some(q) = view.get(&m.name) {
                        m.imported = true;
                        m.account = q.filter(|w| w.fresh(now));
                    }
                }
            }
            db.limit_rail();
            Ok(db)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn update(
    dir: &Path,
    change: impl FnOnce(&mut Store) -> Result<(), String>,
) -> Result<Store, String> {
    let err = |e: std::io::Error| e.to_string();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(err)?;
    let lock = File::options()
        .mode(0o600)
        .create(true)
        .append(true)
        .open(dir.join("lock"))
        .map_err(err)?;
    lock.lock().map_err(err)?;
    let mut data = read(dir)?;
    change(&mut data)?;
    let temp = dir.join("usage.tmp");
    let mut out = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)
        .map_err(err)?;
    out.write_all(&serde_json::to_vec(&data).map_err(|e| e.to_string())?)
        .map_err(err)?;
    out.sync_all().map_err(err)?;
    fs::rename(&temp, dir.join("usage.json")).map_err(err)?;
    Ok(data)
}
