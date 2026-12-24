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

#[derive(Default)]
pub struct State {
    pub db: Store,
    pub screen: Screen,
    pub hover: Option<usize>,
    pub pin: Option<usize>,
    /// Models and Token costs share a page so the same rows stay in view across tabs.
    pub costs_page: usize,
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
    pub edit_return: Option<Screen>,
}

pub const COSTS_PER_PAGE: usize = 5;

impl State {
    pub fn load(mut db: Store, day: i32) -> Self {
        db.limit_rail();
        Self {
            db,
            day,
            #[cfg(target_os = "macos")]
            active_agents: crate::capture::active_agent_count(),
            ..Self::default()
        }
    }

    /// Translate a ring's slot into a ledger index without allocating during animation.
    pub fn rail_visible(&self) -> impl Iterator<Item = usize> + '_ {
        rail_indices(self.db.models()).take(MAX_RAIL)
    }

    /// Only the rail combines visible modes. Ledger totals still visit each record once.
    pub fn rail_summary(&self, index: usize) -> Summary {
        let models = self.db.models();
        let m = &models[index];
        let mut sum = m.summary(self.day, self.db.settings.period);
        if let Some(base) = m.antigravity_model() {
            for (i, other) in models.iter().enumerate() {
                if i != index && !other.hidden && other.antigravity_model() == Some(base) {
                    sum.add(other.summary(self.day, self.db.settings.period));
                }
            }
        }
        sum
    }

    /// Number of model list pages in Settings (shows all models, 5 per page).
    pub fn costs_pages(&self) -> usize {
        self.db.models().len().div_ceil(COSTS_PER_PAGE).max(1)
    }

    pub fn change_page(&mut self, dir: isize) {
        self.costs_page =
            (self.costs_page as isize + dir).rem_euclid(self.costs_pages() as isize) as usize;
    }

    /// Index range of models shown on the active model list page (includes hidden models).
    pub fn visible(&self) -> std::ops::Range<usize> {
        let start = self.costs_page * COSTS_PER_PAGE;
        start..(start + COSTS_PER_PAGE).min(self.db.models().len())
    }

    /// Toggles whether model `index` appears on the Rail (enforcing the max-8 rail cap).
    pub fn toggle_rail_visibility(&mut self, index: usize) -> Result<(), String> {
        let visible_count = self.rail_visible().count();
        let models = self.db.models_mut();
        let Some(m) = models.get(index) else {
            return Ok(());
        };
        if m.hidden {
            if visible_count >= MAX_RAIL && !m.joins_visible_model(models) {
                return Err(format!(
                    "Rail shows up to {MAX_RAIL} models — hide one first"
                ));
            }
            models[index].hidden = false;
        } else {
            models[index].hidden = true;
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
        .zip(m.rates)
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
                    fresh.hidden = true;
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
        for rate in &mut m.rates {
            *rate = number(false)?
        }
        if source == Source::Manual {
            m.days.retain(|d, _| *d > self.day - 30);
            m.days.insert(
                self.day,
                Usage {
                    input: number(true)? as u64,
                    output: number(true)? as u64,
                    cost: number(false)?,
                    ..Usage::default()
                },
            );
        }
        if let Some(i) = index {
            // A custom budget can split one mode into a separate rail row.
            let previous = std::mem::replace(&mut models[i], m);
            if rail_indices(models).count() > MAX_RAIL {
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
        // Keep the user's choices ahead of new arrivals that filled a free slot while editing.
        let mut free = MAX_RAIL.saturating_sub(rail_indices(&self.db.live).count());
        for m in &mut target.live {
            if !m.hidden
                && !m.joins_visible_model(&self.db.live)
                && !self.db.live.iter().any(|draft| draft.name == m.name)
            {
                m.hidden = free == 0;
                free = free.saturating_sub(1);
            }
        }
        for model in &self.db.live {
            target.dismissed.retain(|d| d != &model.name);
            if let Some(existing) = target.live.iter_mut().find(|m| m.name == model.name) {
                existing.daily = model.daily;
                existing.token_cap = model.token_cap;
                existing.rates = model.rates;
                existing.hidden = model.hidden;
            } else {
                target.live.push(model.clone())
            }
        }
    }
}
