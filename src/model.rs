use crate::usage::{Usage, valid_name};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Source {
    #[default]
    Demo,
    Manual,
    Live,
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
    #[cfg(any(test, target_os = "macos"))]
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

    #[cfg(any(test, target_os = "macos"))]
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

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    pub source: Source,
    pub display: Display,
    pub period: Period,
    #[serde(default)]
    pub usd: bool,
    #[serde(default)]
    pub currency: Option<Currency>,
    /// Opt-in incremental auto-capture from local AI tools & models.
    #[serde(default)]
    pub auto_capture: bool,
    /// Show expanded hover cards, token splits, sparklines, and secondary rail metrics.
    #[serde(default)]
    pub verbose: bool,
}
impl Settings {
    pub fn currency(self) -> Currency {
        self.currency.unwrap_or(if self.usd {
            Currency::Usd
        } else {
            Currency::Eur
        })
    }

    #[cfg(any(test, target_os = "macos"))]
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

#[derive(Clone, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    pub daily: f64,
    pub token_cap: u64,
    pub rates: [f64; 4],
    pub days: BTreeMap<i32, Usage>,
    /// When true, the model stays tracked in Token costs & totals but is omitted from the rail.
    #[serde(default)]
    pub hidden: bool,
}
impl Model {
    pub fn new(name: String) -> Self {
        Self {
            name,
            daily: 0.,
            token_cap: 100_000,
            rates: [0.; 4],
            days: BTreeMap::new(),
            hidden: false,
        }
    }

    pub fn summary(&self, today: i32, period: Period) -> Summary {
        let days = period.days();
        let mut u = Usage::default();
        for (_, usage) in self.days.range(today - days + 1..=today) {
            u.add(*usage)
        }
        let [input, output, cached, write] = self.rates;
        let spent = u.cost
            + (u.input as f64 * input
                + u.output as f64 * output
                + u.cached as f64 * cached
                + u.write as f64 * write)
                / 1e6;
        let cache_saved = (u.cached as f64 * (input - cached).max(0.0)) / 1e6;
        Summary {
            spent,
            budget: self.daily * days as f64,
            tokens: u.tokens(),
            cap: self.token_cap * days as u64,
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
                sum.tokens as f64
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
            cur.tokens as f64
        };
        let mut prev_sum = 0.0;
        let mut active_days = 0;
        for ago in 1..=7 {
            let s = self.summary(today - ago, Period::Today);
            let v = if use_spend { s.spent } else { s.tokens as f64 };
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
    pub spent: f64,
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
    #[cfg(any(test, target_os = "macos"))]
    pub fn add(&mut self, other: Summary) {
        self.spent += other.spent;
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

    pub fn fraction(self) -> f64 {
        if self.budget > 0. {
            self.spent / self.budget
        } else if self.cap > 0 {
            self.tokens as f64 / self.cap as f64
        } else {
            0.
        }
    }

    pub fn cache_hit_rate(self) -> Option<f64> {
        let prompt_total = self.input + self.cached;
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

    /// Compact, single-line highest-signal telemetry caption for hover cards.
    #[cfg(any(test, target_os = "macos"))]
    pub fn card_caption(self, prefs: Settings, period: Period, day_progress: f64) -> String {
        if let Some(tps) = self.tok_per_sec() {
            return if self.calls > 0 {
                format!("{tps:.0} tok/s · {} calls", self.calls)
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
                return format!("{pct}% cached · {} calls", self.calls);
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
                format!("{pct}% think · {} calls", self.calls)
            } else {
                format!("{pct}% thinking tokens")
            };
        }
        if self.calls > 0 {
            if self.spent > 0.0 {
                return format!(
                    "{} calls · {}/call",
                    self.calls,
                    prefs.money(self.spent / self.calls as f64)
                );
            }
            return format!(
                "{} calls · {} in / {} out",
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
        if self.budget == 0. && self.tokens == 0 && self.spent > 0. {
            return "—".into();
        }
        let pct = self.fraction() * 100.;
        if pct > 999. {
            "999%+".into()
        } else {
            format!("{pct:.0}%")
        }
    }
    #[cfg(any(test, target_os = "macos"))]
    pub fn left(self, s: Settings) -> String {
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
    pub settings: Settings,
    pub demo_rates: Option<[[f64; 4]; 3]>,
    pub manual: Vec<Model>,
    pub live: Vec<Model>,
    /// Models the user explicitly deleted so local discovery does not re-add them.
    #[serde(default)]
    pub dismissed: Vec<String>,
    #[cfg(any(test, target_os = "macos"))]
    #[serde(skip)]
    pub demo: Vec<Model>,
}
impl Store {
    // Ledgers written before 0.5 had no visibility settings.
    pub fn limit_rail(&mut self) {
        for group in [&mut self.live, &mut self.manual] {
            for model in group.iter_mut().filter(|m| !m.hidden).skip(MAX_RAIL) {
                model.hidden = true;
            }
        }
    }

    fn add_live(&mut self, name: String) {
        let mut model = Model::new(name);
        model.hidden = self.live.iter().filter(|m| !m.hidden).count() >= MAX_RAIL;
        self.live.push(model);
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn models(&self) -> &[Model] {
        match self.settings.source {
            Source::Manual => &self.manual,
            Source::Live => &self.live,
            Source::Demo => &self.demo,
        }
    }
    #[cfg(any(test, target_os = "macos"))]
    pub fn models_mut(&mut self) -> &mut Vec<Model> {
        match self.settings.source {
            Source::Manual => &mut self.manual,
            Source::Live => &mut self.live,
            Source::Demo => &mut self.demo,
        }
    }
    #[cfg(any(test, target_os = "macos"))]
    pub fn examples(&mut self, today: i32) {
        self.demo.clear();
        // Keep exact demo totals (€0.58 / €2.44 / €2.60) while showcasing cache savings & calls.
        for (name, daily, input, cached, output, calls, reasoning) in [
            ("GPT-6.3 Astra", 2.77, 20000, 40000, 10000, 14, 2400),
            ("Claude Sonnet 5.5", 3.33, 60000, 140000, 50000, 31, 8500),
            ("Decider v1.3", 4.99, 78000, 120000, 50000, 22, 14000),
        ] {
            let mut m = Model::new(name.into());
            m.daily = daily;
            m.rates = self
                .demo_rates
                .map(|r| r[self.demo.len()])
                .unwrap_or([10., 34., 1., 12.5]);
            for ago in 0..30 {
                let factor = if ago == 0 {
                    100
                } else {
                    20 + ((ago as u64 * 47) % 95)
                };
                m.days.insert(
                    today - ago,
                    Usage {
                        input: input * factor / 100,
                        output: output * factor / 100,
                        cached: cached * factor / 100,
                        calls: (calls * factor / 100).max(1),
                        reasoning: reasoning * factor / 100,
                        ..Usage::default()
                    },
                );
            }
            self.demo.push(m);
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
        let index = self
            .live
            .iter()
            .position(|m| m.name == name)
            .unwrap_or(self.live.len());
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
