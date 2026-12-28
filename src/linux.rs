//! The GTK frontend never edits a ledger. Send it summaries, and apply changes
//! to the current model by name under the same lock as CLI and log imports.
use crate::{capture, model::*, state::State, storage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io, os::unix::process::CommandExt, process::Command};

pub fn launch() -> Result<(), String> {
    let ui = "/usr/share/tokenrail/rail.py";
    if !std::path::Path::new(ui).is_file() {
        return Err(
            "Install the TokenRail .deb for the Ubuntu desktop panel. See --help for CLI commands."
                .into(),
        );
    }
    let err = Command::new("/usr/bin/python3")
        .args(["-I", ui])
        .arg(std::env::current_exe().map_err(|e| e.to_string())?)
        .exec();
    Err(err.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Visibility {
        name: String,
        show: bool,
    },
    Edit {
        name: Option<String>,
        fields: Vec<String>,
    },
    Source(Source),
    Display(Display),
    Period(Period),
    Currency(Currency),
    Minimal(bool),
    Compact(bool),
    GroupQuotas(bool),
    Sort(RailSort),
    Notifications(bool),
    SmartOrb(bool),
    Edge(Edge),
    Position(u8),
    Dock {
        edge: Edge,
        position: u8,
    },
    Monitors(Monitors),
    MonitorId(u32),
    FocusMode(bool),
    Shortcut(bool),
    Capture(bool),
    Appearance(Appearance),
}

fn apply(s: &mut State, change: Change) -> Result<(), String> {
    let find = |name: &String| {
        s.db.models()
            .iter()
            .position(|m| m.name == *name)
            .ok_or("Model no longer available")
    };
    match change {
        Change::Visibility { name, show } => {
            let i = find(&name)?;
            if s.db.models()[i].hidden() == show {
                s.toggle_rail_visibility(i)?;
            }
        }
        Change::Edit { name, fields } => {
            let i = name.as_ref().map(find).transpose()?;
            s.apply(i, &fields)?;
        }
        Change::Display(v) => s.db.settings.display = v,
        Change::Source(v) => s.db.settings.source = v,
        Change::Period(v) => s.db.settings.period = v,
        Change::Currency(v) => s.db.settings.set_currency(v),
        Change::Minimal(v) => {
            s.db.settings.minimal = v;
            s.db.settings.compact &= v;
        }
        Change::Compact(v) => {
            s.db.settings.compact = v;
            s.db.settings.minimal |= v;
        }
        Change::GroupQuotas(v) => s.db.settings.group_quotas = v,
        Change::Sort(v) => s.db.settings.sort = v,
        Change::Notifications(v) => s.db.settings.notifications = v,
        Change::SmartOrb(v) => s.db.settings.smart_orb = v,
        Change::Edge(v) => s.db.settings.edge = v,
        Change::Position(v) => s.db.settings.position = v.min(100),
        Change::Dock { edge, position } => {
            s.db.settings.edge = edge;
            s.db.settings.position = position.min(100);
        }
        Change::Monitors(v) => s.db.settings.monitors = v,
        Change::MonitorId(v) => s.db.settings.monitor_id = v,
        Change::FocusMode(v) => s.db.settings.focus_mode = v,
        Change::Shortcut(v) => s.db.settings.shortcut = v,
        Change::Appearance(mut style) => {
            style.transparency = style.transparency.min(80);
            style.blur = style.blur.min(100);
            s.db.settings.appearance = style;
        }
        Change::Capture(v) => s.db.settings.auto_capture = v,
    }
    Ok(())
}

fn snapshot(s: &State) -> Value {
    let prefs = s.db.settings;
    let now = unsafe { libc::time(std::ptr::null_mut()) } as i64;
    let mut insights = crate::insights::report(s, now);
    let mut spent = 0.;
    if let Some(days) = insights["days"].as_array_mut() {
        for day in days {
            let amount = day["spent"].as_f64().unwrap_or_default();
            spent += amount;
            day["cost"] = json!(prefs.money(amount));
        }
    }
    let rows: Vec<_> = s
        .rail_visible()
        .map(|i| {
            let m = &s.db.models()[i];
            let (name, source) = m.display_labels();
            let group = s.rail_name(i);
            let sum = s.rail_summary(i);
            let (value, caption) = sum.rail_readout(prefs);
            let reset = sum.account.map(|q| q.reset_label());
            json!({"id":m.name, "name":name, "group":group, "source":source, "value":value,
            "insight":insights["rows"][&m.name],
            "caption":caption,"has_meter":sum.limit_label().is_some(),"managed":sum.managed,
            "fraction":sum.fraction().clamp(0.,1.), "quota":m.last_account.filter(|_| sum.managed).map_or_else(|| sum.quota_label(), |q| q.historical_label()), "reset":reset,
            "tokens":sum.headline(), "input":sum.input, "output":sum.output, "cached":sum.cached,
            "write":sum.write, "total":sum.tokens, "cost":prefs.money(sum.spent)})
        })
        .collect();
    let models: Vec<_> =
        s.db.models()
            .iter()
            .enumerate()
            .map(|(i, m)| json!({"name":m.name,"show":!m.hidden(),"fields":s.editor(Some(i))}))
            .collect();
    json!({"rows":rows,"settings":prefs,"currency":prefs.currency().code(),
        "currencies":Currency::ALL.iter().map(|c|c.code()).collect::<Vec<_>>(),
        "models":models,"new":s.editor(None),"days":insights["days"],
        "month_cost":prefs.money(spent), "forecast":insights["forecast"],"alerts":insights["alerts"]})
}

pub fn desktop(action: Option<&str>) -> Result<(), String> {
    let dir = storage::directory();
    let db = match action {
        Some("apply") => {
            let change: Change =
                serde_json::from_reader(io::stdin().lock()).map_err(|e| e.to_string())?;
            storage::update(&dir, |store| {
                let mut state = State::load(std::mem::take(store), storage::today());
                apply(&mut state, change)?;
                *store = state.db;
                Ok(())
            })?
        }
        Some("refresh") => {
            let prefs = storage::read(&dir)?.settings;
            if prefs.auto_capture && prefs.source == Source::Live {
                capture::sync_default(&dir)?;
            }
            storage::read(&dir)?
        }
        None => storage::read(&dir)?,
        _ => return Err("Unknown desktop action".into()),
    };
    println!("{}", snapshot(&State::load(db, storage::today())));
    Ok(())
}
