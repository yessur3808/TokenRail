use crate::{
    anim::{Anim, HoverTarget, resting_size},
    model::*,
    state::*,
    storage,
    update::{Version, detect_app_bundle, parse_release, parse_sha256_for_asset},
    usage::{Usage, parse},
};
use serde_json::json;
use std::path::Path;

#[test]
fn recording_matches_today() {
    let mut s = State::load(Store::default(), 100);
    for (i, (pct, spent, left)) in [
        ("21%", "€0.58", "€2.19"),
        ("73%", "€2.44", "€0.89"),
        ("52%", "€2.60", "€2.39"),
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
    fields[0] = "4.25".into();
    s.apply(Some(1), &fields).unwrap();
    let data: Store = serde_json::from_str(&serde_json::to_string(&s.db).unwrap()).unwrap();
    assert_eq!(State::load(data, 101).db.demo[1].rates[0], 4.25);
}

#[test]
fn pin_survives_hover_and_exit_until_unpinned() {
    let mut s = State::load(Store::default(), 80);
    s.pin = Some(2);
    s.hover = Some(0);
    assert_eq!(s.open(), Some(0));
    s.hide();
    assert_eq!(s.open(), Some(2));
    s.pin = None;
    s.hide();
    assert_eq!(s.screen, Screen::Dot);
    for screen in [Screen::Sidebar, Screen::Costs, Screen::Edit(None)] {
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
    for i in 1..=4 {
        fields[0] = format!("Local {i}");
        s.apply(None, &fields).unwrap()
    }
    assert_eq!(s.visible(), 3..4);
    assert!(s.apply(None, &fields).is_err());
    s.change_page(1);
    assert_eq!(s.visible(), 0..3);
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
    assert_eq!(sum.percent(), "120%");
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
    let mut s = State::load(Store::default(), 100);
    let mut a = Anim::at_dot();
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, 19.0);

    // Dot -> Rail
    s.screen = Screen::Rail;
    a.sync(&s);
    assert!(!a.is_idle());
    assert_eq!(a.required_canvas(&s), (68.0, 374.0));

    let mut mid_widths = Vec::new();
    for step in 0..90 {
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
    assert!(mid_widths[0] > 20.0 && mid_widths[0] < 67.0);
    assert!(mid_widths[1] > mid_widths[0]);
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, 68.0);
    assert_eq!(a.effective_rail_alpha(), 1.0);
    assert_eq!(a.effective_dot_alpha(), 0.0);

    // Rail -> Settings
    s.screen = Screen::Sidebar;
    a.sync(&s);
    assert!(!a.is_idle());
    assert_eq!(a.required_canvas(&s), (360.0, 544.0));
    a.step(0.05);
    assert!(a.shell_w.value > 70.0 && a.shell_w.value < 355.0);
    // Settings content stays hidden until container expands past geometric threshold
    assert!(a.effective_settings_alpha() < 0.25);

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, 360.0);
    assert_eq!(a.effective_settings_alpha(), 1.0);

    // Settings -> Dot minimize and mid-flight interrupt back to Rail
    s.screen = Screen::Dot;
    a.sync(&s);
    for _ in 0..12 {
        a.step(1.0 / 120.0);
    }
    let mid_collapse = a.shell_w.value;
    assert!(mid_collapse < 355.0 && mid_collapse > 25.0);

    // Interrupt collapse mid-flight back to Rail
    s.screen = Screen::Rail;
    a.sync(&s);
    for _ in 0..140 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.shell_w.value, 68.0);
    assert_eq!(a.required_canvas(&s), resting_size(&s));
}

#[test]
fn hover_card_glides_between_slots_and_clears_when_closed() {
    let mut s = State::load(Store::default(), 100);
    let mut a = Anim::at_dot();
    s.screen = Screen::Rail;
    a.sync(&s);
    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }

    // Hover slot 0: snaps slot_y to 0 and slides card open
    s.hover = Some(0);
    a.sync(&s);
    assert_eq!(a.card_slot_y.value, 0.0);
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
    assert!(a.card_slot_y.value > 10.0 && a.card_slot_y.value < 170.0);
    assert!(a.card_swap.value > 0.0 && a.card_swap.value < 1.0);

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.card_slot_y.value, 176.0);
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

    // Switch tab Sidebar -> Costs
    s.screen = Screen::Costs;
    a.sync(&s);
    assert_eq!(a.settings_prev, Some(Screen::Sidebar));
    assert_eq!(a.settings_curr, Screen::Costs);
    a.step(0.06);
    assert!(a.costs_tab_t.value > 0.05 && a.costs_tab_t.value < 0.95);

    for _ in 0..120 {
        if !a.step(1.0 / 120.0) {
            break;
        }
    }
    assert!(a.is_idle());
    assert_eq!(a.seg_pos[2].value, 2.0);
    assert_eq!(a.costs_tab_t.value, 1.0);
    assert_eq!(a.settings_prev, None);

    // Interactive hover micro-states animate and settle cleanly
    for target in [
        HoverTarget::Gear,
        HoverTarget::Close,
        HoverTarget::Save,
        HoverTarget::Currency,
        HoverTarget::Update,
        HoverTarget::CostRow(1),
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
