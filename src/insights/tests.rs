use super::*;
use crate::{
    model::{AccountWindow, Model, Source, WindowKind},
    usage::Usage,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    sync::atomic::{AtomicUsize, Ordering},
};

const NOW: i64 = 1_800_000_000;
const NAME: &str = "Codex · fixture";

fn account(at: i64, used: f64, reset: i64) -> State {
    let mut s = State {
        day: storage::day_from_unix(at),
        ..State::default()
    };
    s.db.settings.notifications = true;
    let mut m = Model::new(NAME.into());
    m.imported = true;
    m.token_cap = 0;
    m.account = Some(AccountWindow {
        window: WindowKind::Week,
        used,
        fetched_at: at,
        valid_until: at + 900,
        reset,
        weekly: None,
    });
    s.db.live.push(m);
    s
}

fn sample(h: &mut History, secs: i64, used: f64, reset: i64) -> (Value, Vec<String>) {
    let (rows, alerts) = rows(&account(NOW + secs, used, NOW + reset), NOW + secs, h);
    (rows[NAME]["prediction"].clone(), alerts)
}

#[test]
fn prediction_needs_recent_sustained_growth_before_reset() {
    let mut h = History::default();
    assert_eq!(sample(&mut h, 0, 0.25, 3600).0, "");
    assert_eq!(sample(&mut h, 300, 0.5, 3600).0, "");
    assert_eq!(sample(&mut h, 600, 0.75, 3600).0, "Limit in ~5m");
    let s = account(NOW + 600, 0.75, NOW + 3600);
    let (v, alerts) = rows(&s, NOW + 720, &mut h);
    assert_eq!(v[NAME]["prediction"], "Limit in ~3m");
    assert_eq!(v[NAME]["freshness"], "Updated 2m ago");
    assert_eq!(v[NAME]["reset"], "Resets in 48m");
    assert!(alerts.is_empty());
    assert_eq!(rows(&s, NOW + 920, &mut h).0[NAME]["prediction"], "");
    assert_eq!(sample(&mut h, 930, 0.6, 3600).0, "");
    assert_eq!(sample(&mut h, 1000, 0.7, 3600).0, "");
    assert_eq!(sample(&mut h, 1100, 0.8, 3600).0, "");
    assert_eq!(sample(&mut h, 3400, 0.9, 3600).0, "");

    let mut h = History::default();
    for (at, used) in [(0, 0.1), (300, 0.1), (600, 0.5), (900, 0.5), (1200, 0.51)] {
        assert_eq!(sample(&mut h, at, used, 1300).0, "");
    }
}

#[test]
fn cached_invalid_or_unlimited_never_drive_alerts_or_predictions() {
    let mut h = History::default();
    sample(&mut h, 0, 0.7, 3600);
    let mut s = account(NOW + 10, 0.99, NOW + 3600);
    let m = &mut s.db.live[0];
    m.last_account = m.account.take();
    let (v, alerts) = rows(&s, NOW + 970, &mut h);
    assert_eq!(v[NAME]["freshness"], "Cached 16m ago");
    assert_eq!(v[NAME]["prediction"], "");
    assert!(alerts.is_empty());
    for (at, used) in [(NOW + 1, 1.), (NOW, 1.5), (NOW - 86401, 1.)] {
        s = account(at, used, NOW + 3600);
        let (v, alerts) = rows(&s, NOW, &mut h);
        assert_eq!(v[NAME], json!({"prediction":"","reset":"","freshness":""}));
        assert!(alerts.is_empty());
    }
    s.db.live[0].account = None;
    s.db.live[0].last_activity = NOW - 180;
    s.db.live[0].days.insert(
        s.day,
        Usage {
            input: 9999999,
            ..Usage::default()
        },
    );
    let (v, alerts) = rows(&s, NOW, &mut h);
    assert_eq!(
        v[NAME],
        json!({"prediction":"","reset":"","freshness":"Active 3m ago"})
    );
    assert!(alerts.is_empty());
}

#[test]
fn crossings_are_opt_in_and_rearm_only_after_a_reset() {
    let mut h = History::default();
    let mut s = account(NOW, 0.7, NOW + 1000);
    s.db.settings.notifications = false;
    assert!(rows(&s, NOW, &mut h).1.is_empty());
    assert!(sample(&mut h, 60, 0.75, 1000).1.is_empty());
    assert_eq!(sample(&mut h, 120, 0.9, 1000).1.len(), 1);
    assert!(sample(&mut h, 130, 0.8, 1000).1.is_empty());
    let alerts = sample(&mut h, 180, 1., 1000).1;
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].ends_with("100%"));
    assert!(sample(&mut h, 240, 1., 1100).1.is_empty());
    let (prediction, alerts) = sample(&mut h, 1100, 0., 2500);
    assert_eq!(prediction, "");
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].ends_with("reset"));
    assert!(sample(&mut h, 1100, 0., 2500).1.is_empty());
    let alerts = sample(&mut h, 1150, 1., 2500).1;
    assert_eq!(alerts.len(), 3);
    assert!(alerts[0].ends_with("75%"));
    assert!(alerts[1].ends_with("90%"));
}

#[test]
fn shared_quota_uses_one_meter_across_display_modes() {
    let mut h = History::default();
    for (at, used, grouped) in [(0, 0.5, true), (300, 0.75, true), (600, 0.9, false)] {
        let mut s = account(NOW + at, used, NOW + 7200);
        let mut second = s.db.live[0].clone();
        second.name = "Codex · second".into();
        s.db.live.push(second);
        s.db.settings.group_quotas = grouped;
        let (v, alerts) = rows(&s, NOW + at, &mut h);
        assert!(v.get(NAME).is_some());
        assert_eq!(v.as_object().unwrap().len(), if grouped { 1 } else { 2 });
        assert_eq!(alerts.len(), usize::from(at != 0));
        if !grouped {
            assert_ne!(v[NAME]["prediction"], "");
            assert_eq!(v[NAME], v["Codex · second"]);
        }
    }
}

#[test]
fn history_counts_hidden_rows_once_and_forecasts_complete_days() {
    let mut s = State {
        day: 19782,
        ..State::default()
    };
    s.db.settings.source = Source::Manual;
    s.db.settings.usd = true;
    let mut a = Model::new("a".into());
    a.rates[0] = 2.;
    a.days.insert(
        s.day,
        Usage {
            input: 1_000_000,
            ..Usage::default()
        },
    );
    let mut b = Model::new("b".into());
    b.set_hidden(true);
    for offset in [-30, -4, -2, 0, 1] {
        b.days.insert(
            s.day + offset,
            Usage {
                cost: 4.,
                prepaid: 10,
                ..Usage::default()
            },
        );
    }
    s.db.manual = vec![a, b];
    assert_eq!(daily(&s).1, "");
    s.db.manual[1].days.insert(
        s.day - 1,
        Usage {
            cost: 4.,
            ..Usage::default()
        },
    );
    let (days, forecast) = daily(&s);
    assert_eq!(days.len(), 30);
    assert_eq!(days[0], json!({"date":"2024-01-31","tokens":0,"spent":0.}));
    assert_eq!(
        days[29],
        json!({"date":"2024-02-29","tokens":1000010,"spent":6.})
    );
    assert_eq!(forecast, "Est. $90.00 next 30 days");
}

#[test]
fn local_caps_and_budgets_follow_the_selected_meter() {
    let mut h = History::default();
    let mut s = State {
        day: storage::day_from_unix(NOW),
        ..State::default()
    };
    s.db.settings.notifications = true;
    let mut m = Model::new("local".into());
    m.token_cap = 100;
    s.db.live.push(m);
    for (input, count) in [(70, 0), (75, 1), (90, 1), (120, 1)] {
        s.db.live[0].days.insert(
            s.day,
            Usage {
                input,
                ..Usage::default()
            },
        );
        assert_eq!(rows(&s, NOW, &mut h).1.len(), count);
    }
    s.db.live[0].daily = 10.;
    assert!(rows(&s, NOW, &mut h).1.is_empty());
    s.db.live[0].days.get_mut(&s.day).unwrap().cost = 8.;
    assert!(rows(&s, NOW, &mut h).1[0].contains("Budget"));
    s.db.settings.period = Period::Week;
    let (v, alerts) = rows(&s, NOW, &mut h);
    assert!(alerts.is_empty());
    assert_eq!(v["local"]["reset"], "");
}

#[test]
fn local_prediction_stops_at_midnight_and_restarts_with_new_data() {
    let mut h = History::default();
    let mut s = State {
        day: storage::day_from_unix(NOW),
        ..State::default()
    };
    let midnight = next_midnight(NOW, s.day).unwrap();
    let mut m = Model::new("local".into());
    m.token_cap = 100;
    s.db.live.push(m);
    for (seconds_left, input, expected) in [
        (1200, 25, ""),
        (900, 50, ""),
        (600, 75, "Limit in ~5m"),
        (90, 76, ""),
        (0, 2, ""),
    ] {
        let at = midnight - seconds_left;
        s.day = storage::day_from_unix(at);
        s.db.live[0].days.entry(s.day).or_default().input = input;
        assert_eq!(rows(&s, at, &mut h).0["local"]["prediction"], expected);
    }
}

#[test]
fn concurrent_displays_commit_once_and_leave_ledger_untouched() {
    static ID: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "tokenrail-insights-{}-{}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("usage.json"), "untouched").unwrap();
    fs::write(dir.join("insights.json"), "{broken").unwrap();
    let before = account(NOW, 0.7, NOW + 3600);
    assert_eq!(report_in(&before, NOW, &dir)["alerts"], json!([]));
    let after = account(NOW + 1, 0.75, NOW + 3600);
    // A failed sidecar commit must not release an alert and cause a replay.
    fs::create_dir(dir.join("insights.tmp")).unwrap();
    assert_eq!(report_in(&after, NOW + 1, &dir)["alerts"], json!([]));
    fs::remove_dir(dir.join("insights.tmp")).unwrap();
    let count = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    report_in(&after, NOW + 1, &dir)["alerts"]
                        .as_array()
                        .unwrap()
                        .len()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .sum::<usize>()
    });
    assert_eq!(count, 1);
    let path = dir.join("insights.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("Codex"));
    assert!(!dir.join("insights.tmp").exists());
    assert_eq!(
        fs::read_to_string(dir.join("usage.json")).unwrap(),
        "untouched"
    );
    let fallback = report_in(&after, NOW + 1, &path);
    assert_eq!(fallback["alerts"], json!([]));
    assert_eq!(fallback["rows"][NAME]["freshness"], "Updated just now");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn historical_rows_report_day_precision_without_fabricating_a_fetch() {
    let mut s = account(NOW, 0.5, NOW + 3600);
    s.db.live[0].account = None;
    s.db.live[0].days.insert(
        s.day - 3,
        Usage {
            input: 40,
            ..Usage::default()
        },
    );
    let (v, alerts) = rows(&s, NOW, &mut History::default());
    assert_eq!(
        v[NAME],
        json!({"prediction":"","reset":"","freshness":"Recorded 3d ago"})
    );
    assert!(alerts.is_empty());
}
