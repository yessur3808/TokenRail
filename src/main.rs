#[cfg(any(test, target_os = "macos"))]
mod anim;
mod capture;
#[cfg(target_os = "macos")]
mod mac;
mod model;
#[cfg(any(test, target_os = "macos"))]
mod state;
mod storage;
#[cfg(test)]
mod tests;
mod update;
mod usage;

use std::io::{self, Read, Write};
use storage::{directory, today};

fn main() {
    if let Err(e) = run() {
        eprintln!("TokenRail: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    match command.as_deref() {
        None | Some("-psn_0_0") => {
            #[cfg(target_os = "macos")]
            mac::launch();
            #[cfg(not(target_os = "macos"))]
            return Err("The sidebar requires macOS. Try --help for feed commands.".into());
        }
        Some("record" | "tap" | "devin") => {
            let devin = command.as_deref() == Some("devin");
            let alias = args.next();
            let budget = if devin { args.next() } else { None };
            if args.next().is_some() {
                return Err("Quote the model name".into());
            }
            let mut bytes = Vec::new();
            const LIMIT: u64 = 16 * 1024 * 1024;
            io::stdin()
                .take(LIMIT + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 > LIMIT {
                return Err("Response exceeds 16 MiB".into());
            }
            if command.as_deref() == Some("tap") {
                io::stdout().write_all(&bytes).map_err(|e| e.to_string())?
            }
            let data = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if devin {
                let amount = |s: Option<String>| {
                    s.and_then(|v| v.parse::<f64>().ok())
                        .ok_or("Usage: tokenrail devin PRICE_PER_ACU DAILY_BUDGET")
                };
                let rate = amount(alias)?;
                let limit = amount(budget)?;
                storage::update(&directory(), |s| s.devin(today(), &data, rate, limit))?;
            } else {
                let (name, delta) = usage::parse(&data, alias.as_deref())?;
                storage::update(&directory(), |s| s.record(today(), name, delta))?;
            }
            #[cfg(target_os = "macos")]
            mac::notify();
        }
        Some("status") => {
            let db = storage::read(&directory())?;
            for m in &db.live {
                let s = m.summary(today(), db.settings.period);
                let mut extras = Vec::new();
                if let Some(hit) = s.cache_hit_rate() {
                    let pct = (hit * 100.0).round() as u64;
                    if s.cache_saved >= 0.005 {
                        extras.push(format!(
                            "{pct}% cached (saved {})",
                            db.settings.money(s.cache_saved)
                        ));
                    } else {
                        extras.push(format!("{pct}% cached"));
                    }
                }
                if s.calls > 0 {
                    extras.push(format!("{} calls", s.calls));
                }
                if let Some(tps) = s.tok_per_sec() {
                    extras.push(format!("{tps:.0} tok/s"));
                }
                if extras.is_empty() {
                    println!(
                        "{}\t{} tokens\t{} spent\t{} used",
                        m.name,
                        s.tokens,
                        db.settings.money(s.spent),
                        s.percent()
                    );
                } else {
                    println!(
                        "{}\t{} tokens\t{} spent\t{} used\t{}",
                        m.name,
                        s.tokens,
                        db.settings.money(s.spent),
                        s.percent(),
                        extras.join(" · ")
                    );
                }
            }
        }
        Some("sync") => {
            let report = capture::sync_default(&directory())?;
            if report.events > 0 {
                #[cfg(target_os = "macos")]
                mac::notify();
            }
            println!(
                "Synced {} new calls ({} tokens) across {} updated log files.",
                report.events, report.tokens, report.files_scanned
            );
        }
        Some("serve") => {
            let port = match args.next() {
                None => 4319,
                Some(p) => p
                    .parse::<u16>()
                    .map_err(|_| "Usage: tokenrail serve [PORT]")?,
            };
            if args.next().is_some() {
                return Err("Usage: tokenrail serve [PORT]".into());
            }
            capture::serve_http(port, &directory(), || {
                #[cfg(target_os = "macos")]
                mac::notify();
            })?;
        }
        Some("update") => {
            let force = match args.next().as_deref() {
                None => false,
                Some("--force" | "-f") => true,
                _ => return Err("Usage: tokenrail update [--force]".into()),
            };
            if args.next().is_some() {
                return Err("Usage: tokenrail update [--force]".into());
            }
            update::run_cli_update(force)?;
        }
        Some("--help" | "-h") => println!(
            "tokenrail                 Open the macOS sidebar\ntokenrail record [MODEL]  Read one usage response from stdin\ntokenrail tap [MODEL]     Also forward that response to stdout\ntokenrail devin RATE CAP  Import daily ACU totals from stdin\ntokenrail sync            Import new usage from local Claude Code & Codex logs\ntokenrail serve [PORT]    Run localhost HTTP collector on 127.0.0.1 (default 4319)\ntokenrail status          Show live totals, cache savings, calls, and tok/s\ntokenrail update          Download and install the latest macOS release"
        ),
        _ => return Err("Unknown command. Try --help.".into()),
    }
    Ok(())
}
