use crate::{
    model::*,
    usage::{Usage, valid_name},
};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Screen {
    Dot,
    #[default]
    Rail,
    Sidebar,
    Style,
    Models,
    Costs,
    Edit(Option<usize>),
}

#[derive(Clone, Default)]
pub struct State {
    pub db: Store,
    pub screen: Screen,
    pub hover: Option<usize>,
    pub pin: Option<usize>,
    /// Models and Token costs share a page so the same rows stay in view across tabs.
    pub costs_page: usize,
    pub cursor_filter: bool,
    #[cfg(target_os = "macos")]
    pub detail: bool,
    #[cfg(target_os = "macos")]
    pub error: String,
    pub day: i32,
    pub removals: Vec<String>,
    #[cfg(target_os = "macos")]
    pub confirm: bool,
    #[cfg(target_os = "macos")]
    pub active_agents: usize,
    #[cfg(target_os = "macos")]
    pub panel: crate::mac::SettingsPanel,
    #[cfg(target_os = "macos")]
    pub chart_spend: bool,
    #[cfg(target_os = "macos")]
    pub chart_day: Option<usize>,
    #[cfg(any(test, target_os = "macos"))]
    pub insights: serde_json::Value,
    #[cfg(target_os = "macos")]
    pub edit_return: Option<Screen>,
}

pub const COSTS_PER_PAGE: usize = 5;

impl State {
    pub fn load(mut db: Store, day: i32) -> Self {
        db.default_visibility();
        Self {
            db,
            day,
            #[cfg(target_os = "macos")]
            active_agents: crate::capture::active_agent_count(),
            ..Self::default()
        }
    }

    /// Keep slot ordering separate from the editable ledger. Stable ties use ledger order.
    pub fn rail_visible(&self) -> impl Iterator<Item = usize> + use<> {
        // Compute each sort key once, without heap allocations during animation.
        #[derive(Clone, Copy, Default)]
        struct Slot {
            index: usize,
            recent: (i32, i64),
            urgency: f64,
        }
        let prefs = self.db.settings;
        let mut slots = [Slot::default(); MAX_RAIL];
        let mut count = 0;
        for i in rail_indices(self.db.models(), prefs.group_quotas).take(MAX_RAIL) {
            let slot = &mut slots[count];
            slot.index = i;
            match prefs.sort {
                RailSort::Manual => {}
                RailSort::Recent => {
                    slot.recent = self.rail_members(i).map(Model::recent_key).max().unwrap();
                }
                RailSort::Urgent => {
                    let sum = self.rail_summary(i);
                    slot.urgency = if sum.limit_label().is_some() {
                        sum.fraction()
                    } else {
                        -1.
                    };
                }
            }
            count += 1;
        }
        if prefs.sort != RailSort::Manual {
            slots[..count].sort_by(|a, b| {
                b.recent
                    .cmp(&a.recent)
                    .then_with(|| b.urgency.total_cmp(&a.urgency))
            });
        }
        slots.into_iter().take(count).map(|s| s.index)
    }

    fn rail_members(&self, index: usize) -> impl Iterator<Item = &Model> {
        let models = self.db.models();
        let m = &models[index];
        let group = self.db.settings.group_quotas;
        let grouped = !m.hidden()
            && (m.antigravity_model().is_some() || (group && m.quota_provider().is_some()));
        let peers = if grouped { models } else { &[] };
        std::iter::once(m).chain(peers.iter().enumerate().filter_map(move |(i, other)| {
            (index != i && !other.hidden() && m.shares_rail(other, group)).then_some(other)
        }))
    }

    pub fn rail_name(&self, index: usize) -> String {
        let m = &self.db.models()[index];
        if m.antigravity_model().is_none()
            && self.db.settings.group_quotas
            && let Some(provider) = m.quota_provider()
        {
            let count = self.rail_members(index).count();
            if count > 1 {
                return format!("{provider} · {count} models");
            }
        }
        String::new()
    }

    /// Add visible usage, keeping the single shared quota. Ledger totals stay per model.
    pub fn rail_summary(&self, index: usize) -> Summary {
        let mut members = self.rail_members(index);
        let mut sum = members
            .next()
            .unwrap()
            .summary(self.day, self.db.settings.period);
        let account = sum.account;
        for other in members {
            sum.add(other.summary(self.day, self.db.settings.period));
        }
        sum.account = account;
        sum
    }

    pub fn browsing_cursor(&self) -> bool {
        self.screen == Screen::Models
            && self.cursor_filter
            && self.db.settings.source == Source::Live
    }

    fn list_len(&self) -> usize {
        if self.browsing_cursor() {
            self.db.cursor_models.len()
        } else {
            self.db.models().len()
        }
    }

    /// Resolve a displayed catalog row against the live draft by name, never by position.
    pub fn listed(&self, index: usize) -> (&Model, Option<usize>) {
        if !self.browsing_cursor() {
            return (&self.db.models()[index], Some(index));
        }
        let choice = &self.db.cursor_models[index];
        match self.db.live_index(&choice.name) {
            Some(i) => (&self.db.live[i], Some(i)),
            None => (choice, None),
        }
    }

    pub fn toggle_listed(&mut self, index: usize) -> Result<(), String> {
        if index >= self.list_len() {
            return Ok(());
        }
        let (model, tracked) = self.listed(index);
        if let Some(i) = tracked {
            return self.toggle_rail_visibility(i);
        }
        if self.db.live.len() >= 128 {
            return Err("Remove a tracked model first".into());
        }
        let model = model.clone();
        let i = self.db.live.len();
        self.db.live.push(model);
        if let Err(e) = self.toggle_rail_visibility(i) {
            self.db.live.pop();
            return Err(e);
        }
        self.removals.retain(|n| *n != self.db.live[i].name);
        Ok(())
    }

    pub fn costs_pages(&self) -> usize {
        self.list_len().div_ceil(COSTS_PER_PAGE).max(1)
    }

    pub fn change_page(&mut self, dir: isize) {
        self.costs_page =
            (self.costs_page as isize + dir).rem_euclid(self.costs_pages() as isize) as usize;
    }

    /// Index range of models shown on the active model list page (includes hidden models).
    pub fn visible(&self) -> std::ops::Range<usize> {
        let start = self.costs_page * COSTS_PER_PAGE;
        start..(start + COSTS_PER_PAGE).min(self.list_len())
    }

    /// Toggles whether model `index` appears on the Rail (enforcing the max-8 rail cap).
    pub fn toggle_rail_visibility(&mut self, index: usize) -> Result<(), String> {
        let visible_count = self.rail_visible().count();
        let group = self.db.settings.group_quotas;
        let models = self.db.models_mut();
        let Some(m) = models.get(index) else {
            return Ok(());
        };
        if m.hidden() {
            if visible_count >= MAX_RAIL && !m.joins_visible_model(models, group) {
                return Err(format!(
                    "Rail shows up to {MAX_RAIL} models — hide one first"
                ));
            }
            models[index].set_hidden(false);
        } else {
            models[index].set_hidden(true);
            if self.pin == Some(index) {
                self.pin = None;
            }
            if self.hover == Some(index) {
                self.hover = None;
            }
        }
        Ok(())
    }

    pub fn open(&self) -> Option<usize> {
        self.hover
            .or(self.pin)
            .filter(|&i| self.rail_visible().any(|idx| idx == i))
    }

    pub fn hide(&mut self) {
        self.hover = None;
        if self.screen == Screen::Rail && self.pin.is_none() {
            self.screen = Screen::Dot
        }
    }

    pub fn editor(&self, index: Option<usize>) -> Vec<(&'static str, String)> {
        let fresh = Model::new(String::new());
        let m = index.map(|i| &self.db.models()[i]).unwrap_or(&fresh);
        let u = m.days.get(&self.day).copied().unwrap_or_default();
        let mut fields = vec![];
        if index.is_none() {
            fields.push(("Model ID", m.name.clone()))
        }
        fields.push(("Daily spend limit", m.daily.to_string()));
        fields.push((
            if m.imported {
                "Tokens (0 = plan)"
            } else {
                "Daily token limit"
            },
            m.token_cap.to_string(),
        ));
        for (label, price) in [
            "Input / 1M",
            "Output / 1M",
            "Cache read / 1M",
            "Cache write / 1M",
        ]
        .into_iter()
        .zip(m.effective_rates())
        {
            fields.push((label, price.to_string()));
        }
        if self.db.settings.source == Source::Manual {
            fields.push(("Input today", u.input.to_string()));
            fields.push(("Output today", u.output.to_string()));
            fields.push(("Extra spend today", u.cost.to_string()));
        }
        fields
    }

    pub fn apply(&mut self, index: Option<usize>, fields: &[String]) -> Result<(), String> {
        let mut it = fields.iter().map(|s| s.trim());
        let source = self.db.settings.source;
        let group = self.db.settings.group_quotas;
        let visible_count = self.rail_visible().count();
        let models = self.db.models_mut();
        let mut m = match index {
            Some(i) => models[i].clone(),
            None => {
                let name = it.next().unwrap_or("");
                valid_name(name)?;
                if models.iter().any(|m| m.name == name) {
                    return Err("That model already exists".into());
                }
                if models.len() >= 128 {
                    return Err("Remove a model first".into());
                }
                let mut fresh = Model::new(name.into());
                if visible_count >= MAX_RAIL {
                    fresh.set_hidden(true);
                }
                fresh
            }
        };
        let mut number = |integer: bool| -> Result<f64, String> {
            let v = it
                .next()
                .unwrap_or("")
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| "Enter a number in each field")?;
            if !(0.0..=1e12).contains(&v) {
                return Err("Enter a nonnegative value up to 1 trillion".into());
            }
            if integer && v.fract() != 0. {
                return Err("Use whole numbers for tokens".into());
            }
            Ok(v)
        };
        m.daily = number(false)?;
        m.token_cap = number(true)? as u64;
        if m.daily == 0. && m.token_cap == 0 && !m.imported {
            return Err("Set a spend or token limit".into());
        }
        let mut rates = [0.; 4];
        for rate in &mut rates {
            *rate = number(false)?
        }
        // Opening the editor or changing only a cap must not pin today's catalog.
        if rates != m.effective_rates() {
            m.rates = rates;
        }
        if source == Source::Manual {
            m.days.retain(|d, _| *d > self.day - 30);
            let usage = Usage {
                input: number(true)? as u64,
                output: number(true)? as u64,
                cost: number(false)?,
                ..Usage::default()
            };
            let prior = m.days.insert(self.day, usage).unwrap_or_default();
            if usage != prior {
                m.last_activity = if usage == Usage::default() {
                    0
                } else {
                    crate::storage::now()
                };
            }
        }
        if let Some(i) = index {
            // A custom budget can split one mode into a separate rail row.
            let existing_slots = rail_indices(models, group).count();
            let previous = std::mem::replace(&mut models[i], m);
            if rail_indices(models, group).count() > MAX_RAIL.max(existing_slots) {
                models[i] = previous;
                return Err("Hide a model before setting a separate limit for this mode".into());
            }
        } else {
            self.removals.retain(|n| n != &m.name);
            let new_idx = models.len();
            self.costs_page = new_idx / COSTS_PER_PAGE;
            models.push(m);
        }
        Ok(())
    }

    // Merge preferences into the latest ledger under lock. A producer may have
    // submitted additional responses while the settings panel was open.
    pub fn save_into(&self, target: &mut Store) {
        target.settings = self.db.settings;
        target.manual.clone_from(&self.db.manual);
        for name in &self.removals {
            if !target.dismissed.contains(name) {
                target.dismissed.push(name.clone());
            }
        }
        target.live.retain(|m| !self.removals.contains(&m.name));
        for model in &self.db.live {
            target.dismissed.retain(|d| d != &model.name);
            if let Some(existing) = target.live.iter_mut().find(|m| m.name == model.name) {
                existing.daily = model.daily;
                existing.token_cap = model.token_cap;
                existing.rates = model.rates;
                existing.set_hidden(model.hidden());
            } else {
                target.live.push(model.clone())
            }
        }
        // Reserve selected rows before new arrivals. Count groups using the
        // latest quota readings, which can change while settings are open.
        target
            .live
            .sort_by_key(|m| self.db.live_index(&m.name).is_none());
        target.reserve_slots(self.db.live.len());
    }
}

#[cfg(test)]
mod rail_tests {
    use super::*;

    fn imported(name: &str, input: u64, at: i64) -> Model {
        let mut m = Model::new(name.into());
        m.imported = true;
        m.token_cap = 0;
        m.last_activity = at;
        m.account = Some(AccountWindow {
            used: 0.65,
            weekly: Some(0.45),
            window: WindowKind::Session,
            reset: 8000,
            fetched_at: 5000,
            valid_until: 5900,
        });
        m.days.insert(
            100,
            Usage {
                input,
                cached: input,
                ..Usage::default()
            },
        );
        m
    }

    #[test]
    fn saving_an_untouched_quote_keeps_rates_automatic() {
        let mut s = State::default();
        let mut m = imported("Codex · test", 10, 1);
        m.auto_price = Some(AutoPrice {
            rates: [1.25, 5., 0.1, 0.],
            adjustments: Default::default(),
            checked: 10,
            expires: 100,
            known: [true; 4],
        });
        s.db.live.push(m);
        let mut fields: Vec<_> = s.editor(Some(0)).into_iter().map(|(_, v)| v).collect();
        assert_eq!(fields[2], "1.25");
        fields[1] = "500".into();
        s.apply(Some(0), &fields).unwrap();
        assert_eq!(s.db.live[0].rates, [0.; 4]);
        fields[2] = "3".into();
        s.apply(Some(0), &fields).unwrap();
        assert!(s.db.live[0].quote().is_none());
        fields[2..6].fill("0".into());
        s.apply(Some(0), &fields).unwrap();
        assert_eq!(s.db.live[0].effective_rates()[0], 1.25);
    }

    #[test]
    fn antigravity_keeps_one_row_per_model_with_shared_quota() {
        let mut s = State {
            day: 100,
            ..Default::default()
        };
        s.db.settings.group_quotas = true;
        s.db.live = vec![
            imported("Antigravity · gemini-neon-high", 10, 5),
            imported("Antigravity · gemini-neon-xhigh", 20, 6),
            imported("Antigravity · gemini-carbon", 30, 7),
        ];
        assert_eq!(s.rail_visible().collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(s.rail_summary(0).input, 30);
        assert_eq!(s.rail_summary(0).account.unwrap().used, 0.65);
        assert!(s.rail_name(0).is_empty());
    }

    #[test]
    fn cursor_catalog_keeps_selection_stable_when_the_rail_is_full() {
        let mut s = State {
            screen: Screen::Models,
            cursor_filter: true,
            ..Default::default()
        };
        for i in 0..MAX_RAIL {
            s.db.live.push(Model::new(format!("manual-{i}")));
        }
        let mut choice = imported("Cursor · gemini-4-neon", 0, 0);
        choice.set_hidden(true);
        s.db.cursor_models.push(choice);
        assert!(s.toggle_listed(0).is_err());
        assert_eq!(s.db.live.len(), MAX_RAIL);
        assert!(s.listed(0).0.hidden());
        s.db.live[1].set_hidden(true);
        s.toggle_listed(0).unwrap();
        assert_eq!(s.listed(0).1, Some(MAX_RAIL));
        assert!(!s.listed(0).0.hidden());
        s.toggle_listed(0).unwrap();
        assert!(s.db.live[MAX_RAIL].hidden());
        assert!(!s.db.live[0].hidden());
        s.db.settings.source = Source::Manual;
        assert!(!s.browsing_cursor());
        assert!(s.visible().is_empty());
    }

    #[test]
    fn shared_limit_counts_visible_usage_once_and_respects_overrides() {
        let mut s = State {
            day: 100,
            ..State::default()
        };
        let mut first = imported("Codex · one", 10, 5);
        first.rates[0] = 1_000_000.;
        let mut second = imported("Codex · two", 20, 6);
        second.days.insert(
            97,
            Usage {
                output: 40,
                ..Usage::default()
            },
        );
        let mut hidden = imported("Codex · hidden", 30, 7);
        hidden.set_hidden(true);
        let mut different = imported("Codex · other", 50, 8);
        different.account.as_mut().unwrap().weekly = None;
        let mut capped = imported("Codex · capped", 60, 9);
        capped.token_cap = 100;
        let mut budget = imported("Codex · budget", 70, 10);
        budget.daily = 5.;
        s.db.live = vec![
            first,
            second,
            hidden,
            different,
            capped,
            budget,
            imported("Cursor · one", 10, 11),
        ];
        assert!(s.rail_visible().eq([0, 3, 4, 5, 6]));
        assert_eq!(s.rail_name(0), "Codex · 2 models");
        let sum = s.rail_summary(0);
        assert_eq!((sum.headline(), sum.tokens, sum.spent), (30, 60, 10.));
        assert_eq!(sum.percent(), "65%");
        assert_eq!(sum.account.unwrap().weekly, Some(0.45));
        assert_eq!(s.rail_summary(4).percent(), "120%");
        assert_eq!(s.rail_summary(5).budget, 5.);
        assert_eq!(s.db.live[2].summary(100, Period::Today).tokens, 60);
        s.db.settings.period = Period::Week;
        assert_eq!(s.rail_summary(0).headline(), 70);
        s.db.settings.group_quotas = false;
        assert!(s.rail_visible().eq([0, 1, 3, 4, 5, 6]));
        assert!(s.rail_name(0).is_empty());
        assert_eq!(s.rail_summary(0).headline(), 10);
        s.db.settings.group_quotas = true;
        s.toggle_rail_visibility(0).unwrap();
        assert!(s.rail_name(1).is_empty());
        assert_eq!(s.rail_summary(1).headline(), 60);
    }

    #[test]
    fn sort_uses_visible_group_activity_and_limit_pressure_with_stable_ties() {
        let mut s = State {
            day: 100,
            ..State::default()
        };
        let mut no_limit = imported("Codex · tokens", 100, 20);
        no_limit.last_account = no_limit.account.take();
        let mut capped = imported("Codex · capped", 90, 20);
        capped.token_cap = 100;
        s.db.live = vec![
            no_limit,
            imported("Codex · one", 10, 5),
            capped,
            imported("Codex · two", 30, 30),
            imported("Cursor · three", 50, 10),
        ];
        s.db.settings.sort = RailSort::Urgent;
        assert!(s.rail_visible().eq([2, 1, 4, 0]));
        s.db.settings.sort = RailSort::Recent;
        assert!(s.rail_visible().eq([1, 0, 2, 4]));
        s.toggle_rail_visibility(3).unwrap();
        assert!(s.rail_visible().eq([0, 2, 4, 1]));
        s.db.settings.sort = RailSort::Manual;
        assert!(s.rail_visible().eq([0, 1, 2, 4]));
    }

    #[test]
    fn manual_price_and_cap_edits_do_not_refresh_activity() {
        let mut s = State::default();
        s.db.settings.source = Source::Manual;
        let fields = ["test", "0", "100", "0", "0", "0", "0", "10", "5", "0"].map(String::from);
        s.apply(None, &fields).unwrap();
        assert!(s.db.manual[0].last_activity > 0);
        s.db.manual[0].last_activity = 15;
        let mut edit = fields[1..].to_vec();
        edit[1] = "500".into();
        edit[2] = "2".into();
        s.apply(Some(0), &edit).unwrap();
        assert_eq!(s.db.manual[0].last_activity, 15);
        edit[6] = "20".into();
        s.apply(Some(0), &edit).unwrap();
        assert!(s.db.manual[0].last_activity > 15);
    }

    #[test]
    fn full_rail_accepts_shared_models_and_protects_manual_limits() {
        let mut s = State {
            day: 100,
            ..State::default()
        };
        s.db.live = (0..MAX_RAIL - 1)
            .map(|i| Model::new(format!("M{i}")))
            .collect();
        let mut latest = s.db.clone();
        latest.live.push(imported("Codex · first", 10, 5));
        latest.live.push(imported("Codex · second", 20, 6));
        latest.live.push(imported("Cursor · third", 30, 7));
        s.save_into(&mut latest);
        s.db = latest;
        assert!(s.db.live[MAX_RAIL + 1].hidden());
        assert_eq!(s.rail_summary(MAX_RAIL - 1).headline(), 30);
        s.toggle_rail_visibility(MAX_RAIL).unwrap();
        s.toggle_rail_visibility(MAX_RAIL).unwrap();
        assert!(s.toggle_rail_visibility(MAX_RAIL + 1).is_err());
        let fields = ["0", "100", "0", "0", "0", "0"].map(String::from);
        assert!(s.apply(Some(MAX_RAIL), &fields).is_err());
        assert_eq!(s.rail_summary(MAX_RAIL - 1).percent(), "65%");
        s.toggle_rail_visibility(0).unwrap();
        s.apply(Some(MAX_RAIL), &fields).unwrap();
        assert_eq!(s.rail_summary(MAX_RAIL).percent(), "40%");
        assert_eq!(s.rail_visible().count(), MAX_RAIL);
    }
}
