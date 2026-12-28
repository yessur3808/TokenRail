use crate::usage::{Usage, valid_name};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Clone, Copy, PartialEq, Serialize, Debug)]
pub enum Source {
    #[default]
    Live,
    Manual,
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "Manual" => Ok(Self::Manual),
            // Legacy configs saved before 0.6 may still say "Demo"; migrate cleanly to Live.
            "Live" | "Demo" => Ok(Self::Live),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &["Live", "Manual"],
            )),
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Display {
    #[default]
    Percent,
    Money,
    Tokens,
}
#[derive(Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Period {
    #[default]
    Today,
    Week,
    Month,
}
impl Period {
    pub fn days(self) -> i32 {
        match self {
            Self::Today => 1,
            Self::Week => 7,
            Self::Month => 30,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    #[default]
    Eur,
    Usd,
    Gbp,
    Hkd,
    Sgd,
    Egp,
    Jpy,
    Cny,
    Cad,
    Aud,
    Nzd,
    Chf,
    Inr,
    Krw,
    Twd,
    Aed,
    Sar,
    Brl,
    Mxn,
    Sek,
    Nok,
    Pln,
    Try,
    Thb,
    Zar,
}

impl Currency {
    pub const ALL: &'static [Self] = &[
        Self::Eur,
        Self::Usd,
        Self::Gbp,
        Self::Hkd,
        Self::Sgd,
        Self::Egp,
        Self::Jpy,
        Self::Cny,
        Self::Cad,
        Self::Aud,
        Self::Nzd,
        Self::Chf,
        Self::Inr,
        Self::Krw,
        Self::Twd,
        Self::Aed,
        Self::Sar,
        Self::Brl,
        Self::Mxn,
        Self::Sek,
        Self::Nok,
        Self::Pln,
        Self::Try,
        Self::Thb,
        Self::Zar,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::Eur => "EUR",
            Self::Usd => "USD",
            Self::Gbp => "GBP",
            Self::Hkd => "HKD",
            Self::Sgd => "SGD",
            Self::Egp => "EGP",
            Self::Jpy => "JPY",
            Self::Cny => "CNY",
            Self::Cad => "CAD",
            Self::Aud => "AUD",
            Self::Nzd => "NZD",
            Self::Chf => "CHF",
            Self::Inr => "INR",
            Self::Krw => "KRW",
            Self::Twd => "TWD",
            Self::Aed => "AED",
            Self::Sar => "SAR",
            Self::Brl => "BRL",
            Self::Mxn => "MXN",
            Self::Sek => "SEK",
            Self::Nok => "NOK",
            Self::Pln => "PLN",
            Self::Try => "TRY",
            Self::Thb => "THB",
            Self::Zar => "ZAR",
        }
    }

    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Eur => "€",
            Self::Usd => "$",
            Self::Gbp => "£",
            Self::Hkd => "HK$",
            Self::Sgd => "S$",
            Self::Egp => "E£",
            Self::Jpy => "¥",
            Self::Cny => "CN¥",
            Self::Cad => "C$",
            Self::Aud => "A$",
            Self::Nzd => "NZ$",
            Self::Chf => "CHF ",
            Self::Inr => "₹",
            Self::Krw => "₩",
            Self::Twd => "NT$",
            Self::Aed => "AED ",
            Self::Sar => "SAR ",
            Self::Brl => "R$",
            Self::Mxn => "MX$",
            Self::Sek => "kr",
            Self::Nok => "kr",
            Self::Pln => "zł",
            Self::Try => "₺",
            Self::Thb => "฿",
            Self::Zar => "R",
        }
    }

    #[cfg(any(test, target_os = "macos"))]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Eur => "Euro",
            Self::Usd => "US Dollar",
            Self::Gbp => "British Pound",
            Self::Hkd => "Hong Kong Dollar",
            Self::Sgd => "Singapore Dollar",
            Self::Egp => "Egyptian Pound",
            Self::Jpy => "Japanese Yen",
            Self::Cny => "Chinese Yuan",
            Self::Cad => "Canadian Dollar",
            Self::Aud => "Australian Dollar",
            Self::Nzd => "New Zealand Dollar",
            Self::Chf => "Swiss Franc",
            Self::Inr => "Indian Rupee",
            Self::Krw => "South Korean Won",
            Self::Twd => "New Taiwan Dollar",
            Self::Aed => "UAE Dirham",
            Self::Sar => "Saudi Riyal",
            Self::Brl => "Brazilian Real",
            Self::Mxn => "Mexican Peso",
            Self::Sek => "Swedish Krona",
            Self::Nok => "Norwegian Krone",
            Self::Pln => "Polish Zloty",
            Self::Try => "Turkish Lira",
            Self::Thb => "Thai Baht",
            Self::Zar => "South African Rand",
        }
    }

    pub const fn zero_decimal(self) -> bool {
        matches!(self, Self::Jpy | Self::Krw | Self::Twd)
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn menu_label(self) -> String {
        format!(
            "{}  {} — {}",
            self.symbol().trim(),
            self.code(),
            self.name()
        )
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum Tint {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Appearance {
    pub tint: Tint,
    pub colored_icons: bool,
    pub glass: bool,
    pub transparency: u8,
    pub blur: u8,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            tint: Tint::System,
            colored_icons: false,
            glass: true,
            transparency: 55,
            blur: 80,
        }
    }
}
impl Appearance {
    #[cfg(any(test, target_os = "macos"))]
    pub fn opacity(self) -> f64 {
        if self.glass {
            1.0 - f64::from(self.transparency.min(80)) / 100.0
        } else {
            1.0
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RailSort {
    #[default]
    Manual,
    Recent,
    Urgent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    #[default]
    Right,
    Left,
    Top,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Monitors {
    #[default]
    Primary,
    Follow,
    Preferred,
    All,
}

fn center_position() -> u8 {
    50
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub display: Display,
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub usd: bool,
    #[serde(default)]
    pub currency: Option<Currency>,
    /// Automatic event-driven log capture from supported local AI agents & local models.
    #[serde(default = "default_true")]
    pub auto_capture: bool,
    /// Show expanded hover cards, token splits, sparklines, and secondary rail metrics.
    #[serde(default)]
    pub verbose: bool,
    /// Compact icon and value rows. Hover details remain independently configurable.
    #[serde(default = "default_true")]
    pub minimal: bool,
    #[serde(default)]
    pub compact: bool,
    #[serde(default = "default_true")]
    pub group_quotas: bool,
    #[serde(default)]
    pub sort: RailSort,
    #[serde(default)]
    pub notifications: bool,
    #[serde(default = "default_true")]
    pub smart_orb: bool,
    #[serde(default)]
    pub edge: Edge,
    #[serde(default = "center_position")]
    pub position: u8,
    #[serde(default)]
    pub monitors: Monitors,
    #[serde(default)]
    pub monitor_id: u32,
    #[serde(default)]
    pub focus_mode: bool,
    #[serde(default)]
    pub shortcut: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            source: Source::Live,
            display: Display::Percent,
            period: Period::Today,
            usd: false,
            currency: None,
            auto_capture: true,
            verbose: false,
            minimal: true,
            compact: false,
            group_quotas: true,
            sort: RailSort::Manual,
            notifications: false,
            smart_orb: true,
            edge: Edge::Right,
            position: center_position(),
            monitors: Monitors::Primary,
            monitor_id: 0,
            focus_mode: false,
            shortcut: false,
        }
    }
}
impl Settings {
    pub fn currency(self) -> Currency {
        self.currency.unwrap_or(if self.usd {
            Currency::Usd
        } else {
            Currency::Eur
        })
    }

    pub fn set_currency(&mut self, currency: Currency) {
        self.currency = Some(currency);
        self.usd = currency == Currency::Usd;
    }

    pub fn money(self, amount: f64) -> String {
        let cur = self.currency();
        let symbol = cur.symbol();
        if cur.zero_decimal() {
            if amount > 0. && amount < 0.5 {
                format!("<{symbol}1")
            } else if amount >= 10000. {
                format!("{symbol}{}", compact(amount.round() as u64))
            } else {
                format!("{symbol}{}", amount.round() as u64)
            }
        } else if amount > 0. && amount < 0.005 {
            format!("<{symbol}0.01")
        } else if amount >= 10000. {
            format!("{symbol}{}", compact(amount.round() as u64))
        } else {
            format!("{symbol}{amount:.2}")
        }
    }
}
pub fn compact(n: u64) -> String {
    for (unit, scale) in [
        ("T", 1_000_000_000_000),
        ("B", 1_000_000_000),
        ("M", 1_000_000),
        ("k", 1_000),
    ] {
        if n >= scale {
            return format!("{:.1}{unit}", n as f64 / scale as f64);
        }
    }
    n.to_string()
}

/// Keep more significant digits on the rail than in narrow table cells.
/// Promote rounded values (999.99k -> 1M) without ever showing "1000k".
pub fn rail_tokens(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    for (unit, scale) in [("T", 1e12), ("B", 1e9), ("M", 1e6), ("k", 1e3)] {
        let value = n as f64 / scale;
        if value >= 0.99995 {
            let digits = if value < 10. { 2 } else { 1 };
            let count = format!("{value:.digits$}");
            return format!(
                "{}{unit}",
                count.trim_end_matches('0').trim_end_matches('.')
            );
        }
    }
    n.to_string()
}

#[cfg(any(test, target_os = "macos"))]
pub fn exact_tokens(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A provider limit is shared by models on the account. It is independent of
/// the selected token-history period and must never be summed across models.
#[derive(Clone, Copy, Deserialize, Debug)]
pub struct AccountWindow {
    pub used: f64,
    pub window: WindowKind,
    pub reset: i64,
    pub valid_until: i64,
    #[serde(default)]
    pub fetched_at: i64,
    pub weekly: Option<f64>,
}
#[derive(Clone, Copy, Deserialize, Debug)]
pub enum WindowKind {
    Week,
    Session,
    Cursor,
    Other,
    Grok,
}
impl AccountWindow {
    pub fn fresh(self, now: i64) -> bool {
        self.fetched_at <= now
            && self.fetched_at > now - 900
            && self.reset > now
            && self.valid_until > now
            && (0.0..=1.0).contains(&self.used)
    }
    pub fn retain_as_history(self, now: i64) -> bool {
        self.fetched_at > now - 86400
            && self.fetched_at <= now
            && self.reset > now
            && !self.fresh(now)
            && (0.0..=1.0).contains(&self.used)
    }
    pub fn historical_label(self) -> String {
        format!(
            "Cached {} {} · {}",
            self.label().to_lowercase(),
            quota_percent(self.used),
            Self::date_label(self.fetched_at)
        )
    }
    pub fn label(self) -> &'static str {
        match self.window {
            WindowKind::Week => "Week",
            WindowKind::Session => "Session",
            WindowKind::Cursor => "Cursor",
            WindowKind::Other => "Other",
            WindowKind::Grok => "Grok",
        }
    }
    pub fn reset_label(self) -> String {
        Self::date_label(self.reset)
    }
    fn date_label(timestamp: i64) -> String {
        let t = timestamp as libc::time_t;
        unsafe {
            let mut out: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&t, &mut out).is_null() {
                return String::new();
            }
            format!(
                "{} {} at {:02}:{:02}",
                [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec"
                ][out.tm_mon as usize],
                out.tm_mday,
                out.tm_hour,
                out.tm_min
            )
        }
    }
}
pub fn quota_percent(x: f64) -> String {
    if (x - 1.).abs() <= 4. * f64::EPSILON {
        return "100%".into();
    }
    if x > 0. && x < 0.001 {
        return "<0.1%".into();
    }
    // Rounding must not claim a limit was reached or hide an overage.
    if (0.9995..1.).contains(&x) {
        return ">99.9%".into();
    }
    if x > 1. && x < 1.0005 {
        return ">100%".into();
    }
    let tenths = (x * 1000.).round() as u64;
    if tenths.is_multiple_of(10) {
        format!("{}%", tenths / 10)
    } else {
        format!("{}.{}%", tenths / 10, tenths % 10)
    }
}

/// A temporary API-equivalent quote in the selected display currency.
/// Never serialize it over the user's editable rates.
#[derive(Clone)]
pub struct AutoPrice {
    pub rates: [f64; 4],
    pub adjustments: BTreeMap<i32, f64>,
    pub checked: i64,
    pub expires: i64,
    pub known: [bool; 4],
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    pub daily: f64,
    pub token_cap: u64,
    pub rates: [f64; 4],
    #[serde(skip)]
    pub auto_price: Option<AutoPrice>,
    #[serde(skip)]
    pub snapshot_quota: bool,
    pub days: BTreeMap<i32, Usage>,
    /// Unix seconds of the latest observed usage, independent of quota refreshes.
    #[serde(default)]
    pub last_activity: i64,
    /// Missing on legacy and newly imported rows. A saved choice always
    /// survives temporary overflow when shared account windows expire.
    #[serde(default, rename = "hidden", skip_serializing_if = "Option::is_none")]
    saved_hidden: Option<bool>,
    // Refreshed from the companion file, never persisted into usage.json.
    #[serde(skip)]
    pub imported: bool,
    #[serde(skip)]
    pub account: Option<AccountWindow>,
    // Historical readings are display-only. They never feed summaries or rings.
    #[serde(skip)]
    pub last_account: Option<AccountWindow>,
}
impl Model {
    pub fn hidden(&self) -> bool {
        self.saved_hidden.unwrap_or(false)
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.saved_hidden = Some(hidden);
    }

    // Day-only backfills and legacy ledgers can still be sorted without
    // pretending that the import time was the time of a request.
    pub fn recent_key(&self) -> (i32, i64) {
        let day = self
            .days
            .iter()
            .rev()
            .find_map(|(&day, u)| (*u != Usage::default()).then_some(day))
            .unwrap_or_else(|| crate::storage::day_from_unix(self.last_activity));
        (day, self.last_activity)
    }

    fn managed(&self) -> bool {
        self.imported && self.daily == 0. && self.token_cap == 0
    }

    /// Antigravity records reasoning modes as suffixes on Gemini IDs.
    /// Preserve the exact ledger rows, especially for independently priced modes.
    pub fn antigravity_model(&self) -> Option<&str> {
        if !self.managed() {
            return None;
        }
        let id = self.name.strip_prefix("Antigravity · ")?;
        if id.starts_with("gemini-")
            && let Some((base, "low" | "medium" | "high" | "xhigh")) = id.rsplit_once('-')
        {
            return Some(base);
        }
        Some(id)
    }

    pub fn quota_provider(&self) -> Option<&str> {
        if !self.managed() || self.account.is_none() {
            return None;
        }
        let (provider, _) = self.name.split_once(" · ")?;
        (!provider.is_empty()).then_some(provider)
    }

    pub fn shares_rail(&self, other: &Model, group_quotas: bool) -> bool {
        if let Some(base) = self.antigravity_model() {
            return other.antigravity_model() == Some(base);
        }
        // The helper copies one account reading to each model. Never group
        // by provider or percentage alone, or by a stale historical reading.
        let (true, Some(a), Some(b), Some(provider)) = (
            group_quotas,
            self.account,
            other.account,
            self.quota_provider(),
        ) else {
            return false;
        };
        other.quota_provider() == Some(provider)
            && std::mem::discriminant(&a.window) == std::mem::discriminant(&b.window)
            && a.used == b.used
            && a.reset == b.reset
            && a.fetched_at == b.fetched_at
            && a.valid_until == b.valid_until
            && a.weekly == b.weekly
    }

    pub fn joins_visible_model(&self, others: &[Model], group_quotas: bool) -> bool {
        self.managed()
            && others
                .iter()
                .any(|m| !m.hidden() && self.shares_rail(m, group_quotas))
    }

    /// Presentation only. Keep the ledger ID intact for matching and editing.
    pub fn display_labels(&self) -> (String, String) {
        let Some((agent, id)) = self.name.split_once(" · ") else {
            return (self.name.clone(), String::new());
        };
        if !self.imported {
            return (id.into(), agent.into());
        }
        let mut source = agent.to_string();
        let mut parts: Vec<_> = id.split('-').collect();
        if id.starts_with("gemini-")
            && matches!(parts.last(), Some(&"low" | &"medium" | &"high" | &"xhigh"))
        {
            let mode = parts.pop().unwrap();
            source.push_str(&format!(" · {}{}", mode[..1].to_uppercase(), &mode[1..]));
        }
        if id.starts_with("claude-") && parts.len() >= 3 {
            parts.remove(0);
        }
        if agent == "Cursor" && matches!(id, "auto" | "default") {
            return ("Auto".into(), source);
        }
        if agent == "Codex" && id == "codex-auto-review" {
            return ("Auto-review".into(), source);
        }
        let mut title = String::new();
        let mut prev = "";
        for part in parts.into_iter().filter(|p| !p.is_empty()) {
            if !title.is_empty() {
                let sep = if prev == "gpt" {
                    '-'
                } else if prev.len() == 1
                    && part.len() == 1
                    && prev.parse::<u8>().is_ok()
                    && part.parse::<u8>().is_ok()
                {
                    '.'
                } else {
                    ' '
                };
                title.push(sep);
            }
            if part == "gpt" {
                title.push_str("GPT");
            } else {
                let mut chars = part.chars();
                title.extend(chars.next().unwrap().to_uppercase());
                title.push_str(chars.as_str());
            }
            prev = part;
        }
        if title.is_empty() {
            title = id.into();
        }
        (title, source)
    }

    pub fn new(name: String) -> Self {
        Self {
            name,
            daily: 0.,
            token_cap: 100_000,
            rates: [0.; 4],
            auto_price: None,
            snapshot_quota: false,
            days: BTreeMap::new(),
            last_activity: 0,
            saved_hidden: None,
            imported: false,
            account: None,
            last_account: None,
        }
    }

    pub fn quote(&self) -> Option<&AutoPrice> {
        self.auto_price.as_ref().filter(|_| self.rates == [0.; 4])
    }

    pub fn effective_rates(&self) -> [f64; 4] {
        self.quote().map_or(self.rates, |q| q.rates)
    }

    pub fn summary(&self, today: i32, period: Period) -> Summary {
        let days = period.days();
        let mut u = Usage::default();
        for (_, usage) in self.days.range(today - days + 1..=today) {
            u.add(*usage)
        }
        let [input, output, cached, write] = self.effective_rates();
        let quote = self.quote();
        let premium = quote.map_or(0., |q| {
            q.adjustments
                .range(today - days + 1..=today)
                .map(|(_, charge)| *charge)
                .sum::<f64>()
        });
        let unpriced = self.imported
            && self.rates == [0.; 4]
            && [u.input, u.output, u.cached, u.write]
                .iter()
                .enumerate()
                .any(|(i, &n)| n > 0 && quote.is_none_or(|q| !q.known[i]));
        let spent = u.cost
            + premium
            + (u.input as f64 * input
                + u.output as f64 * output
                + u.cached as f64 * cached
                + u.write as f64 * write)
                / 1e6;
        let cache_saved = (u.cached as f64 * (input - cached).max(0.0)) / 1e6;
        let managed = self.managed();
        Summary {
            managed,
            account: if managed { self.account } else { None },
            spent,
            estimated: quote.is_some() && spent > u.cost,
            unpriced,
            budget: self.daily * days as f64,
            tokens: u.tokens(),
            cap: if managed {
                0
            } else {
                self.token_cap * days as u64
            },
            input: u.input,
            output: u.output,
            cached: u.cached,
            write: u.write,
            calls: u.calls,
            reasoning: u.reasoning,
            timed_tokens: u.timed_tokens,
            eval_ms: u.eval_ms,
            cache_saved,
        }
    }

    /// Last 7 calendar days' normalized usage (`0.0..=1.0`) for micro sparklines.
    #[cfg(any(test, target_os = "macos"))]
    pub fn sparkline(&self, today: i32) -> [f64; 7] {
        let mut raw = [0.0_f64; 7];
        let mut peak = 0.0_f64;
        for (i, slot) in raw.iter_mut().enumerate() {
            let d = today - (6 - i as i32);
            let sum = self.summary(d, Period::Today);
            let v = if self.daily > 0.0 || sum.spent > 0.0 {
                sum.spent
            } else {
                sum.headline() as f64
            };
            *slot = v;
            if v > peak {
                peak = v;
            }
        }
        if peak > 0.0 {
            for v in &mut raw {
                *v = (*v / peak).clamp(0.0, 1.0);
            }
        }
        raw
    }

    /// Percentage delta of today's spend (or tokens) versus the prior 7-day average.
    #[cfg(any(test, target_os = "macos"))]
    pub fn trend_vs_week(&self, today: i32) -> Option<f64> {
        let cur = self.summary(today, Period::Today);
        let use_spend = self.daily > 0.0 || cur.spent > 0.0;
        let today_val = if use_spend {
            cur.spent
        } else {
            cur.headline() as f64
        };
        let mut prev_sum = 0.0;
        let mut active_days = 0;
        for ago in 1..=7 {
            let s = self.summary(today - ago, Period::Today);
            let v = if use_spend {
                s.spent
            } else {
                s.headline() as f64
            };
            if v > 0.0 {
                prev_sum += v;
                active_days += 1;
            }
        }
        if active_days == 0 {
            return None;
        }
        let avg = prev_sum / active_days as f64;
        if avg <= 1e-9 {
            return None;
        }
        Some((today_val - avg) / avg)
    }
}
#[derive(Default, Clone, Copy)]
pub struct Summary {
    pub managed: bool,
    pub account: Option<AccountWindow>,
    pub spent: f64,
    pub estimated: bool,
    pub unpriced: bool,
    pub budget: f64,
    pub tokens: u64,
    pub cap: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub write: u64,
    pub calls: u64,
    pub reasoning: u64,
    pub timed_tokens: u64,
    pub eval_ms: u64,
    pub cache_saved: f64,
}
impl Summary {
    pub fn add(&mut self, other: Summary) {
        self.managed |= other.managed;
        self.account = None;
        self.spent += other.spent;
        self.estimated |= other.estimated;
        self.unpriced |= other.unpriced;
        self.budget += other.budget;
        self.tokens += other.tokens;
        self.cap += other.cap;
        self.input += other.input;
        self.output += other.output;
        self.cached += other.cached;
        self.write += other.write;
        self.calls += other.calls;
        self.reasoning += other.reasoning;
        self.timed_tokens += other.timed_tokens;
        self.eval_ms += other.eval_ms;
        self.cache_saved += other.cache_saved;
    }

    pub fn headline(self) -> u64 {
        if self.managed {
            self.tokens.saturating_sub(self.cached)
        } else {
            self.tokens
        }
    }
    pub fn use_token_fallback(self) -> bool {
        self.managed && self.account.is_none()
    }
    /// None means there is no denominator. A real zero still has a meter.
    pub fn limit_label(self) -> Option<&'static str> {
        if self.managed {
            return self.account.map(|q| match q.window {
                WindowKind::Week => "Weekly",
                WindowKind::Session => "Session",
                _ => "Account",
            });
        }
        if self.budget > 0. {
            Some("Budget")
        } else if self.cap > 0 && !(self.tokens == 0 && self.spent > 0.) {
            Some("Cap")
        } else {
            None
        }
    }
    pub fn money_label(self, prefs: Settings) -> String {
        if self.unpriced && self.spent == 0. {
            return "—".into();
        }
        let prefix = if self.estimated { "≈" } else { "" };
        let suffix = if self.unpriced { "+" } else { "" };
        format!("{prefix}{}{suffix}", prefs.money(self.spent))
    }

    pub fn rail_readout(self, prefs: Settings) -> (String, String) {
        match prefs.display {
            Display::Percent if self.use_token_fallback() => {
                (rail_tokens(self.headline()), "Tokens".into())
            }
            Display::Percent => (
                self.percent(),
                self.limit_label().unwrap_or("No limit").into(),
            ),
            Display::Money if self.use_token_fallback() => (
                self.money_label(prefs),
                format!("{} tok", rail_tokens(self.headline())),
            ),
            Display::Money => (self.money_label(prefs), self.percent()),
            Display::Tokens => (
                rail_tokens(self.headline()),
                match prefs.period {
                    Period::Today => "Today",
                    Period::Week => "7 days",
                    Period::Month => "30 days",
                }
                .into(),
            ),
        }
    }
    pub fn quota_label(self) -> String {
        if let Some(q) = self.account {
            format!("{} {}", q.label(), self.percent())
        } else if self.managed {
            "No quota data".into()
        } else {
            self.percent()
        }
    }
    pub fn fraction(self) -> f64 {
        if self.managed {
            return self.account.map_or(0., |q| q.used);
        }
        if self.budget > 0. {
            self.spent / self.budget
        } else if self.cap > 0 {
            self.tokens as f64 / self.cap as f64
        } else {
            0.
        }
    }

    pub fn cache_hit_rate(self) -> Option<f64> {
        let prompt_total = self.input + self.write + self.cached;
        if self.cached > 0 && prompt_total > 0 {
            Some(self.cached as f64 / prompt_total as f64)
        } else {
            None
        }
    }

    pub fn tok_per_sec(self) -> Option<f64> {
        if self.timed_tokens > 0 && self.eval_ms >= 10 {
            Some(self.timed_tokens as f64 * 1000.0 / self.eval_ms as f64)
        } else {
            None
        }
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn reasoning_share(self) -> Option<f64> {
        if self.reasoning > 0 && self.output > 0 {
            Some((self.reasoning as f64 / self.output as f64).clamp(0.0, 1.0))
        } else {
            None
        }
    }

    /// Projected end-of-day spend given elapsed fraction of today (`day_progress`).
    #[cfg(any(test, target_os = "macos"))]
    pub fn projected_daily_spend(self, day_progress: f64) -> Option<f64> {
        if self.spent > 0.0 && day_progress >= 0.08 {
            Some(self.spent / day_progress)
        } else {
            None
        }
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn call_unit(self) -> &'static str {
        if self.calls == 1 { "call" } else { "calls" }
    }

    /// Compact, single-line highest-signal telemetry caption for hover cards.
    #[cfg(any(test, target_os = "macos"))]
    pub fn card_caption(self, prefs: Settings, period: Period, day_progress: f64) -> String {
        let unit = self.call_unit();
        if let Some(tps) = self.tok_per_sec() {
            return if self.calls > 0 {
                format!("{tps:.0} tok/s · {} {unit}", self.calls)
            } else {
                format!("{tps:.0} tok/s · {} out", compact(self.output))
            };
        }
        if let Some(hit) = self.cache_hit_rate() {
            let pct = (hit * 100.0).round() as u64;
            if self.cache_saved >= 0.005 {
                return format!("{pct}% cached · saved {}", prefs.money(self.cache_saved));
            }
            if self.calls > 0 {
                return format!("{pct}% cached · {} {unit}", self.calls);
            }
            return format!("{pct}% cached");
        }
        if period == Period::Today
            && self.budget > 0.0
            && let Some(pace) = self.projected_daily_spend(day_progress)
            && pace > self.budget * 0.85
        {
            return format!("Pace {}/d", prefs.money(pace));
        }
        if let Some(think) = self.reasoning_share()
            && think >= 0.05
        {
            let pct = (think * 100.0).round() as u64;
            return if self.calls > 0 {
                format!("{pct}% think · {} {unit}", self.calls)
            } else {
                format!("{pct}% thinking tokens")
            };
        }
        if self.calls > 0 {
            if self.spent > 0.0 {
                return format!(
                    "{} {unit} · {}/call",
                    self.calls,
                    prefs.money(self.spent / self.calls as f64)
                );
            }
            return format!(
                "{} {unit} · {} in / {} out",
                self.calls,
                compact(self.input),
                compact(self.output)
            );
        }
        if self.input > 0 || self.output > 0 {
            return format!("{} in · {} out", compact(self.input), compact(self.output));
        }
        String::new()
    }
    pub fn percent(self) -> String {
        if self.managed {
            return self
                .account
                .map_or_else(|| "—".into(), |q| quota_percent(q.used));
        }
        if self.limit_label().is_none() {
            return "—".into();
        }
        if self.fraction() > 9.99 {
            "999%+".into()
        } else {
            quota_percent(self.fraction())
        }
    }
    #[cfg(any(test, target_os = "macos"))]
    pub fn left(self, s: Settings) -> String {
        if self.managed {
            return self
                .account
                .map_or_else(|| "—".into(), |q| quota_percent(1. - q.used));
        }
        if self.budget > 0. {
            s.money((self.budget - self.spent).max(0.))
        } else {
            if self.tokens == 0 && self.spent > 0. {
                "—".into()
            } else {
                compact(self.cap.saturating_sub(self.tokens))
            }
        }
    }
}

pub const MAX_RAIL: usize = 8;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub manual: Vec<Model>,
    #[serde(default)]
    pub live: Vec<Model>,
    /// The signed-in Cursor catalog is separate from tracked usage and the 128-row limit.
    #[serde(skip)]
    pub cursor_models: Vec<Model>,
    /// Models the user explicitly deleted so local discovery does not re-add them.
    #[serde(default)]
    pub dismissed: Vec<String>,
}
pub fn rail_indices(models: &[Model], group_quotas: bool) -> impl Iterator<Item = usize> + '_ {
    models.iter().enumerate().filter_map(move |(i, m)| {
        (!m.hidden() && !m.joins_visible_model(&models[..i], group_quotas)).then_some(i)
    })
}

/// A selected model may have no physical slot while a shared quota is stale.
pub fn rail_overflow(models: &[Model], group: bool, index: usize) -> bool {
    let m = &models[index];
    !m.hidden()
        && !rail_indices(models, group)
            .take(MAX_RAIL)
            .any(|i| i == index || m.shares_rail(&models[i], group))
}

impl Store {
    pub fn live_index(&self, name: &str) -> Option<usize> {
        self.live.iter().position(|m| m.name == name)
    }

    // Only assign defaults to new rows. The rail itself limits the number
    // of displayed slots, independent of saved selections.
    pub fn default_visibility(&mut self) {
        self.reserve_slots(self.live.len());
    }

    pub fn reserve_slots(&mut self, draft_len: usize) {
        for (group, known) in [(&mut self.live, draft_len), (&mut self.manual, usize::MAX)] {
            let mut count = 0;
            for i in 0..group.len() {
                let shared = group[i].joins_visible_model(&group[..i], self.settings.group_quotas);
                if group[i].saved_hidden.is_none() || (i >= known && !group[i].hidden()) {
                    group[i].set_hidden(!shared && count >= MAX_RAIL);
                }
                if !group[i].hidden() && !shared {
                    count += 1;
                }
            }
        }
    }

    fn add_live(&mut self, name: String) {
        let mut model = Model::new(name);
        model.set_hidden(rail_indices(&self.live, self.settings.group_quotas).count() >= MAX_RAIL);
        self.live.push(model);
    }

    pub fn models(&self) -> &[Model] {
        match self.settings.source {
            Source::Manual => &self.manual,
            Source::Live => &self.live,
        }
    }
    pub fn models_mut(&mut self) -> &mut Vec<Model> {
        match self.settings.source {
            Source::Manual => &mut self.manual,
            Source::Live => &mut self.live,
        }
    }
    pub fn record(&mut self, today: i32, name: String, usage: Usage) -> Result<(), String> {
        self.record_on(today, today, name, usage)
    }

    pub fn record_on(
        &mut self,
        today: i32,
        event_day: i32,
        name: String,
        usage: Usage,
    ) -> Result<(), String> {
        valid_name(&name)?;
        if event_day <= today - 30 || event_day > today + 1 {
            return Ok(());
        }
        let index = self.live_index(&name).unwrap_or(self.live.len());
        if index == self.live.len() {
            if index >= 128 {
                return Err("Live feed full. Remove unused models in Token costs.".into());
            }
            self.add_live(name);
        }
        let model = &mut self.live[index];
        model.days.retain(|day, _| *day > today - 30);
        let u = model.days.entry(event_day).or_default();
        if u.tokens() > 1_000_000_000_000_000 || u.cost > 1e15 {
            return Err("Daily usage limit exceeded".into());
        }
        u.add(usage);
        if event_day == today && usage != Usage::default() {
            model.last_activity = model.last_activity.max(crate::storage::now());
        }
        Ok(())
    }

    // Native Ollama replies can include or omit the default tag. Prefer an
    // exact existing ID so upgrades preserve previously tracked names and rates.
    pub fn match_ollama(&self, name: &mut String) {
        if self.live.iter().any(|m| m.name == *name) {
            return;
        }
        let base = name.strip_suffix(":latest").unwrap_or(name);
        if let Some(existing) = self
            .live
            .iter()
            .find(|m| m.name.strip_suffix(":latest").unwrap_or(&m.name) == base)
        {
            name.clone_from(&existing.name);
        }
    }

    pub fn can_discover(&self, name: &str) -> bool {
        valid_name(name).is_ok()
            && self.live.len() < 128
            && !self
                .live
                .iter()
                .map(|m| &m.name)
                .chain(&self.dismissed)
                .any(|id| id == name || id.strip_suffix(":latest") == Some(name))
    }

    pub fn ensure_discovered(&mut self, name: String) -> bool {
        if !self.can_discover(&name) {
            return false;
        }
        self.add_live(name);
        true
    }
}

impl Store {
    /// A Devin report contains daily snapshots, unlike the per-call deltas in record.
    pub fn devin(
        &mut self,
        today: i32,
        report: &serde_json::Value,
        rate: f64,
        budget: f64,
    ) -> Result<(), String> {
        if !(0.0..=1e9).contains(&rate) || !(0.0..=1e12).contains(&budget) || budget == 0. {
            return Err("Provide a nonnegative price per ACU and a positive daily budget".into());
        }
        let rows = report["consumption_by_date"]
            .as_array()
            .ok_or("Expected a Devin daily consumption report")?;
        let mut totals = BTreeMap::new();
        for row in rows {
            let seconds = row["date"]
                .as_i64()
                .filter(|t| (1_000_000_000..10_000_000_000).contains(t))
                .ok_or("Expected Unix seconds for Devin date")?;
            // Use the date of the billing day's 08:00 UTC boundary.
            let day = (seconds / 86400) as i32;
            let cost = row["acus"]
                .as_f64()
                .filter(|n| (0.0..=1e9).contains(n))
                .ok_or("Invalid ACU count")?
                * rate;
            if day > today - 30 && day <= today {
                totals.insert(
                    day,
                    Usage {
                        cost,
                        ..Usage::default()
                    },
                );
            }
        }
        if totals.is_empty() {
            return Err("No Devin dates in the last 30 days".into());
        }
        let name = "Devin · ACUs";
        if !self.live.iter().any(|m| m.name == name) {
            if self.live.len() >= 128 {
                return Err("Live feed full".into());
            }
            self.add_live(name.into());
        }
        let model = self.live.iter_mut().find(|m| m.name == name).unwrap();
        model.daily = budget;
        model.days.retain(|day, _| *day > today - 30);
        model.days.extend(totals);
        Ok(())
    }
}
