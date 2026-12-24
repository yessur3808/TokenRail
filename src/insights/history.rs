use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

pub(super) struct Reading {
    pub key: u64,
    pub at: i64,
    pub until: i64,
    pub used: f64,
    pub label: String,
    pub account: bool,
}

#[derive(Default, Serialize, Deserialize, PartialEq, Clone)]
pub(super) struct History(BTreeMap<u64, Meter>);

#[derive(Default, Serialize, Deserialize, PartialEq, Clone)]
struct Meter {
    until: i64,
    high: u8,
    enabled: bool,
    samples: Vec<(i64, f64)>,
}

impl History {
    pub fn observe(
        &mut self,
        r: Reading,
        now: i64,
        enabled: bool,
        alerts: &mut Vec<String>,
    ) -> String {
        let meter = self.0.entry(r.key).or_default();
        let previous = meter.samples.last().copied();
        if previous.is_some_and(|(at, _)| at > r.at) {
            return String::new();
        }
        let notify = enabled && meter.enabled && previous.is_some();
        meter.enabled = enabled;
        // A corrected future deadline invalidates the rate, but does not
        // rearm thresholds. Wait for a reading from after the prior reset.
        let reset = r.at >= meter.until;
        if reset {
            if notify && r.account && r.at.saturating_sub(meter.until) < 86400 {
                alerts.push(format!("{} reset", r.label));
            }
            meter.high = 0;
        }
        if meter.until != r.until {
            meter.until = r.until;
            meter.samples.clear();
        }
        for threshold in [75, 90, 100] {
            if r.used >= f64::from(threshold) / 100. && meter.high < threshold {
                if notify && !reset {
                    alerts.push(format!("{} reached {threshold}%", r.label));
                }
                // Record crossings even when muted. Never replay on startup or
                // after toggling notifications, or on a downward correction.
                meter.high = threshold;
            }
        }

        if let Some((at, used)) = meter.samples.last().copied() {
            if r.at - at > 1800 || r.used < used - 1e-12 {
                meter.samples.clear();
            } else if (r.used - used).abs() < 1e-12 && (!r.account || r.at == at) {
                // Re-rendering a display or polling an unchanged ledger is not a sample.
                return meter.prediction(now);
            } else if r.at == at {
                meter.samples.pop();
            }
        }
        meter.samples.retain(|(t, _)| *t >= r.at - 3600);
        if meter.samples.len() >= 240 {
            meter.samples.drain(..meter.samples.len() - 239);
        }
        meter.samples.push((r.at, r.used));
        meter.prediction(now)
    }
}

impl Meter {
    fn prediction(&self, now: i64) -> String {
        let [(start, low), .., (end, used)] = self.samples.as_slice() else {
            return String::new();
        };
        let span = end - start;
        // Require sustained activity, not just one jump surrounded by flat polls.
        let mut increases = self
            .samples
            .windows(2)
            .filter(|w| w[1].1 > w[0].1 + 1e-12)
            .map(|w| w[1].0);
        let (Some(first), Some(last)) = (increases.next(), increases.next_back()) else {
            return String::new();
        };
        if span < 300 || *used >= 1. || used <= low || last - first < 60 || now - last >= 900 {
            return String::new();
        }
        // The provider sample may already be several minutes old.
        let remaining = (1. - used) * span as f64 / (used - low) - (now - end) as f64;
        if remaining < 1. || remaining >= (self.until - now) as f64 {
            return String::new();
        }
        if remaining < 60. {
            return "Limit in <1m".into();
        }
        format!("Limit in ~{}", super::duration(remaining as i64))
    }
}

fn locked(dir: &Path) -> io::Result<(File, History)> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let lock = File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join("insights.lock"))?;
    lock.lock()?;
    let history = match fs::read(dir.join("insights.json")) {
        Ok(data) => serde_json::from_slice(&data).unwrap_or_default(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => History::default(),
        Err(e) => return Err(e),
    };
    Ok((lock, history))
}

fn save(dir: &Path, history: &History) -> io::Result<()> {
    let temp = dir.join("insights.tmp");
    // Only the lock holder can have a pending write. Discard a crash remnant.
    if temp.try_exists()? {
        fs::remove_file(&temp)?;
    }
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(&serde_json::to_vec(history)?)?;
    file.sync_all()?;
    fs::rename(temp, dir.join("insights.json"))
}

// Commit the crossing before releasing any alerts to a display. Even if storage
// is unavailable, callers can still show the ledger, countdown and freshness.
pub(super) fn update(
    dir: &Path,
    now: i64,
    render: impl FnOnce(&mut History) -> (Value, Vec<String>),
) -> (Value, Vec<String>) {
    let Ok((_lock, mut history)) = locked(dir) else {
        return (render(&mut History::default()).0, Vec::new());
    };
    let before = history.clone();
    history.0.retain(|_, meter| {
        meter
            .samples
            .last()
            .is_some_and(|&(at, _)| at >= now - 30 * 86400 && at <= now + 900)
    });
    let (rows, mut alerts) = render(&mut history);
    if before != history && save(dir, &history).is_err() {
        alerts.clear();
    }
    (rows, alerts)
}
