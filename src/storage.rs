use crate::model::{AccountWindow, Store};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub fn now() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) as i64 }
}

pub fn today() -> i32 {
    day_from_unix(now())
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
            // A malformed reading must not invalidate the other accounts.
            let sidecar = dir.join("account-usage.json");
            let view = fs::read(&sidecar)
                .ok()
                .and_then(|bytes| {
                    serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)
                        .ok()
                })
                .unwrap_or_default();
            let now = now();
            let modified = fs::metadata(sidecar)
                .ok()
                .map(|m| std::os::unix::fs::MetadataExt::mtime(&m));
            for m in &mut db.live {
                let entry = view.get(&m.name);
                // Only imported live rows allow both limits to be zero. Keep
                // counting new tokens even if the companion file is missing.
                m.imported = entry.is_some() || (m.daily == 0. && m.token_cap == 0);
                if let Some(value) = entry
                    && let Ok(mut q) = AccountWindow::deserialize(value)
                {
                    // Bound legacy windows without a fetch time by the file age.
                    if q.fetched_at == 0 {
                        q.fetched_at = modified.unwrap_or_default();
                    }
                    q.weekly = q.weekly.filter(|w| (0.0..=1.0).contains(w));
                    m.account = q.fresh(now).then_some(q);
                    m.last_account = q.retain_as_history(now).then_some(q);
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
    let grouped = data.settings.group_quotas;
    change(&mut data)?;
    if grouped != data.settings.group_quotas {
        data.limit_rail();
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Model, usage::Usage};

    #[test]
    fn native_activity_round_trips_and_day_only_backfills_stay_historical() {
        let dir = std::env::temp_dir().join(format!("tokenrail-activity-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut legacy = serde_json::to_value(Model::new("model".into())).unwrap();
        legacy.as_object_mut().unwrap().remove("last_activity");
        let delta = Usage {
            input: 1,
            ..Usage::default()
        };
        let start = now();
        let day = today();
        update(&dir, |db| {
            db.live.push(serde_json::from_value(legacy).unwrap());
            db.record_on(day, day - 1, "model".into(), delta)?;
            assert_eq!(db.live[0].last_activity, 0);
            assert_eq!(db.live[0].recent_key(), (day - 1, 0));
            db.record(day, "model".into(), delta)?;
            db.record_on(day, day - 2, "model".into(), delta)?;
            db.ensure_discovered("empty".into());
            Ok(())
        })
        .unwrap();
        let db = read(&dir).unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!((start..=now()).contains(&db.live[0].last_activity));
        assert_eq!(db.live[1].last_activity, 0);
    }
}
