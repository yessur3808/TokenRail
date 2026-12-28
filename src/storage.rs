use crate::model::{AccountWindow, AutoPrice, Store};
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

const PRICE_MAX_AGE: i64 = 7 * 86400;

#[derive(Deserialize)]
struct Catalog {
    checked: i64,
    fx_checked: i64,
    fx: std::collections::HashMap<String, f64>,
    models: std::collections::HashMap<String, serde_json::Value>,
}
#[derive(Deserialize)]
struct Quote {
    base: [Option<f64>; 4],
    adjustments: std::collections::BTreeMap<i32, f64>,
}

fn load_prices(dir: &Path, db: &mut Store, now: i64) -> Option<()> {
    let table: Catalog = serde_json::from_slice(&fs::read(dir.join("pricing.json")).ok()?).ok()?;
    let currency = db.settings.currency().code();
    let fresh = |stamp: i64| stamp <= now && stamp > now - PRICE_MAX_AGE;
    if !fresh(table.checked) || (currency != "USD" && !fresh(table.fx_checked)) {
        return None;
    }
    let fx = *table.fx.get(currency)?;
    if !(0.0..=1e6).contains(&fx) || fx == 0. || (currency == "USD" && fx != 1.) {
        return None;
    }
    for m in &mut db.live {
        let Some(value) = table.models.get(&m.name) else {
            continue;
        };
        let Ok(mut row) = Quote::deserialize(value) else {
            continue;
        };
        let rates = row.base.map(|n| n.unwrap_or_default() * fx);
        if rates[0] == 0.
            || rates[1] == 0.
            || !rates.iter().all(|v| (0.0..=1e12).contains(v))
            || row
                .adjustments
                .values()
                .any(|v| !(0.0..=1e12).contains(&(v * fx)))
        {
            continue;
        }
        for v in row.adjustments.values_mut() {
            *v *= fx;
        }
        m.auto_price = Some(AutoPrice {
            rates,
            adjustments: row.adjustments,
            checked: table.checked,
            expires: (if currency == "USD" {
                table.checked
            } else {
                table.checked.min(table.fx_checked)
            }) + PRICE_MAX_AGE,
            known: row.base.map(|v| v.is_some()),
        });
    }
    Some(())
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
            // Never add unused catalog entries to the ledger or count them in insights.
            // Keep the active rows first, followed by the other choices in name order.
            #[derive(Deserialize)]
            struct CursorCatalog {
                models: Vec<String>,
            }
            let choices = fs::read(dir.join("cursor-catalog.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<CursorCatalog>(&bytes).ok())
                .map(|catalog| catalog.models)
                // Compatibility with helpers that only write the quota file.
                .unwrap_or_else(|| view.keys().cloned().collect());
            let mut names = std::collections::BTreeSet::new();
            for name in db.live.iter().map(|m| &m.name).chain(&choices) {
                if names.len() >= 512 {
                    break;
                }
                if name.starts_with("Cursor · ") && crate::usage::valid_name(name).is_ok() {
                    names.insert(name.clone());
                }
            }
            let mut models = Vec::with_capacity(names.len());
            for name in names {
                let mut m = crate::model::Model::new(name);
                m.token_cap = 0;
                m.set_hidden(true);
                models.push(m);
            }
            models.sort_by_cached_key(|m| {
                let tracked = db.live_index(&m.name);
                (
                    tracked.unwrap_or(usize::MAX),
                    m.name != "Cursor · default",
                    !m.name.starts_with("Cursor · composer-"),
                )
            });
            db.cursor_models = models;
            for m in db.live.iter_mut().chain(&mut db.cursor_models) {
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
                    m.snapshot_quota =
                        value.get("source").and_then(|v| v.as_str()) == Some("snapshot");
                    m.account = q.fresh(now).then_some(q);
                    m.last_account = q.retain_as_history(now).then_some(q);
                }
            }
            load_prices(dir, &mut db, now);
            db.default_visibility();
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
    data.default_visibility();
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
    fn sidecar_estimates_respect_currency_age_and_explicit_charges() {
        use crate::model::{Currency, Period};
        let dir = std::env::temp_dir().join(format!("tokenrail-rates-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let name = "Codex · test";
        let day = today();
        let stamp = now();
        let path = dir.join("pricing.json");
        let mut catalog = serde_json::json!({
            "checked": stamp, "fx_checked":stamp, "fx": {"HKD": 7.8, "USD":1.0},
            "models":{ (name):{"base":[2.,10.,0.,null],"adjustments":{(day.to_string()):0.5}}}
        });
        let save = |value: &serde_json::Value| fs::write(&path, value.to_string()).unwrap();
        save(&catalog);
        update(&dir, |db| {
            db.settings.set_currency(Currency::Hkd);
            let mut m = Model::new(name.into());
            m.token_cap = 0;
            m.days.insert(
                day,
                Usage {
                    input: 1_000_000,
                    cached: 500,
                    prepaid: 123,
                    cost: 3.,
                    ..Usage::default()
                },
            );
            db.live.push(m);
            Ok(())
        })
        .unwrap();
        let mut db = read(&dir).unwrap();
        let m = &mut db.live[0];
        let s = m.summary(day, Period::Today);
        assert_eq!(s.tokens, 1_000_623);
        assert_eq!(s.spent, 22.5);
        assert!(s.estimated && !s.unpriced);
        assert!(s.money_label(db.settings).starts_with("≈HK$"));
        m.days.get_mut(&day).unwrap().write = 123;
        assert!(
            m.summary(day, Period::Today)
                .money_label(db.settings)
                .ends_with('+')
        );
        m.rates = [5., 0., 0., 0.];
        let overridden = m.summary(day, Period::Today);
        assert_eq!(overridden.spent, 8.);
        assert!(!overridden.estimated);
        update(&dir, |_| Ok(())).unwrap();
        let ledger = fs::read_to_string(dir.join("usage.json")).unwrap();
        assert!(!ledger.contains("auto_price"));
        for (field, bad) in [
            ("fx_checked", serde_json::json!(stamp - PRICE_MAX_AGE)),
            ("checked", serde_json::json!(stamp + 3600)),
            ("fx", serde_json::json!({"USD":1})),
            ("checked", serde_json::json!(stamp - PRICE_MAX_AGE)),
        ] {
            let valid = catalog[field].take();
            catalog[field] = bad;
            save(&catalog);
            let db = read(&dir).unwrap();
            assert!(db.live[0].quote().is_none());
            assert_eq!(db.live[0].summary(day, Period::Today).spent, 3.);
            catalog[field] = valid;
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cursor_catalog_is_not_usage_and_pins_only_the_chosen_model() {
        use crate::state::{Screen, State};
        let dir = std::env::temp_dir().join(format!("tokenrail-cursor-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let stamp = now();
        let current = "Cursor · default";
        let extra = "Cursor · composer-2.5";
        let q = serde_json::json!({"window":"Cursor","used":0.14,"reset":stamp+2000,
            "fetched_at":stamp,"valid_until":stamp+900,"source":"snapshot"});
        let mut catalog = serde_json::json!({(current):q,(extra):q});
        for i in 0..10 {
            catalog[format!("Cursor · gemini-{i}")] = serde_json::Value::Null;
        }
        fs::write(dir.join("account-usage.json"), catalog.to_string()).unwrap();
        update(&dir, |db| {
            db.live.push(Model::new("unrelated".into()));
            let mut m = Model::new(current.into());
            m.token_cap = 0;
            db.live.push(m);
            Ok(())
        })
        .unwrap();
        let db = read(&dir).unwrap();
        assert_eq!(db.live.len(), 2);
        assert_eq!(db.cursor_models.len(), 12);
        let mut s = State {
            db,
            day: today(),
            screen: Screen::Models,
            cursor_filter: true,
            ..State::default()
        };
        assert_eq!(s.costs_pages(), 3);
        assert_eq!(s.listed(0).1, Some(1));
        assert_eq!(s.listed(0).0.display_labels().0, "Auto");
        assert_eq!(s.listed(1).0.name, extra);
        assert_eq!(s.listed(1).1, None);
        s.toggle_listed(1).unwrap();
        assert_eq!(s.listed(1).1, Some(2));
        assert_eq!(s.rail_visible().count(), 2);
        assert!(s.db.live[2].snapshot_quota);
        assert!(s.db.live[2].days.is_empty());
        s.change_page(-1);
        assert_eq!(s.visible(), 10..12);
        update(&dir, |latest| {
            latest.record(
                today(),
                extra.into(),
                Usage {
                    input: 125,
                    ..Usage::default()
                },
            )?;
            s.save_into(latest);
            Ok(())
        })
        .unwrap();
        let after = read(&dir).unwrap();
        assert_eq!(after.live.len(), 3);
        assert_eq!(after.live[2].days[&today()].input, 125);
        assert!(!after.live[2].hidden());
        let text = fs::read_to_string(dir.join("usage.json")).unwrap();
        assert!(!text.contains("cursor_models") && !text.contains("gemini-"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cursor_choices_survive_quota_only_changes_and_offline_edits() {
        use crate::{model::MAX_RAIL, state::State};
        let dir = std::env::temp_dir().join(format!("tokenrail-offline-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let catalog = serde_json::json!({"models": [
            "Cursor · extra", "Cursor · extra", "Cursor · m0", "Other · ignored"
        ]});
        fs::write(dir.join("cursor-catalog.json"), catalog.to_string()).unwrap();
        let stamp = now();
        let mut view = serde_json::json!({"Cursor · old-choice":null});
        update(&dir, |db| {
            db.settings.group_quotas = true;
            for i in 0..11 {
                let mut m = Model::new(format!("Cursor · m{i}"));
                m.token_cap = 0;
                m.set_hidden(i == 10);
                view[&m.name] = serde_json::json!({"window":"Cursor","used":0.33,
                    "fetched_at":stamp,"reset":stamp+900,"valid_until":stamp+600});
                db.live.push(m);
            }
            Ok(())
        })
        .unwrap();
        let path = dir.join("account-usage.json");
        fs::write(&path, view.to_string()).unwrap();
        let online = State::load(read(&dir).unwrap(), today());
        assert_eq!(online.rail_name(0), "Cursor · 10 models");
        assert_eq!(online.db.cursor_models.len(), 12);
        assert_eq!(
            online.db.cursor_models.last().unwrap().name,
            "Cursor · extra"
        );

        fs::write(&path, "{}").unwrap();
        let mut draft = State::load(read(&dir).unwrap(), today());
        assert_eq!(draft.db.cursor_models.len(), 12);
        assert_eq!(draft.rail_visible().count(), MAX_RAIL);
        for i in 0..11 {
            assert_eq!(
                crate::model::rail_overflow(&draft.db.live, true, i),
                (8..10).contains(&i)
            );
            assert!(!crate::model::rail_overflow(&online.db.live, true, i));
        }
        let fields = ["0", "0", "1", "2", "3", "4"].map(String::from);
        draft.apply(Some(9), &fields).unwrap();
        draft.toggle_rail_visibility(2).unwrap();
        update(&dir, |latest| {
            draft.save_into(latest);
            Ok(())
        })
        .unwrap();
        fs::write(path, view.to_string()).unwrap();
        let recovered = State::load(read(&dir).unwrap(), today());
        assert_eq!(recovered.rail_name(0), "Cursor · 9 models");
        assert_eq!(recovered.db.live[9].rates, [1., 2., 3., 4.]);
        for (i, m) in recovered.db.live.iter().enumerate() {
            assert_eq!(m.hidden(), i == 2 || i == 10);
        }
        fs::remove_dir_all(dir).unwrap();
    }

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
