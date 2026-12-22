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
}
impl Model {
    pub fn new(name: String) -> Self {
        Self {
            name,
            daily: 0.,
            token_cap: 100_000,
            rates: [0.; 4],
            days: BTreeMap::new(),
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
        Summary {
            spent,
            budget: self.daily * days as f64,
            tokens: u.tokens(),
            cap: self.token_cap * days as u64,
        }
    }
}
#[derive(Default, Clone, Copy)]
pub struct Summary {
    pub spent: f64,
    pub budget: f64,
    pub tokens: u64,
    pub cap: u64,
}
impl Summary {
    pub fn fraction(self) -> f64 {
        if self.budget > 0. {
            self.spent / self.budget
        } else if self.cap > 0 {
            self.tokens as f64 / self.cap as f64
        } else {
            0.
        }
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

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Store {
    pub settings: Settings,
    pub demo_rates: Option<[[f64; 4]; 3]>,
    pub manual: Vec<Model>,
    pub live: Vec<Model>,
    #[cfg(any(test, target_os = "macos"))]
    #[serde(skip)]
    pub demo: Vec<Model>,
}
impl Store {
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
        for (name, daily, input, output) in [
            ("GPT-6.3 Astra", 2.77, 24000, 10000),
            ("Claude Sonnet 5.5", 3.33, 74000, 50000),
            ("Decider v1.3", 4.99, 90000, 50000),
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
                        ..Usage::default()
                    },
                );
            }
            self.demo.push(m);
        }
    }
    pub fn record(&mut self, today: i32, name: String, usage: Usage) -> Result<(), String> {
        valid_name(&name)?;
        let index = self
            .live
            .iter()
            .position(|m| m.name == name)
            .unwrap_or(self.live.len());
        if index == self.live.len() {
            if index >= 128 {
                return Err("Live feed full. Remove unused models in Token costs.".into());
            }
            self.live.push(Model::new(name));
        }
        let model = &mut self.live[index];
        model.days.retain(|day, _| *day > today - 30);
        let u = model.days.entry(today).or_default();
        if u.tokens() > 1_000_000_000_000_000 || u.cost > 1e15 {
            return Err("Daily usage limit exceeded".into());
        }
        u.add(usage);
        Ok(())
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
            self.live.push(Model::new(name.into()));
        }
        let model = self.live.iter_mut().find(|m| m.name == name).unwrap();
        model.daily = budget;
        model.days.retain(|day, _| *day > today - 30);
        model.days.extend(totals);
        Ok(())
    }
}
