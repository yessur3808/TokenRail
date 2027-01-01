use crate::{
    anim::{Anim, HoverTarget, RAIL_WIDTH, SETTINGS_CANVAS_H, SETTINGS_WIDTH, resting_size},
    capture::{
        handle_http_connection, parse_iso_day, sync_extended_roots, sync_roots,
        test_resolve_watch_dirs, watched_directories,
    },
    model::*,
    state::*,
    storage,
    update::{Version, detect_app_bundle, parse_release, parse_sha256_for_asset},
    usage::{Usage, parse},
};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
};

fn sample_store(day: i32) -> Store {
    let mut db = Store::default();
    for (name, daily, input, output) in [
        ("GPT-6.3 Astra", 2.77, 24_000, 10_000),
        ("Claude Sonnet 5.5", 3.33, 74_000, 50_000),
        ("Decider v1.3", 4.99, 90_000, 50_000),
    ] {
        let mut m = Model::new(name.into());
        m.daily = daily;
        m.rates = [10., 34., 1., 12.5];
        m.days.insert(
            day,
            Usage {
                input,
                output,
                calls: 1,
                ..Usage::default()
            },
        );
        db.live.push(m);
    }
    db
}

#[test]
fn starts_empty_without_demo_data_and_migrates_legacy_demo_setting() {
    let fresh = State::load(Store::default(), 100);
    assert_eq!(fresh.db.settings.source, Source::Live);
    assert!(fresh.db.settings.auto_capture);
    assert!(fresh.db.settings.minimal);
    assert!(fresh.db.models().is_empty());

    // Legacy v0.1–v0.5 usage.json with `"source":"Demo"` and `"demo_rates"` migrates cleanly to Live.
    let legacy = r#"{"settings":{"source":"Demo","display":"Percent","period":"Today","usd":false},"demo_rates":[[10,34,1,12.5],[10,34,1,12.5],[10,34,1,12.5]],"manual":[],"live":[]}"#;
    let decoded: Store = serde_json::from_str(legacy).unwrap();
    assert_eq!(decoded.settings.source, Source::Live);
    assert!(decoded.settings.auto_capture);
    assert!(decoded.settings.minimal);
    assert!(decoded.live.is_empty());

    // Verify cost accounting on real live models
    let mut s = State::load(sample_store(100), 100);
    for (i, (pct, spent, left)) in [
        ("20.9%", "€0.58", "€2.19"),
        ("73.3%", "€2.44", "€0.89"),
        ("52.1%", "€2.60", "€2.39"),
    ]
    .into_iter()
    .enumerate()
    {
        let row = s.db.models()[i].summary(100, Period::Today);
        assert_eq!(row.percent(), pct);
        assert_eq!(s.db.settings.money(row.spent), spent);
        assert_eq!(row.left(s.db.settings), left);
    }
    let mut fields: Vec<_> = s.editor(Some(1)).into_iter().map(|(_, v)| v).collect();
    fields[2] = "4.25".into();
    s.apply(Some(1), &fields).unwrap();
    let data: Store = serde_json::from_str(&serde_json::to_string(&s.db).unwrap()).unwrap();
    assert_eq!(State::load(data, 101).db.live[1].rates[0], 4.25);
}

#[test]
fn pin_survives_hover_and_exit_until_unpinned() {
    let mut s = State::load(sample_store(80), 80);
    s.pin = Some(2);
    s.hover = Some(0);
    assert_eq!(s.open(), Some(0));
    s.hide();
    assert_eq!(s.open(), Some(2));
    s.pin = None;
    s.hide();
    assert_eq!(s.screen, Screen::Dot);
    for screen in [
        Screen::Sidebar,
        Screen::Style,
        Screen::Models,
        Screen::Costs,
        Screen::Edit(None),
    ] {
        s.screen = screen;
        s.hide();
        assert_eq!(s.screen, screen);
    }
}
#[test]
fn manual_edit_is_transactional_and_pages_wrap() {
    let mut s = State::load(Store::default(), 80);
    s.db.settings.source = Source::Manual;
    let mut fields: Vec<_> = s.editor(None).into_iter().map(|(_, v)| v).collect();
    fields[1] = "5".into();
    fields[3] = "2,5".into();
    fields[7] = "1000000".into();
    fields[9] = "1".into();
    for i in 1..=6 {
        fields[0] = format!("Local {i}");
        s.apply(None, &fields).unwrap()
    }
    assert_eq!(s.visible(), 5..6);
    assert!(s.apply(None, &fields).is_err());
    s.change_page(1);
    assert_eq!(s.visible(), 0..5);
    let summary = s.db.manual[0].summary(80, Period::Today);
    assert_eq!(summary.percent(), "70%");
    fields[1] = "NaN".into();
    assert!(s.apply(Some(0), &fields[1..]).is_err());
    assert_eq!(s.db.manual[0].daily, 5.);
}
#[test]
fn provider_counts_do_not_duplicate_cache() {
    let cases = [
        json!({"model":"gpt","usage":{"prompt_tokens":100,"completion_tokens":12,"prompt_tokens_details":{"cached_tokens":40}}}),
        json!({"response":{"model":"gpt","usage":{"input_tokens":100,"output_tokens":12,"input_tokens_details":{"cached_tokens":40}}}}),
        json!({"model":"deepseek","usage":{"prompt_tokens":100,"completion_tokens":12,"prompt_cache_hit_tokens":40}}),
        json!({"model":"kimi","usage":{"prompt_tokens":100,"completion_tokens":12,"cached_tokens":40}}),
        json!({"modelVersion":"gemini","usageMetadata":{"promptTokenCount":100,"candidatesTokenCount":8,"thoughtsTokenCount":4,"cachedContentTokenCount":40}}),
        json!({"model":"claude","usage":{"input_tokens":60,"output_tokens":12,"cache_read_input_tokens":40}}),
    ];
    for v in cases {
        let (_, u) = parse(&v, None).unwrap();
        assert_eq!((u.input, u.cached, u.output, u.tokens()), (60, 40, 12, 112));
    }
    let (_, u) = parse(
        &json!({"input_tokens":60,"cache_creation_input_tokens":26}),
        Some("Claude"),
    )
    .unwrap();
    assert_eq!(u.tokens(), 86);
}
#[test]
fn local_token_budget_and_overage() {
    let (name, u) = parse(
        &json!({"model":"llama","response":"Hello","prompt_eval_count":700,"eval_count":501}),
        None,
    )
    .unwrap();
    let mut m = Model::new(name);
    m.days.insert(101, u);
    m.token_cap = 1000;
    let sum = m.summary(101, Period::Today);
    assert_eq!(sum.percent(), "120.1%");
    assert_eq!(sum.left(Settings::default()), "0");
    assert_eq!(compact(sum.tokens), "1.2k");
}
#[test]
fn reported_cost_overrides_rates_only_for_that_event() {
    let (_, charge) = parse(&json!({"cost":2.5}), Some("Devin")).unwrap();
    let (_, paid) = parse(&json!({"cost":1.25,"input_tokens":500000}), Some("custom")).unwrap();
    let mut m = Model::new("custom".into());
    m.daily = 5.;
    m.rates = [2., 1., 0.5, 3.];
    let mut all = Usage {
        input: 1_000_000,
        output: 100_000,
        cached: 100_000,
        write: 100_000,
        ..Usage::default()
    };
    all.add(charge);
    all.add(paid);
    m.days.insert(1, all);
    let sum = m.summary(1, Period::Today);
    assert_eq!(sum.tokens, 1_800_000);
    assert!((sum.spent - 6.2).abs() < 1e-8);
    assert_eq!(sum.left(Settings::default()), "€0.00");
}
#[test]
fn rolling_windows_and_retention() {
    let mut db = Store::default();
    for day in 0..=65 {
        db.record(
            day,
            "x".into(),
            Usage {
                cost: 1.,
                ..Usage::default()
            },
        )
        .unwrap()
    }
    let m = &mut db.live[0];
    m.daily = 2.;
    assert_eq!(m.days.len(), 30);
    for p in [Period::Today, Period::Week, Period::Month] {
        let summary = m.summary(65, p);
        assert_eq!(summary.spent, p.days() as f64);
        assert_eq!(summary.percent(), "50%");
    }
    assert_eq!(m.summary(66, Period::Today).spent, 0.);
}
#[test]
fn settings_save_preserves_concurrent_records() {
    let mut db = Store::default();
    db.settings.source = Source::Live;
    let usage = Usage {
        input: 10,
        ..Usage::default()
    };
    db.record(1, "a".into(), usage).unwrap();
    let mut draft = State::load(db.clone(), 1);
    draft.db.live[0].daily = 20.;
    db.record(1, "a".into(), usage).unwrap();
    db.record(1, "b".into(), usage).unwrap();
    draft.save_into(&mut db);
    assert_eq!(db.live.len(), 2);
    assert_eq!(db.live[0].daily, 20.);
    assert_eq!(db.live[0].days[&1].input, 20);
}
#[test]
fn rejects_missing_or_impossible_usage() {
    for v in [
        json!({}),
        json!({"cost":-1}),
        json!({"input_tokens":2.1}),
        json!({"prompt_tokens":10,"cached_tokens":20}),
        json!({"eval_count":-1}),
    ] {
        assert!(parse(&v, Some("m")).is_err());
    }
}
#[test]
fn concurrent_writers_and_malformed_file() {
    let dir = std::env::temp_dir().join(format!("tokenrail-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                storage::update(&dir, |db| {
                    db.record(
                        1,
                        "model".into(),
                        Usage {
                            input: 2,
                            ..Usage::default()
                        },
                    )
                })
                .unwrap()
            });
        }
    });
    assert_eq!(storage::read(&dir).unwrap().live[0].days[&1].input, 16);
    std::fs::write(dir.join("usage.json"), "broken").unwrap();
    assert!(storage::update(&dir, |_| Ok(())).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.join("usage.json")).unwrap(),
        "broken"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn devin_uses_snapshots_and_excludes_old_dates() {
    let mut db = Store::default();
    let report = json!({"consumption_by_date":[{"date":20000*86400+28800,"acus":3.5},{"date":19970*86400+28800,"acus":4.0}]});
    for _ in 0..2 {
        db.devin(20000, &report, 2., 10.).unwrap()
    }
    assert_eq!(db.live[0].days.len(), 1);
    assert_eq!(db.live[0].summary(20000, Period::Today).percent(), "70%");
    assert!(db.devin(20000, &report, -1., 1.).is_err());
}

#[test]
fn shell_morphs_smoothly_and_settles_to_idle() {
    let mut s = State::load(sample_store(100), 100);
    s.db.settings.minimal = false;
    let mut a = Anim::at_dot();
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, crate::anim::HANDLE_WIDTH);

    // Dot -> Rail
    s.screen = Screen::Rail;
    a.sync(&s);
    assert!(!a.is_idle());
    assert_eq!(a.required_canvas(&s), (RAIL_WIDTH, 228.0));

    let mut mid_widths = Vec::new();
    // The slower handle spring has a subpixel tail before it goes idle.
    for step in 0..132 {
        let active = a.step(1.0 / 120.0);
        if step == 10 || step == 20 {
            mid_widths.push(a.shell_w.value);
        }
        let (_, ch) = a.required_canvas(&s);
        assert_eq!(ch as i64 % 2, 0);
        if !active {
            break;
        }
    }
    assert!(mid_widths[0] > 20.0 && mid_widths[0] < RAIL_WIDTH);
    assert!(mid_widths[1] > mid_widths[0]);
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, RAIL_WIDTH);
    assert_eq!(a.effective_rail_alpha(&s), 1.0);
    assert_eq!(a.effective_dot_alpha(), 0.0);

    // Rail -> Settings
    s.screen = Screen::Sidebar;
    a.sync(&s);
    assert!(!a.is_idle());
    assert_eq!(a.required_canvas(&s), (SETTINGS_WIDTH, SETTINGS_CANVAS_H));
    a.step(0.05);
    assert!(a.shell_w.value > RAIL_WIDTH && a.shell_w.value < SETTINGS_WIDTH - 5.0);
    // Settings content stays hidden until container expands past geometric threshold
    assert!(a.effective_settings_alpha() < 0.25);

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, SETTINGS_WIDTH);
    assert_eq!(a.effective_settings_alpha(), 1.0);

    // Settings -> Dot minimize and mid-flight interrupt back to Rail
    s.screen = Screen::Dot;
    a.sync(&s);
    for _ in 0..12 {
        a.step(1.0 / 120.0);
    }
    let mid_collapse = a.shell_w.value;
    assert!(mid_collapse < SETTINGS_WIDTH - 5.0 && mid_collapse > 25.0);

    // Interrupt collapse mid-flight back to Rail
    s.screen = Screen::Rail;
    a.sync(&s);
    for _ in 0..140 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, RAIL_WIDTH);
    assert_eq!(a.required_canvas(&s), resting_size(&s));
}

#[test]
fn hover_card_glides_between_slots_and_clears_when_closed() {
    let mut s = State::load(sample_store(100), 100);
    s.db.settings.minimal = false;
    let mut a = Anim::at_dot();
    s.screen = Screen::Rail;
    a.sync(&s);
    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }

    // Hover slot 0: aligns card to the first row and slides card open
    s.hover = Some(0);
    a.sync(&s);
    let first = a.card_slot_y.value;
    assert!(first < 0.);
    assert_eq!(a.card_curr, Some(0));
    for _ in 0..100 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.card_open.value, 1.0);

    // Move hover to slot 2: glides smoothly vertically and crossfades content
    s.hover = Some(2);
    a.sync(&s);
    assert_eq!(a.card_prev, Some(0));
    assert_eq!(a.card_curr, Some(2));
    assert_eq!(a.card_swap.value, 0.0);
    a.step(0.06);
    assert!(a.card_slot_y.value > first && a.card_slot_y.value < a.card_slot_y.target);
    assert!(a.card_swap.value > 0.0 && a.card_swap.value < 1.0);

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.card_slot_y.value, -22.0);
    assert_eq!(a.card_prev, None);

    // Unhover: smoothly retracts and clears card_curr once settled
    s.hover = None;
    a.sync(&s);
    a.step(0.05);
    assert!(a.card_open.value > 0.0 && a.card_open.value < 1.0);
    assert_eq!(a.card_curr, Some(2));

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.card_open.value, 0.0);
    assert_eq!(a.card_curr, None);
}

#[test]
fn settings_segments_and_tabs_animate_smoothly() {
    let mut s = State::load(Store::default(), 100);
    let mut a = Anim::at_dot();
    s.screen = Screen::Sidebar;
    a.sync(&s);
    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.seg_pos[2].value, 0.0);

    // Switch Period from Today (0) to Month (2)
    s.db.settings.period = Period::Month;
    a.sync(&s);
    a.step(0.06);
    assert!(a.seg_pos[2].value > 0.1 && a.seg_pos[2].value < 1.9);

    // Switch tab Rail (0) -> Costs (2) -> Style (3)
    s.screen = Screen::Costs;
    a.sync(&s);
    assert_eq!(a.settings_prev, Some(Screen::Sidebar));
    assert_eq!(a.settings_curr, Screen::Costs);
    a.step(0.06);
    assert!(a.tab_pos.value > 0.1 && a.tab_pos.value < 1.9);

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.seg_pos[2].value, 2.0);
    assert_eq!(a.tab_pos.value, 2.0);
    assert_eq!(a.settings_prev, None);

    // Style segments animate smoothly too
    s.screen = Screen::Style;
    s.db.settings.appearance.glass = false;
    s.db.settings.appearance.tint = Tint::Dark;
    s.db.settings.minimal = true;
    s.db.settings.compact = true;
    a.sync(&s);
    a.step(0.06);
    assert!(a.tab_pos.value > 2.05 && a.tab_pos.value < 2.95);
    assert!(a.seg_pos[3].value > 0.05 && a.seg_pos[3].value < 0.95);
    assert!(a.seg_pos[4].value > 0.1 && a.seg_pos[4].value < 1.9);
    assert!(a.seg_pos[5].value > 0.1 && a.seg_pos[5].value < 2.0);
    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.tab_pos.value, 3.0);
    assert_eq!(a.seg_pos[3].value, 1.0);
    assert_eq!(a.seg_pos[4].value, 2.0);
    assert_eq!(a.seg_pos[5].value, 2.0);

    // Interactive hover micro-states animate and settle cleanly
    for target in [
        HoverTarget::Gear,
        HoverTarget::Refresh,
        HoverTarget::Close,
        HoverTarget::Back,
        HoverTarget::Cancel,
        HoverTarget::Save,
        HoverTarget::Tab(0),
        HoverTarget::Tab(2),
        HoverTarget::Currency,
        HoverTarget::AutoCapture,
        HoverTarget::Verbose,
        HoverTarget::Update,
        HoverTarget::Quit,
        HoverTarget::AddModel,
        HoverTarget::ResetStyle,
        HoverTarget::ColoredIcons,
        HoverTarget::Remove,
        HoverTarget::CostRow(1),
        HoverTarget::ModelEdit(1),
        HoverTarget::None,
    ] {
        a.set_hover_target(target);
        assert_eq!(a.hover_target, target);
        for _ in 0..80 {
            if !a.step(1.0 / 120.0) {
                break;
            }
        }
        assert!(a.is_idle());
    }
}

#[test]
fn refresh_turn_settles_even_after_a_reload() {
    let mut a = Anim::at_dot();
    let mut s = State::load(sample_store(7), 7);
    s.screen = Screen::Rail;
    a.sync(&s);
    a.refresh_turn.target += 1.0;
    assert!(a.step(1.0 / 60.0));
    assert!(a.refresh_turn.value > 0.0 && a.refresh_turn.value < 1.0);
    a.sync(&s);
    for _ in 0..240 {
        a.step(1.0 / 120.0);
    }
    assert!(a.is_idle());
    assert_eq!(a.refresh_turn.value, 1.0);
}

#[test]
fn multi_currency_formatting_and_legacy_compat() {
    // Legacy JSON without `currency` field maps `usd: true` -> USD and `usd: false` -> EUR
    let legacy_usd: Settings = serde_json::from_str(
        r#"{"source":"Demo","display":"Percent","period":"Today","usd":true}"#,
    )
    .unwrap();
    assert_eq!(legacy_usd.currency(), Currency::Usd);
    assert_eq!(legacy_usd.money(2.44), "$2.44");

    let legacy_eur: Settings = serde_json::from_str(
        r#"{"source":"Demo","display":"Percent","period":"Today","usd":false}"#,
    )
    .unwrap();
    assert_eq!(legacy_eur.currency(), Currency::Eur);
    assert_eq!(legacy_eur.money(2.44), "€2.44");

    // New multi-currency roundtrip & formatting (including 0-decimal currencies)
    let mut s = Settings::default();
    for (cur, val, expected) in [
        (Currency::Hkd, 12.5, "HK$12.50"),
        (Currency::Sgd, 4.2, "S$4.20"),
        (Currency::Egp, 95.0, "E£95.00"),
        (Currency::Gbp, 0.002, "<£0.01"),
        (Currency::Jpy, 349.6, "¥350"),
        (Currency::Jpy, 0.2, "<¥1"),
        (Currency::Jpy, 15400.0, "¥15.4k"),
        (Currency::Krw, 1200.0, "₩1200"),
        (Currency::Aed, 8.75, "AED 8.75"),
    ] {
        s.set_currency(cur);
        assert_eq!(s.money(val), expected);
        let json = serde_json::to_string(&s).unwrap();
        let decoded: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.currency(), cur);
        assert_eq!(decoded.money(val), expected);
    }
    assert!(Currency::ALL.len() >= 20);
    for &cur in Currency::ALL {
        assert!(!cur.code().is_empty());
        assert!(!cur.name().is_empty());
        assert!(cur.menu_label().contains(cur.code()));
    }
}

#[test]
fn updater_parses_versions_releases_checksums_and_bundle_paths() {
    assert!(Version::current() >= Version(0, 3, 0));
    assert_eq!(Version::parse("v0.3.0"), Some(Version(0, 3, 0)));
    assert_eq!(Version::parse("1.2.10"), Some(Version(1, 2, 10)));
    assert!(Version(0, 3, 0) > Version(0, 2, 9));
    assert!(Version(1, 0, 0) > Version(0, 99, 99));
    assert_eq!(Version::parse("v0.3.0-beta.1"), None);
    assert_eq!(Version::parse("0.3"), None);

    let good = json!({
        "tag_name": "v0.3.1",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "TokenRail-macOS.zip",
                "browser_download_url": "https://github.com/yessur3808/TokenRail/releases/download/v0.3.1/TokenRail-macOS.zip"
            },
            {
                "name": "SHA256SUMS",
                "browser_download_url": "https://github.com/yessur3808/TokenRail/releases/download/v0.3.1/SHA256SUMS"
            }
        ]
    });
    let rel = parse_release(&good).unwrap();
    assert_eq!(rel.version, Version(0, 3, 1));
    assert_eq!(rel.tag, "v0.3.1");

    // Rejects untrusted download URLs and drafts/prereleases
    let evil = json!({
        "tag_name": "v9.9.9",
        "draft": false,
        "prerelease": false,
        "assets": [
            { "name": "TokenRail-macOS.zip", "browser_download_url": "https://evil.example/TokenRail-macOS.zip" },
            { "name": "SHA256SUMS", "browser_download_url": "https://github.com/yessur3808/TokenRail/releases/download/v9.9.9/SHA256SUMS" }
        ]
    });
    assert!(parse_release(&evil).is_err());

    let pre = json!({
        "tag_name": "v0.4.0",
        "draft": false,
        "prerelease": true,
        "assets": good["assets"]
    });
    assert!(parse_release(&pre).is_err());

    let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let sums = format!("{hash}  TokenRail-macOS.zip\n");
    assert_eq!(
        parse_sha256_for_asset(&sums, "TokenRail-macOS.zip").unwrap(),
        hash
    );
    assert!(parse_sha256_for_asset("short  TokenRail-macOS.zip", "TokenRail-macOS.zip").is_err());

    assert_eq!(
        detect_app_bundle(Path::new(
            "/Applications/TokenRail.app/Contents/MacOS/tokenrail"
        )),
        Some(Path::new("/Applications/TokenRail.app").to_path_buf())
    );
    assert_eq!(
        detect_app_bundle(Path::new("/usr/local/bin/tokenrail")),
        None
    );
}

#[test]
fn telemetry_cache_savings_sparkline_and_tok_per_sec() {
    // Ollama eval_duration (ns) -> tok/s + call counting
    let (_, ollama) = parse(
        &json!({
            "model": "ollama/llama3",
            "prompt_eval_count": 500,
            "eval_count": 200,
            "eval_duration": 4_000_000_000u64
        }),
        None,
    )
    .unwrap();
    assert_eq!(ollama.calls, 1);
    assert_eq!(ollama.timed_tokens, 200);
    assert_eq!(ollama.eval_ms, 4000);

    let mut local_m = Model::new("ollama/llama3".into());
    local_m.days.insert(200, ollama);
    let ls = local_m.summary(200, Period::Today);
    assert!((ls.tok_per_sec().unwrap() - 50.0).abs() < 0.01);
    assert_eq!(
        ls.card_caption(Settings::default(), Period::Today, 0.5),
        "50 tok/s · 1 call"
    );

    // llama.cpp timings + OpenAI reasoning tokens
    let (_, o3) = parse(
        &json!({
            "model": "o3-mini",
            "usage": {
                "prompt_tokens": 100_000,
                "completion_tokens": 20_000,
                "prompt_tokens_details": {"cached_tokens": 60_000},
                "completion_tokens_details": {"reasoning_tokens": 12_000}
            }
        }),
        None,
    )
    .unwrap();
    assert_eq!(o3.input, 40_000);
    assert_eq!(o3.cached, 60_000);
    assert_eq!(o3.reasoning, 12_000);
    assert_eq!(o3.calls, 1);

    let mut cloud = Model::new("o3-mini".into());
    cloud.daily = 5.0;
    cloud.rates = [10.0, 30.0, 1.0, 12.5];
    cloud.days.insert(200, o3);
    for ago in 1..=6 {
        cloud.days.insert(
            200 - ago,
            Usage {
                input: 20_000,
                output: 5_000,
                calls: 1,
                ..Usage::default()
            },
        );
    }
    let cs = cloud.summary(200, Period::Today);
    assert!((cs.cache_hit_rate().unwrap() - 0.6).abs() < 1e-6);
    assert!((cs.cache_saved - 0.54).abs() < 1e-6);
    assert!((cs.reasoning_share().unwrap() - 0.6).abs() < 1e-6);
    assert_eq!(
        cs.card_caption(Settings::default(), Period::Today, 0.5),
        "60% cached · saved €0.54"
    );

    let bars = cloud.sparkline(200);
    assert_eq!(bars[6], 1.0);
    assert!(bars[0] > 0.0 && bars[0] < 1.0);
    assert!(cloud.trend_vs_week(200).unwrap() > 1.0);
    assert!(cs.projected_daily_spend(0.25).unwrap() > 4.0);
    let dp = storage::day_progress();
    assert!((0.0..=1.0).contains(&dp));
    let mut agg = Summary::default();
    agg.add(ls);
    agg.add(cs);
    assert_eq!(agg.calls, 2);
}

#[test]
fn local_agent_capture_is_incremental_and_deduplicated() {
    let base = std::env::temp_dir().join(format!("tokenrail-capture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let store_dir = base.join("store");
    let claude_dir = base.join("claude/proj");
    let codex_dir = base.join("codex/2026/12/22");
    let gemini_dir = base.join("gemini/proj1/chats");
    let opencode_dir = base.join("opencode/ses_1");
    std::fs::create_dir_all(&claude_dir).unwrap();
    std::fs::create_dir_all(&codex_dir).unwrap();
    std::fs::create_dir_all(&gemini_dir).unwrap();
    std::fs::create_dir_all(&opencode_dir).unwrap();

    let today_day = storage::today();
    let ts = "2026-12-22T06:00:00.000Z";
    let expected_day = parse_iso_day(ts).unwrap();

    // Claude Code JSONL with streaming duplicate message.id (should collapse to final output=120)
    let claude_file = claude_dir.join("session.jsonl");
    std::fs::write(
        &claude_file,
        concat!(
            r#"{"type":"assistant","timestamp":"2026-12-22T06:00:00.000Z","message":{"id":"msg_1","model":"claude-sonnet-4-6","usage":{"input_tokens":500,"output_tokens":10,"cache_read_input_tokens":2000,"cache_creation_input_tokens":100}}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-12-22T06:00:00.000Z","message":{"id":"msg_1","model":"claude-sonnet-4-6","usage":{"input_tokens":500,"output_tokens":120,"cache_read_input_tokens":2000,"cache_creation_input_tokens":100,"output_tokens_details":{"thinking_tokens":40}}}}"#,
            "\n"
        ),
    )
    .unwrap();

    // Codex CLI JSONL with model metadata + duplicate token_count event (same total_tokens)
    let codex_file = codex_dir.join("rollout.jsonl");
    std::fs::write(
        &codex_file,
        concat!(
            r#"{"type":"session_meta","timestamp":"2026-12-22T06:00:00.000Z","payload":{"base_instructions":{"provenance":{"model":"gpt-5.4-codex"}}}}"#,
            "\n",
            r#"{"type":"event_msg","timestamp":"2026-12-22T06:00:00.000Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":1000},"last_token_usage":{"input_tokens":800,"cached_input_tokens":300,"cache_write_input_tokens":0,"output_tokens":200,"reasoning_output_tokens":50}}}}"#,
            "\n",
            r#"{"type":"event_msg","timestamp":"2026-12-22T06:00:00.000Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":1000},"last_token_usage":{"input_tokens":800,"cached_input_tokens":300,"cache_write_input_tokens":0,"output_tokens":200,"reasoning_output_tokens":50}}}}"#,
            "\n"
        ),
    )
    .unwrap();

    // Gemini CLI session JSON
    let gemini_file = gemini_dir.join("session-001.json");
    std::fs::write(
        &gemini_file,
        r#"{"sessionId":"g1","messages":[{"id":"u1","type":"user"},{"id":"g_m1","timestamp":"2026-12-22T06:00:00.000Z","type":"gemini","model":"gemini-2.5-pro","tokens":{"input":1000,"output":200,"cached":600,"thoughts":80,"tool":20}}]}"#,
    )
    .unwrap();

    // OpenCode completed assistant message JSON (plus an in-flight one that must be skipped)
    std::fs::write(
        opencode_dir.join("msg_done.json"),
        r#"{"id":"oc_1","role":"assistant","modelID":"deepseek-reasoner","time":{"created":1797919200000,"completed":1797919205000},"tokens":{"input":300,"output":150,"reasoning":90,"cache":{"read":700,"write":0}}}"#,
    )
    .unwrap();
    std::fs::write(
        opencode_dir.join("msg_pending.json"),
        r#"{"id":"oc_2","role":"assistant","modelID":"deepseek-reasoner","time":{"created":1797919200000},"tokens":{"input":999,"output":1}}"#,
    )
    .unwrap();

    let first = sync_roots(
        &store_dir,
        Some(&claude_dir),
        Some(&codex_dir),
        Some(&base.join("gemini")),
        Some(&base.join("opencode")),
        expected_day,
    )
    .unwrap();
    assert_eq!(first.events, 4);
    assert_eq!(first.files_scanned, 5);

    // Re-running sync with unchanged files imports zero duplicates
    let second = sync_roots(
        &store_dir,
        Some(&claude_dir),
        Some(&codex_dir),
        Some(&base.join("gemini")),
        Some(&base.join("opencode")),
        expected_day,
    )
    .unwrap();
    assert_eq!(second.events, 0);
    assert_eq!(second.files_scanned, 0);

    // Appending one new Codex turn and updating Gemini session with a 2nd turn imports only the new deltas
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&codex_file)
        .unwrap();
    writeln!(
        f,
        r#"{{"type":"event_msg","timestamp":"2026-12-22T06:05:00.000Z","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":1500}},"last_token_usage":{{"input_tokens":400,"cached_input_tokens":100,"cache_write_input_tokens":0,"output_tokens":100,"reasoning_output_tokens":0}}}}}}}}"#
    )
    .unwrap();
    drop(f);
    std::fs::write(
        &gemini_file,
        r#"{"sessionId":"g1","messages":[{"id":"g_m1","timestamp":"2026-12-22T06:00:00.000Z","type":"gemini","model":"gemini-2.5-pro","tokens":{"input":1000,"output":200,"cached":600,"thoughts":80,"tool":20}},{"id":"g_m2","timestamp":"2026-12-22T06:06:00.000Z","type":"gemini","model":"gemini-2.5-pro","tokens":{"input":500,"output":100,"cached":200,"thoughts":0,"tool":0}}]}"#,
    )
    .unwrap();

    let third = sync_roots(
        &store_dir,
        Some(&claude_dir),
        Some(&codex_dir),
        Some(&base.join("gemini")),
        Some(&base.join("opencode")),
        expected_day,
    )
    .unwrap();
    assert_eq!(third.events, 2);
    assert_eq!(third.tokens, 500 + 600);

    let db = storage::read(&store_dir).unwrap();
    let claude = db
        .live
        .iter()
        .find(|m| m.name == "claude-sonnet-4-6")
        .unwrap();
    let cs = claude.summary(expected_day, Period::Today);
    assert_eq!(cs.calls, 1);
    assert_eq!(cs.input, 500);
    assert_eq!(cs.cached, 2000);
    assert_eq!(cs.write, 100);
    assert_eq!(cs.output, 120);
    assert_eq!(cs.reasoning, 40);

    let codex = db.live.iter().find(|m| m.name == "gpt-5.4-codex").unwrap();
    let xs = codex.summary(expected_day, Period::Today);
    assert_eq!(xs.calls, 2);
    assert_eq!(xs.input, 800);
    assert_eq!(xs.cached, 400);
    assert_eq!(xs.output, 300);
    assert_eq!(xs.reasoning, 50);

    let gemini = db.live.iter().find(|m| m.name == "gemini-2.5-pro").unwrap();
    let gs = gemini.summary(expected_day, Period::Today);
    assert_eq!(gs.calls, 2);
    assert_eq!(gs.input, 720); // (1000-600+20) + (500-200)
    assert_eq!(gs.cached, 800);
    assert_eq!(gs.output, 380); // (200+80) + 100
    assert_eq!(gs.reasoning, 80);

    let opencode = db
        .live
        .iter()
        .find(|m| m.name == "deepseek-reasoner")
        .unwrap();
    let os = opencode.summary(expected_day, Period::Today);
    assert_eq!(os.calls, 1);
    assert_eq!(os.input, 300);
    assert_eq!(os.cached, 700);
    assert_eq!(os.output, 150);
    assert_eq!(os.reasoning, 90);
    assert!(!watched_directories().is_empty());
    assert_eq!(xs.calls, 2);
    assert_eq!(xs.input, 800); // (800-300) + (400-100)
    assert_eq!(xs.cached, 400);
    assert_eq!(xs.output, 300);
    assert_eq!(xs.reasoning, 50);

    let _ = today_day;
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn extended_agents_cline_roo_pi_and_opencode_sqlite_capture() {
    let base = std::env::temp_dir().join(format!("tokenrail-ext-cap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let store_dir = base.join("store");
    let cline_task = base.join("cline/1001");
    let roo_task = base.join("roo/2002");
    let pi_dir = base.join("pi/proj");
    std::fs::create_dir_all(&cline_task).unwrap();
    std::fs::create_dir_all(&roo_task).unwrap();
    std::fs::create_dir_all(&pi_dir).unwrap();

    let now_day = storage::today();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    // Cline task with sibling task_metadata.json + 1 completed & 1 partial api_req_started
    std::fs::write(
        cline_task.join("task_metadata.json"),
        r#"{"modelUsage":{"modelId":"claude-sonnet-4-5"}}"#,
    )
    .unwrap();
    let cline_ui = cline_task.join("ui_messages.json");
    std::fs::write(
        &cline_ui,
        format!(
            r#"[{{"ts":{now_ms},"type":"say","say":"api_req_started","partial":false,"text":"{{\"tokensIn\":400,\"tokensOut\":100,\"cacheReads\":200,\"cacheWrites\":50}}"}},{{"ts":{},"type":"say","say":"api_req_started","partial":true,"text":"{{\"tokensIn\":999,\"tokensOut\":1}}"}}]"#,
            now_ms + 1000
        ),
    )
    .unwrap();

    // Roo Code task without task_metadata.json -> falls back to "Roo Code" and tracks reported cost
    std::fs::write(
        roo_task.join("ui_messages.json"),
        format!(
            r#"[{{"ts":{now_ms},"type":"say","say":"api_req_started","partial":false,"text":"{{\"tokensIn\":500,\"tokensOut\":50,\"cost\":0.25}}"}}]"#
        ),
    )
    .unwrap();

    // Pi coding agent JSONL with both nested and flat message formats + duplicate id
    let pi_file = pi_dir.join("session.jsonl");
    std::fs::write(
        &pi_file,
        format!(
            "{}\n{}\n{}\n",
            format_args!(
                r#"{{"type":"message","id":"pi_1","message":{{"role":"assistant","model":"kimi-k2","usage":{{"input":300,"output":70,"cacheRead":130,"cacheWrite":20}},"timestamp":{now_ms}}}}}"#
            ),
            format_args!(
                r#"{{"type":"message","id":"pi_1","message":{{"role":"assistant","model":"kimi-k2","usage":{{"input":300,"output":70}},"timestamp":{now_ms}}}}}"#
            ),
            format_args!(
                r#"{{"type":"message","id":"pi_2","role":"assistant","model":"kimi-k2","usage":{{"input_tokens":100,"output_tokens":30}},"timestamp":{now_ms}}}"#
            ),
        ),
    )
    .unwrap();

    // Optional OpenCode SQLite DB (runs whenever system `sqlite3` is installed, including macOS)
    let oc_db = base.join("opencode.db");
    let has_sqlite = std::process::Command::new("sqlite3")
        .arg(&oc_db)
        .arg(format!(
            "CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, time_created INTEGER, data TEXT);
             INSERT INTO session_message VALUES ('sm_1','s1','assistant',{now_ms},'{{\"model\":{{\"id\":\"llama3.2:1b\",\"providerID\":\"ollama\"}},\"cost\":0,\"time\":{{\"created\":{now_ms},\"completed\":{now_ms}}},\"tokens\":{{\"input\":600,\"output\":40,\"reasoning\":10,\"cache\":{{\"read\":100,\"write\":0}}}}}}');
             INSERT INTO session_message VALUES ('sm_pending','s1','assistant',{now_ms},'{{\"model\":{{\"id\":\"llama3.2:1b\"}},\"time\":{{\"created\":{now_ms}}},\"tokens\":{{\"input\":999,\"output\":1}}}}');"
        ))
        .status()
        .is_ok_and(|s| s.success());

    let db_arg = has_sqlite.then_some(oc_db.as_path());
    let first = sync_extended_roots(
        &store_dir,
        db_arg,
        Some(&base.join("cline")),
        Some(&base.join("roo")),
        Some(&base.join("pi")),
        now_day,
    )
    .unwrap();
    assert_eq!(first.events, 4 + usize::from(has_sqlite));

    // Unchanged re-sync imports zero duplicates
    let second = sync_extended_roots(
        &store_dir,
        db_arg,
        Some(&base.join("cline")),
        Some(&base.join("roo")),
        Some(&base.join("pi")),
        now_day,
    )
    .unwrap();
    assert_eq!(second.events, 0);
    assert_eq!(second.files_scanned, 0);

    // Mark Cline's 2nd turn completed -> imports only the 1 new turn
    std::fs::write(
        &cline_ui,
        format!(
            r#"[{{"ts":{now_ms},"type":"say","say":"api_req_started","partial":false,"text":"{{\"tokensIn\":400,\"tokensOut\":100,\"cacheReads\":200,\"cacheWrites\":50}}"}},{{"ts":{},"type":"say","say":"api_req_started","partial":false,"text":"{{\"tokensIn\":200,\"tokensOut\":50}}"}}]"#,
            now_ms + 1000
        ),
    )
    .unwrap();
    let third = sync_extended_roots(
        &store_dir,
        db_arg,
        Some(&base.join("cline")),
        Some(&base.join("roo")),
        Some(&base.join("pi")),
        now_day,
    )
    .unwrap();
    assert_eq!(third.events, 1);

    let db = storage::read(&store_dir).unwrap();
    let cline = db
        .live
        .iter()
        .find(|m| m.name == "claude-sonnet-4-5")
        .unwrap();
    let cs = cline.summary(now_day, Period::Today);
    assert_eq!(cs.calls, 2);
    assert_eq!(cs.tokens, 750 + 250);

    let roo = db.live.iter().find(|m| m.name == "Roo Code").unwrap();
    let rs = roo.summary(now_day, Period::Today);
    assert_eq!(rs.calls, 1);
    assert_eq!(rs.tokens, 550);
    assert!((rs.spent - 0.25).abs() < 1e-6);

    let pi = db.live.iter().find(|m| m.name == "kimi-k2").unwrap();
    let ps = pi.summary(now_day, Period::Today);
    assert_eq!(ps.calls, 2);
    assert_eq!(ps.input, 400);
    assert_eq!(ps.output, 100);
    assert_eq!(ps.cached, 130);
    assert_eq!(ps.write, 20);

    if has_sqlite {
        let oc = db.live.iter().find(|m| m.name == "llama3.2:1b").unwrap();
        let os = oc.summary(now_day, Period::Today);
        assert_eq!(os.calls, 1);
        assert_eq!(os.input, 600);
        assert_eq!(os.output, 40);
        assert_eq!(os.cached, 100);
        assert_eq!(os.reasoning, 10);
    }

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn watch_directory_resolution_only_returns_existing_safe_dirs() {
    let home = std::env::temp_dir().join(format!("tokenrail-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".codex/sessions")).unwrap();
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::create_dir_all(home.join("Library/Application Support/Code/User/globalStorage"))
        .unwrap();

    let candidates = vec![
        home.join(".codex/sessions"),
        home.join(".codex/archived_sessions"),
        home.join(".claude/projects"),
        home.join(".gemini/tmp"),
        home.join(
            "Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/tasks",
        ),
    ];
    let resolved = test_resolve_watch_dirs(&candidates, Some(&home));
    // Existing ~/.codex/sessions stays specific (never widens to ~/.codex for missing sibling).
    assert!(resolved.contains(&home.join(".codex/sessions")));
    assert!(!resolved.contains(&home.join(".codex")));
    // Missing ~/.claude/projects falls back to existing ~/.claude.
    assert!(resolved.contains(&home.join(".claude")));
    // Missing ~/.gemini/tmp and missing Cline extension dir never watch $HOME or globalStorage.
    assert!(!resolved.contains(&home));
    assert!(!resolved.contains(&home.join("Library/Application Support/Code/User/globalStorage")));

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn localhost_http_collector_records_and_reports_status() {
    let dir = std::env::temp_dir().join(format!("tokenrail-http-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let serve_dir = dir.clone();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            handle_http_connection(&mut stream, &serve_dir);
        }
    });

    // 1. POST /record with Ollama timing payload
    let body = r#"{"model":"qwen2.5-coder","prompt_eval_count":600,"eval_count":150,"eval_duration":3000000000}"#;
    let mut client = TcpStream::connect(addr).unwrap();
    write!(
        client,
        "POST /record HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    )
    .unwrap();
    let mut resp = String::new();
    client.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 200 OK"));
    assert!(resp.contains("\"tokens\":750"));

    // 2. GET /status returns recorded telemetry
    let mut client2 = TcpStream::connect(addr).unwrap();
    write!(client2, "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
    let mut resp2 = String::new();
    client2.read_to_string(&mut resp2).unwrap();
    assert!(resp2.starts_with("HTTP/1.1 200 OK"));
    assert!(resp2.contains("qwen2.5-coder"));
    assert!(resp2.contains("\"calls\":1"));
    assert!(resp2.contains("\"tok_per_sec\":50.0"));

    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_rail_selection_survives_edits_and_new_events() {
    let mut db = Store::default();
    db.settings.source = Source::Live;
    for n in 0..10 {
        db.live.push(Model::new(format!("M{n}")));
    }
    let mut legacy = serde_json::to_value(&db).unwrap();
    legacy.as_object_mut().unwrap().remove("dismissed");
    legacy["settings"]
        .as_object_mut()
        .unwrap()
        .remove("verbose");
    for model in legacy["live"].as_array_mut().unwrap() {
        model.as_object_mut().unwrap().remove("hidden");
    }
    let mut draft = State::load(serde_json::from_value(legacy).unwrap(), 100);
    assert!(!draft.db.settings.verbose);
    assert!(draft.rail_visible().eq(0..8));
    draft.screen = Screen::Costs;
    let mut animation = Anim::at_dot();
    animation.sync(&draft);
    assert!(draft.toggle_rail_visibility(9).is_err());
    draft.pin = Some(1);
    draft.hover = Some(1);
    draft.toggle_rail_visibility(1).unwrap();
    animation.sync(&draft);
    animation.step(0.04);
    assert!((0.01..0.99).contains(&animation.row_enabled[1].value));
    draft.change_page(1);
    animation.sync(&draft);
    assert_eq!(animation.row_enabled[1].value, 1.0);
    assert_eq!((draft.pin, draft.hover), (None, None));
    assert_eq!(draft.rail_visible().count(), 7);
    draft.toggle_rail_visibility(9).unwrap();
    draft.db.settings.verbose = true;
    db.record(
        100,
        "M1".into(),
        Usage {
            input: 50,
            ..Usage::default()
        },
    )
    .unwrap();
    draft.save_into(&mut db);
    db.record(100, "M10".into(), Usage::default()).unwrap();
    assert!(db.live[10].hidden());
    let restored = State::load(
        serde_json::from_slice(&serde_json::to_vec(&db).unwrap()).unwrap(),
        100,
    );
    assert!(restored.db.settings.verbose);
    assert!(restored.rail_visible().eq([0, 2, 3, 4, 5, 6, 7, 9]));
    assert_eq!(restored.db.live[1].summary(100, Period::Today).tokens, 50);
    assert_eq!(restored.costs_pages(), 3);
}

#[test]
fn settings_reserve_selected_slots_during_discovery_and_respect_removal() {
    let mut db = Store::default();
    db.settings.source = Source::Live;
    for n in 0..9 {
        assert!(db.ensure_discovered(format!("local-{n}")));
    }
    assert!(db.live[8].hidden());
    db.live[0].set_hidden(true);
    let mut draft = State::load(db.clone(), 100);
    draft.toggle_rail_visibility(8).unwrap();
    assert!(db.ensure_discovered("new".into()));
    draft.save_into(&mut db);
    assert!(!db.live[8].hidden() && db.live[9].hidden());
    draft.removals.push(draft.db.live.remove(8).name);
    draft.save_into(&mut db);
    assert!(!db.ensure_discovered("local-8".into()));
    assert_eq!(db.live.len(), 9);
}

#[test]
fn all_eight_hover_cards_fit_and_animation_stops() {
    use crate::anim::{card_height, card_span, slot_ring_y};
    let mut s = State::load(Store::default(), 100);
    s.db.settings.source = Source::Manual;
    let mut a = Anim::at_dot();
    for n in 0..MAX_RAIL {
        s.db.manual.push(Model::new(format!("Test {n}")));
        for minimal in [false, true] {
            s.db.settings.minimal = minimal;
            for verbose in [false, true] {
                s.db.settings.verbose = verbose;

                for idx in 0..=n {
                    s.hover = Some(idx);
                    a.sync(&s);
                    for _ in 0..180 {
                        if !a.step(1.0 / 120.0) {
                            break;
                        }
                    }
                    assert!(a.is_idle());
                    assert_eq!(a.card_curr, Some(idx));
                    let (w, h) = a.required_canvas(&s);
                    assert_eq!(w, crate::anim::rail_layout(&s).width + card_span(&s));
                    assert_eq!(a.effective_rail_alpha(&s), 1.0);
                    assert_eq!(a.card_arrow_y.value, slot_ring_y(&s, idx));
                    assert!(a.card_slot_y.value >= -h / 2.);
                    assert!(a.card_slot_y.value + card_height(&s, idx) <= h / 2.);
                }
            }
        }
    }
}

#[test]
fn account_limits_and_cache_reads_are_independent_of_token_period() {
    use crate::model::{AccountWindow, WindowKind};
    let mut m = Model::new("Claude Code · test".into());
    m.imported = true;
    m.token_cap = 0;
    m.days.insert(
        100,
        Usage {
            input: 500,
            output: 2_000,
            cached: 8_000,
            write: 1_500,
            ..Usage::default()
        },
    );
    let s = m.summary(100, Period::Today);
    assert_eq!(s.headline(), 4_000);
    assert_eq!(s.tokens, 12_000);
    assert_eq!(s.percent(), "—");
    assert_eq!(s.left(Settings::default()), "—");
    assert!((s.cache_hit_rate().unwrap() - 0.8).abs() < 0.001);
    let q = AccountWindow {
        used: 0.05,
        window: WindowKind::Session,
        reset: 100,
        valid_until: 40,
        fetched_at: 20,
        weekly: Some(0.08),
    };
    assert!(s.use_token_fallback());
    assert!(!q.fresh(40));
    assert!(q.retain_as_history(40));
    assert!(!q.retain_as_history(100));
    assert!(!q.fresh(19));
    m.last_account = Some(q);
    assert_eq!(m.summary(100, Period::Today).fraction(), 0.0);
    assert!(!serde_json::to_string(&m).unwrap().contains("account"));
    m.last_account = None;
    assert!(q.fresh(39));
    m.account = Some(q);
    let mut total = Summary::default();
    for period in [Period::Today, Period::Week, Period::Month] {
        let s = m.summary(100, period);
        assert!(!s.use_token_fallback());
        assert_eq!(s.fraction(), 0.05);
        assert_eq!(s.percent(), "5%");
        assert_eq!(s.left(Settings::default()), "95%");
        total.add(s);
    }
    assert_eq!(total.percent(), "—");
    assert_eq!(total.left(Settings::default()), "—");
    m.token_cap = 20_000;
    assert!(!m.summary(100, Period::Today).use_token_fallback());
    assert_eq!(m.summary(100, Period::Today).percent(), "60%");
    assert!(!serde_json::to_string(&m).unwrap().contains("account"));
}

#[test]
fn models_tab_keeps_individual_choices_across_pages_and_usage_updates() {
    let day = 100;
    let mut db = Store::default();
    for agent in ["First", "Second"] {
        for n in 0..5 {
            db.record(
                day,
                format!("{agent} · demo-{n}"),
                Usage {
                    input: 10,
                    ..Usage::default()
                },
            )
            .unwrap();
        }
    }
    let mut draft = State::load(db.clone(), day);
    draft.screen = Screen::Models;
    let mut anim = Anim::at_dot();
    anim.sync(&draft);
    assert_eq!(anim.tab_pos.value, 1.);
    assert_eq!(resting_size(&draft), (SETTINGS_WIDTH, SETTINGS_CANVAS_H));
    assert_eq!(draft.visible(), 0..5);
    draft.toggle_rail_visibility(3).unwrap();
    anim.sync(&draft);
    anim.step(0.04);
    assert!((0.01..0.99).contains(&anim.row_enabled[3].value));
    draft.change_page(1);
    anim.sync(&draft);
    assert_eq!(draft.visible(), 5..10);
    assert_eq!(anim.row_enabled[3].value, 0.);
    draft.toggle_rail_visibility(8).unwrap();
    assert!(draft.toggle_rail_visibility(9).is_err());
    draft.screen = Screen::Costs;
    anim.sync(&draft);
    assert_eq!(anim.row_enabled[3].value, 1.);
    assert_eq!(anim.settings_prev, Some(Screen::Models));
    assert!(!db.live[3].hidden());
    db.record(
        day,
        "First · demo-3".into(),
        Usage {
            output: 12,
            ..Usage::default()
        },
    )
    .unwrap();
    draft.save_into(&mut db);
    let restored = State::load(
        serde_json::from_slice(&serde_json::to_vec(&db).unwrap()).unwrap(),
        day,
    );
    assert!(restored.rail_visible().eq([0, 1, 2, 4, 5, 6, 7, 8]));
    assert_eq!(
        restored
            .db
            .live
            .iter()
            .map(|m| m.summary(day, Period::Today).tokens)
            .sum::<u64>(),
        112
    );
}

#[test]
fn hidden_manual_models_can_be_restored_without_affecting_live_models() {
    let mut db = sample_store(100);
    db.manual = db.live.clone();
    db.settings.source = Source::Manual;
    let mut draft = State::load(db.clone(), 100);
    draft.screen = Screen::Models;
    for i in 0..3 {
        draft.toggle_rail_visibility(i).unwrap();
    }
    draft.save_into(&mut db);
    let mut restored = State::load(db.clone(), 100);
    assert_eq!(restored.rail_visible().count(), 0);
    assert_eq!(restored.visible(), 0..3);
    restored.toggle_rail_visibility(2).unwrap();
    restored.save_into(&mut db);
    assert!(db.manual[0].hidden() && !db.manual[2].hidden());
    assert!(db.live.iter().all(|m| !m.hidden()));
}

#[test]
fn imported_labels_distinguish_sources_and_modes_without_changing_ids() {
    for (raw, title, source) in [
        ("Cursor · gemini-4-neon", "Gemini 4 Neon", "Cursor"),
        (
            "Antigravity · gemini-4-neon-high",
            "Gemini 4 Neon",
            "Antigravity · High",
        ),
        (
            "Antigravity · gemini-4-neon-medium",
            "Gemini 4 Neon",
            "Antigravity · Medium",
        ),
        ("Codex · gpt-6.3-astra", "GPT-6.3 Astra", "Codex"),
        ("Claude Code · claude-opus-5-5", "Opus 5.5", "Claude Code"),
        ("Codex · codex-auto-review", "Auto-review", "Codex"),
    ] {
        let mut m = Model::new(raw.into());
        m.imported = true;
        assert_eq!(m.display_labels(), (title.to_string(), source.to_string()));
        assert_eq!(m.name, raw);
    }
    let m = Model::new("my-local-モデル".into());
    assert_eq!(m.display_labels(), (m.name, String::new()));
}

#[test]
fn idle_card_collapses_breakdown_but_cache_only_activity_still_expands() {
    let mut s = State::load(Store::default(), 100);
    s.db.settings.verbose = true;
    let mut idle = Model::new("Agent · idle".into());
    idle.imported = true;
    idle.token_cap = 0;
    let mut cached = idle.clone();
    cached.name = "Agent · cached".into();
    cached.days.insert(
        100,
        Usage {
            cached: 500,
            ..Usage::default()
        },
    );
    s.db.live.extend([idle, cached]);
    let mut a = Anim::at_dot();
    for (minimal, cases) in [
        (false, [(0, true, 128.), (1, true, 184.), (1, false, 128.)]),
        (true, [(0, true, 118.), (1, true, 188.), (1, false, 142.)]),
    ] {
        s.db.settings.minimal = minimal;
        for (idx, verbose, expected) in cases {
            s.db.settings.verbose = verbose;
            s.hover = Some(idx);
            a.sync(&s);
            for _ in 0..180 {
                let (_, h) = a.required_canvas(&s);
                assert!(a.card_slot_y.value >= -h * 0.5);
                assert!(a.card_slot_y.value + a.card_h.value <= h * 0.5);
                if !a.step(1. / 120.) {
                    break;
                }
            }
            assert!(a.is_idle());
            assert_eq!(a.card_h.value, expected);
        }
    }
}

fn antigravity_mode(id: &str, input: u64) -> Model {
    let mut m = Model::new(format!("Antigravity · gemini-4-{id}"));
    m.imported = true;
    m.token_cap = 0;
    m.days.insert(
        100,
        Usage {
            input,
            cached: 2 * input,
            ..Usage::default()
        },
    );
    m
}

#[test]
fn antigravity_groups_only_shown_modes_for_the_selected_period() {
    let mut s = State::load(Store::default(), 100);
    let high = antigravity_mode("neon-high", 0);
    let mut medium = antigravity_mode("neon-medium", 50);
    medium.days.insert(
        98,
        Usage {
            output: 4,
            write: 10,
            ..Usage::default()
        },
    );
    let mut cursor = antigravity_mode("neon", 40);
    cursor.name = "Cursor · gemini-4-neon".into();
    s.db.live = vec![high, cursor, medium, antigravity_mode("carbon-medium", 90)];
    assert!(s.rail_visible().eq([0, 1, 3]));
    assert_eq!(s.rail_summary(0).headline(), 50);
    assert_eq!(s.rail_summary(0).tokens, 150);
    assert_eq!(s.rail_summary(1).headline(), 40);
    assert_eq!(s.rail_summary(3).headline(), 90);
    s.db.settings.period = Period::Week;
    s.db.settings.verbose = true;
    assert_eq!(s.rail_summary(0).headline(), 64);
    assert_eq!(crate::anim::card_height(&s, 0), 188.);
    s.db.settings.minimal = false;
    assert_eq!(crate::anim::card_height(&s, 0), 184.);
    s.toggle_rail_visibility(2).unwrap();
    assert_eq!(s.rail_summary(0).headline(), 0);
    assert_eq!(crate::anim::card_height(&s, 0), 128.);
    s.db.settings.minimal = true;
    assert_eq!(crate::anim::card_height(&s, 0), 118.);
    assert_eq!(s.db.live[2].summary(100, Period::Week).headline(), 64);
    s.toggle_rail_visibility(2).unwrap();
    s.toggle_rail_visibility(0).unwrap();
    assert!(s.rail_visible().eq([1, 2, 3]));
    assert_eq!(s.rail_summary(2).headline(), 64);
}

#[test]
fn antigravity_modes_take_one_slot_until_given_a_separate_budget() {
    let mut db = Store::default();
    db.live.push(antigravity_mode("neon-high", 30));
    for i in 1..MAX_RAIL {
        db.live.push(Model::new(format!("Other {i}")));
    }
    db.live.push(antigravity_mode("neon-medium", 20));
    db.live.push(antigravity_mode("carbon-medium", 40));
    let mut s = State::load(db, 100);
    assert_eq!(s.rail_visible().count(), MAX_RAIL);
    assert_eq!(s.rail_summary(0).headline(), 50);
    assert!(s.db.live[MAX_RAIL + 1].hidden());
    s.toggle_rail_visibility(MAX_RAIL).unwrap();
    s.toggle_rail_visibility(MAX_RAIL).unwrap();
    let fields = ["0", "100", "0", "0", "0", "0"].map(String::from);
    assert!(s.apply(Some(MAX_RAIL), &fields).is_err());
    assert_eq!(s.rail_summary(0).headline(), 50);
    s.toggle_rail_visibility(1).unwrap();
    s.apply(Some(MAX_RAIL), &fields).unwrap();
    assert_eq!(s.rail_summary(0).headline(), 30);
    assert_eq!(s.rail_summary(MAX_RAIL).percent(), "60%");
    assert_eq!(s.rail_visible().count(), MAX_RAIL);
}

#[test]
fn minimal_view_round_trips_without_changing_counters_or_hover_details() {
    let mut db: Store = serde_json::from_str(r#"{"settings":{"minimal":false}}"#).unwrap();
    assert!(!db.settings.minimal);
    let mut cursor = antigravity_mode("neon", 30);
    cursor.name = "Cursor · gemini-4-neon".into();
    let mut carbon = antigravity_mode("carbon-medium", 20);
    carbon.set_hidden(true);
    db.live = vec![
        cursor,
        antigravity_mode("neon-high", 60),
        antigravity_mode("neon-medium", 40),
        carbon,
    ];
    db.settings.verbose = true;
    let mut draft = State::load(db.clone(), 100);
    let full = resting_size(&draft);
    draft.screen = Screen::Sidebar;
    let mut a = Anim::at_dot();
    a.sync(&draft);
    assert_eq!(a.seg_pos[5].value, 0.);
    draft.db.settings.minimal = true;
    a.sync(&draft);
    for _ in 0..180 {
        if !a.step(1. / 120.) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.seg_pos[5].value, 1.);
    draft.save_into(&mut db);
    let mut s = State::load(
        serde_json::from_slice(&serde_json::to_vec(&db).unwrap()).unwrap(),
        100,
    );
    // The companion file provides this flag separately on each load.
    for m in &mut s.db.live {
        m.imported = true;
    }
    assert!(s.db.settings.minimal && s.db.settings.verbose);
    assert!(s.db.live[3].hidden());
    assert!(s.rail_visible().eq([0, 1]));
    assert_eq!(s.rail_summary(1).headline(), 100);
    for display in [Display::Percent, Display::Money, Display::Tokens] {
        s.db.settings.display = display;
        let minimal_size = resting_size(&s);
        let width = crate::anim::MINIMAL_WIDTH;
        assert_eq!(
            minimal_size,
            (
                width,
                12.0 + 78.0 * 2.0 + 12.0 + 2.0 * crate::anim::MINIMAL_GEAR_SPACE
            )
        );
        a.sync(&s);
        for _ in 0..180 {
            if !a.step(1. / 120.) {
                break;
            }
        }
        assert!(a.is_idle());
        assert_eq!(a.shell_w.value, width);
        assert_eq!(a.effective_rail_alpha(&s), 1.0);
    }
    s.db.settings.minimal = false;
    assert_eq!(resting_size(&s), full);
    assert_eq!(s.db.models()[1].display_labels().0, "Gemini 4 Neon");
}

#[test]
fn older_settings_gain_glass_and_solid_preserves_slider_values() {
    let mut old: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.appearance, Appearance::default());
    assert!(old.appearance.glass);
    assert_eq!(old.appearance.blur, 80);
    assert_eq!(old.appearance.tint, Tint::System);
    let legacy: Appearance =
        serde_json::from_str(r#"{"glass":true,"transparency":38,"blur":95}"#).unwrap();
    assert_eq!(legacy.tint, Tint::System);
    assert!(!legacy.colored_icons);
    assert_eq!((legacy.transparency, legacy.blur), (38, 95));
    assert!((0.0..1.0).contains(&old.appearance.opacity()));
    old.appearance = Appearance {
        tint: Tint::Light,
        colored_icons: true,
        glass: false,
        transparency: 73,
        blur: 12,
    };
    let mut saved: Settings = serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(saved.appearance, old.appearance);
    assert_eq!(saved.appearance.opacity(), 1.);
    saved.appearance.glass = true;
    assert!((saved.appearance.opacity() - 0.27).abs() < 1e-6);
    saved.appearance.transparency = 255;
    assert!((saved.appearance.opacity() - 0.20).abs() < 1e-6);
}

#[test]
fn colored_icons_preview_reverses_and_saves_without_changing_the_rail() {
    let mut saved = sample_store(100);
    let mut draft = State::load(saved.clone(), 100);
    let size = resting_size(&draft);
    draft.screen = Screen::Style;
    let mut anim = Anim::at_dot();
    anim.sync(&draft);
    assert_eq!(anim.colored_icons_t.value, 0.);
    draft.db.settings.appearance.colored_icons = true;
    anim.sync(&draft);
    anim.step(1. / 30.);
    let progress = anim.colored_icons_t.value;
    assert!(progress > 0. && progress < 1.);
    draft.db.settings.appearance = Appearance::default();
    anim.sync(&draft);
    assert_eq!(anim.colored_icons_t.value, progress);
    for _ in 0..180 {
        if !anim.step(1. / 120.) {
            break;
        }
    }
    assert_eq!(anim.colored_icons_t.value, 0.);
    assert!(anim.is_idle());

    anim.reduce_motion = true;
    draft.db.settings.appearance.colored_icons = true;
    anim.sync(&draft);
    assert_eq!(anim.colored_icons_t.value, 1.);
    assert!(!saved.settings.appearance.colored_icons);
    draft.save_into(&mut saved);
    let restored = State::load(
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap(),
        100,
    );
    assert!(restored.db.settings.appearance.colored_icons);
    assert_eq!(resting_size(&restored), size);
}

#[test]
fn orb_can_reverse_in_flight_and_skip_motion() {
    let mut s = State::load(sample_store(100), 100);
    let mut a = Anim::at_dot();
    s.screen = Screen::Rail;
    a.sync(&s);
    for _ in 0..16 {
        a.step(1. / 120.);
    }
    let center = a.unfold(1, 3);
    assert!(center > a.unfold(0, 3) && center < 1.);
    let distance = a.travel(center, crate::anim::rail_pill_height(&s));
    assert_eq!(a.unfold(0, 3), a.unfold(2, 3));
    s.hide();
    a.sync(&s);
    assert_eq!(center, a.unfold(1, 3));
    assert_eq!(
        distance,
        a.travel(center, crate::anim::rail_pill_height(&s))
    );
    for _ in 0..120 {
        a.step(1. / 120.);
    }
    assert!(a.is_idle());
    assert_eq!(a.unfold(1, 3), 0.);
    a.reduce_motion = true;
    s.screen = Screen::Rail;
    a.sync(&s);
    assert_eq!(a.unfold(0, 3), 1.);
    assert_eq!(a.shell_w.value, crate::anim::rail_layout(&s).width);
    s.hide();
    a.sync(&s);
    assert_eq!(a.effective_dot_alpha(), 1.);
}

#[test]
fn handle_and_rings_move_together_at_both_refresh_rates() {
    use crate::anim::{HANDLE_WIDTH, rail_layout, rail_pill_height};
    for hz in [60, 120] {
        for minimal in [false, true] {
            let mut s = State::load(sample_store(100), 100);
            s.db.settings.minimal = minimal;
            let mut a = Anim::at_dot();
            let width = rail_layout(&s).width;
            let height = rail_pill_height(&s);
            for target in [Screen::Rail, Screen::Dot] {
                s.screen = target;
                a.sync(&s);
                let mut previous = 0.;
                for frame in 1..=hz * 6 / 5 {
                    if frame == hz / 4 {
                        a.sync(&s);
                    }
                    a.step(1. / f64::from(hz));
                    let open = (a.shell_w.value - HANDLE_WIDTH) / (width - HANDLE_WIDTH);
                    let travel = a.travel(a.unfold(1, 3), height);
                    assert!((open - travel).abs() < 0.002);
                    let progress = if target == Screen::Rail {
                        open
                    } else {
                        1. - open
                    };
                    assert!(progress >= previous - 0.001 && progress - previous < 0.07);
                    if frame == hz / 5 {
                        assert!((0.45..0.62).contains(&progress));
                    }
                    if frame == hz / 2 {
                        assert!((0.94..0.98).contains(&progress));
                    }
                    previous = progress;
                }
                assert!(a.is_idle());
                assert_eq!(previous, 1.);
            }
        }
    }
}

#[test]
fn rail_distinguishes_local_tokens_zero_quota_and_local_limits() {
    let prefs = Settings {
        display: Display::Percent,
        ..Settings::default()
    };
    let mut s = Summary {
        managed: true,
        tokens: 326_295_988,
        cached: 322_020_475,
        ..Default::default()
    };
    assert_eq!(s.limit_label(), None);
    assert_eq!(s.rail_readout(prefs), ("4.28M".into(), "Tokens".into()));
    assert_eq!(exact_tokens(s.headline()), "4,275,513");
    assert_eq!(exact_tokens(0), "0");
    assert_eq!(rail_tokens(999_999), "1M");
    assert_eq!(rail_tokens(751_197), "751.2k");
    let q = AccountWindow {
        used: 0.,
        window: WindowKind::Week,
        reset: 10000,
        valid_until: 10000,
        fetched_at: 1000,
        weekly: None,
    };
    assert!(q.fresh(1899));
    assert!(!q.fresh(1900));
    assert!(q.retain_as_history(1900));
    s.account = Some(q);
    assert_eq!(s.rail_readout(prefs), ("0%".into(), "Weekly".into()));
    s.account = Some(AccountWindow {
        used: 0.535,
        window: WindowKind::Session,
        ..q
    });
    assert_eq!(s.rail_readout(prefs), ("53.5%".into(), "Session".into()));
    let mut s = Summary {
        cap: 1000,
        tokens: 303,
        ..Default::default()
    };
    assert_eq!(s.rail_readout(prefs), ("30.3%".into(), "Cap".into()));
    s.budget = 10.;
    s.spent = 4.25;
    assert_eq!(s.rail_readout(prefs), ("42.5%".into(), "Budget".into()));
}

#[test]
fn rail_rounding_preserves_small_values_and_limit_crossings() {
    for (ratio, expected) in [
        (0., "0%"),
        (0.00001, "<0.1%"),
        (0.001, "0.1%"),
        (0.9995, ">99.9%"),
        (0.99999, ">99.9%"),
        (1., "100%"),
        ((0.1 + 0.2) / 0.3, "100%"),
        (1.00001, ">100%"),
        (1.0005, "100.1%"),
    ] {
        assert_eq!(quota_percent(ratio), expected);
    }
}

#[test]
fn desktop_defaults_and_layouts_preserve_legacy_settings() {
    let old: Settings = serde_json::from_value(json!({"minimal":false,"verbose":true})).unwrap();
    assert!(!old.minimal && old.verbose && !old.compact);
    assert!(old.smart_orb && old.group_quotas);
    assert!(!old.focus_mode && !old.shortcut && !old.notifications);
    assert_eq!(old.sort, RailSort::Manual);
    assert_eq!(
        (old.edge, old.position, old.monitors),
        (Edge::Right, 50, Monitors::Primary)
    );
    let mut s = State::load(sample_store(100), 100);
    s.db.settings.compact = true;
    let layout = crate::anim::rail_layout(&s);
    assert_eq!(layout.width, 60.);
    s.db.settings.minimal = false;
    assert_eq!(crate::anim::rail_layout(&s).width, RAIL_WIDTH);
    s.db.settings.minimal = true;
    s.db.settings.compact = false;
    let minimal = crate::anim::rail_layout(&s);
    assert!(minimal.width > layout.width);
    assert!(minimal.row > layout.row);
    assert_eq!(minimal.lip, crate::anim::MINIMAL_LIP);
    assert_eq!(minimal.radius, crate::anim::MINIMAL_RADIUS);
}

#[test]
fn attached_card_reserves_space_only_for_available_insights() {
    let mut s = State::load(sample_store(100), 100);
    s.db.settings.minimal = false;
    let base = crate::anim::card_height(&s, 0);
    s.insights =
        json!({"rows":{"GPT-6.3 Astra":{"reset":"Resets in 1h","freshness":"Active 2m ago"}}});
    assert_eq!(crate::anim::card_height(&s, 0), base + 18.);
    assert_eq!(crate::anim::card_height(&s, 1), base);
    s.insights["rows"]["GPT-6.3 Astra"]["prediction"] = json!("Limit in ~34m");
    assert_eq!(crate::anim::card_height(&s, 0), base + 36.);

    // Minimal speech-bubble popover grows cleanly for dual quota bars and predictions.
    s.db.settings.minimal = true;
    let min_base = crate::anim::card_height(&s, 1);
    assert_eq!(crate::anim::card_height(&s, 0), min_base + 16.);
    s.db.live[1].imported = true;
    s.db.live[1].daily = 0.;
    s.db.live[1].token_cap = 0;
    s.db.live[1].account = Some(AccountWindow {
        used: 0.73,
        window: WindowKind::Session,
        reset: 20_000,
        valid_until: 20_000,
        fetched_at: 10_000,
        weekly: Some(0.07),
    });
    assert!(crate::anim::card_height(&s, 1) > min_base);
}
