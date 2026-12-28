//! Read-only ledger summaries and an independent, private history of rail meters.
use crate::{
    model::{Model, Period},
    state::State,
    storage,
};
use serde_json::{Value, json};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

mod history;
use history::{History, Reading};

#[cfg(test)]
mod tests;

/// Read the latest atomic history snapshot. CLI and unsaved settings must
/// never consume a threshold crossing or record hypothetical settings.
pub fn snapshot(s: &State, now: i64) -> Value {
    let mut history: History = std::fs::read(storage::directory().join("insights.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let (days, forecast) = daily(s);
    let (rows, _) = rows(s, now, &mut history);
    json!({"rows":rows,"days":days,"forecast":forecast})
}

pub fn report(s: &State, now: i64) -> Value {
    report_in(s, now, &storage::directory())
}

fn report_in(s: &State, now: i64, dir: &Path) -> Value {
    let (days, forecast) = daily(s);
    let (rows, alerts) = history::update(dir, now, |history| rows(s, now, history));
    json!({"rows": rows, "days": days, "forecast": forecast, "alerts": alerts})
}

// Model names can contain user-entered text. Only a numeric lookup key is stored.
fn key(id: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    hash.finish()
}

// Keep one timeline even with grouping switched off. Conflicting readings
// from the same provider must stay on separate timelines.
fn account_key(m: &Model, models: &[Model], window: &str, now: i64) -> u64 {
    let provider = m.quota_provider().filter(|provider| {
        !models.iter().any(|other| {
            other.quota_provider() == Some(*provider)
                && other
                    .account
                    .is_some_and(|q| q.label() == window && q.fresh(now))
                && !m.shares_rail(other, true)
        })
    });
    key((provider.is_some(), provider.unwrap_or(&m.name), window))
}

fn rows(s: &State, now: i64, history: &mut History) -> (Value, Vec<String>) {
    let mut rows = json!({});
    let mut alerts = Vec::new();
    let prefs = s.db.settings;
    let models = s.db.models();
    for i in s.rail_visible() {
        let m = &models[i];
        let sum = s.rail_summary(i);
        let mut label = s.rail_name(i);
        if label.is_empty() {
            label.clone_from(&m.name);
        }
        let mut reset = String::new();
        let mut freshness = String::new();
        let mut prediction = String::new();
        let fresh = sum.account.filter(|q| q.fetched_at > 0 && q.fresh(now));
        let cached = sum
            .account
            .or(m.last_account)
            .filter(|q| sum.managed && q.fetched_at > 0 && q.retain_as_history(now));
        if let Some(q) = fresh.or(cached) {
            let status = if fresh.is_some() { "Updated" } else { "Cached" };
            freshness = age(status, now, q.fetched_at);
            reset = format!("Resets in {}", duration(q.reset - now));
        } else {
            let members = models
                .iter()
                .filter(|other| !other.hidden() && m.shares_rail(other, prefs.group_quotas))
                .chain([m]);
            let latest = members
                .clone()
                .map(|other| other.last_activity)
                .filter(|&t| t > 0 && t <= now)
                .max();
            // Legacy imports can have day buckets but no event timestamp.
            // Never treat the time of an import as a precise provider reading.
            let day = members
                .filter_map(|model| {
                    model.days.range(..=s.day).rev().find_map(|(&day, usage)| {
                        (*usage != crate::usage::Usage::default()).then_some(day)
                    })
                })
                .max();
            if let Some(day) =
                day.filter(|&d| latest.is_none_or(|at| storage::day_from_unix(at) < d))
            {
                freshness = match s.day.saturating_sub(day) {
                    0 => "Recorded today".into(),
                    1 => "Recorded yesterday".into(),
                    n => format!("Recorded {n}d ago"),
                };
            } else if let Some(at) = latest {
                freshness = age("Active", now, at);
            }
        }
        let reading = if let Some(q) = fresh {
            Some(Reading {
                key: account_key(m, models, q.label(), now),
                at: q.fetched_at,
                until: q.reset,
                used: q.used,
                label: format!("{label} · {} quota", sum.limit_label().unwrap_or("Account")),
                account: true,
            })
        } else if !sum.managed
            && let Some(kind) = sum.limit_label()
            && let Some(until) = next_midnight(now, s.day)
        {
            // Rolling 7/30-day totals also change at midnight, but do not reset to zero.
            if prefs.period == Period::Today {
                reset = format!("Resets in {}", duration(until - now));
            }
            Some(Reading {
                key: key((
                    &m.name,
                    prefs.source as u8,
                    prefs.period as u8,
                    sum.budget.to_bits(),
                    sum.cap,
                    m.rates.map(f64::to_bits),
                )),
                at: now,
                until,
                used: sum.fraction(),
                label: format!("{label} · {kind}"),
                account: false,
            })
        } else {
            None
        };
        if let Some(r) = reading
            && r.used.is_finite()
            && r.used >= 0.
        {
            prediction = history.observe(r, now, prefs.notifications, &mut alerts);
        }
        rows[&m.name] = json!({"freshness": freshness, "reset": reset, "prediction": prediction});
    }
    (rows, alerts)
}

fn age(status: &str, now: i64, at: i64) -> String {
    if now - at < 60 {
        format!("{status} just now")
    } else {
        format!("{status} {} ago", duration(now - at))
    }
}

fn duration(seconds: i64) -> String {
    match seconds {
        ..60 => "<1m".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
        _ => format!("{}d {}h", seconds / 86400, seconds / 3600 % 24),
    }
}

fn next_midnight(now: i64, day: i32) -> Option<i64> {
    if storage::day_from_unix(now) != day {
        return None;
    }
    // Ask the local calendar so a DST transition does not shift the boundary.
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&(now as libc::time_t), &mut t).is_null() {
            return None;
        }
        t.tm_mday += 1;
        t.tm_hour = 0;
        t.tm_min = 0;
        t.tm_sec = 0;
        t.tm_isdst = -1;
        let until = libc::mktime(&mut t) as i64;
        (until > now).then_some(until)
    }
}

fn date(day: i32) -> String {
    // Day numbers already include the local offset. Decode them as UTC.
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        let seconds = (day as i64 * 86400) as libc::time_t;
        if libc::gmtime_r(&seconds, &mut t).is_null() {
            return String::new();
        }
        format!(
            "{:04}-{:02}-{:02}",
            t.tm_year + 1900,
            t.tm_mon + 1,
            t.tm_mday
        )
    }
}

fn daily(s: &State) -> (Vec<Value>, String) {
    let mut days = Vec::with_capacity(30);
    let mut total = 0.;
    let mut paid_days = 0;
    let mut span = 0;
    for day in s.day - 29..=s.day {
        let mut tokens = 0u64;
        let mut spent = 0.;
        let mut estimated = false;
        let mut unpriced = false;
        // Count each ledger entry once, including models hidden from the rail.
        for m in s.db.models() {
            let sum = m.summary(day, Period::Today);
            tokens = tokens.saturating_add(sum.tokens);
            spent += sum.spent;
            estimated |= sum.estimated;
            unpriced |= sum.unpriced;
        }
        let mut row = json!({"date": date(day), "tokens": tokens, "spent": spent});
        if estimated {
            row["estimated"] = json!(true);
        }
        if unpriced {
            row["unpriced"] = json!(true);
        }
        days.push(row);
        // Use completed days only, including idle days after the first charge.
        if day < s.day && spent > 0. {
            span = span.max(s.day - day);
            total += spent;
            paid_days += 1;
        }
    }
    let forecast = if paid_days >= 3 && total.is_finite() {
        let estimate = s.db.settings.money(total * 30. / f64::from(span));
        format!("Est. {estimate} next 30 days")
    } else {
        String::new()
    };
    (days, forecast)
}
