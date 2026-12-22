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
    Costs,
    Edit(Option<usize>),
}

#[derive(Default)]
pub struct State {
    pub db: Store,
    pub screen: Screen,
    pub hover: Option<usize>,
    pub pin: Option<usize>,
    /// Current page for Token costs in Settings (5 models per page, including hidden ones).
    pub costs_page: usize,
    #[cfg(target_os = "macos")]
    pub detail: bool,
    #[cfg(target_os = "macos")]
    pub error: String,
    pub day: i32,
    pub removals: Vec<String>,
    #[cfg(target_os = "macos")]
    pub confirm: bool,
}

pub const COSTS_PER_PAGE: usize = 5;

impl State {
    pub fn load(mut db: Store, day: i32) -> Self {
        db.limit_rail();
        db.examples(day);
        Self {
            db,
            day,
            ..Self::default()
        }
    }

    /// Translate a ring's slot into a ledger index without allocating during animation.
    pub fn rail_visible(&self) -> impl Iterator<Item = usize> + '_ {
        self.db
            .models()
            .iter()
            .enumerate()
            .filter_map(|(i, m)| (!m.hidden).then_some(i))
            .take(MAX_RAIL)
    }

    /// Number of Token costs pages in Settings (shows all models, 5 per page).
    pub fn costs_pages(&self) -> usize {
        self.db.models().len().div_ceil(COSTS_PER_PAGE).max(1)
    }

    pub fn change_page(&mut self, dir: isize) {
        self.costs_page =
            (self.costs_page as isize + dir).rem_euclid(self.costs_pages() as isize) as usize;
    }

    /// Index range of models shown on the active Token costs page (includes hidden models).
    pub fn visible(&self) -> std::ops::Range<usize> {
        let start = self.costs_page * COSTS_PER_PAGE;
        start..(start + COSTS_PER_PAGE).min(self.db.models().len())
    }

    /// Toggles whether model `index` appears on the Rail (enforcing the max-8 rail cap).
    pub fn toggle_rail_visibility(&mut self, index: usize) -> Result<(), String> {
        let visible_count = self.rail_visible().count();
        let models = self.db.models_mut();
        let Some(m) = models.get_mut(index) else {
            return Ok(());
        };
        if m.hidden {
            if visible_count >= MAX_RAIL {
                return Err(format!(
                    "Rail shows up to {MAX_RAIL} models — hide one first"
                ));
            }
            m.hidden = false;
        } else {
            m.hidden = true;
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
        if self.db.settings.source != Source::Demo {
            if index.is_none() {
                fields.push(("Model ID", m.name.clone()))
            }
            fields.push(("Daily spend limit", m.daily.to_string()));
            fields.push(("Daily token limit", m.token_cap.to_string()));
        }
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
        if source != Source::Demo {
            m.daily = number(false)?;
            m.token_cap = number(true)? as u64;
            if m.daily == 0. && m.token_cap == 0 {
                return Err("Set a spend or token limit".into());
            }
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
            models[i] = m
        } else {
            self.removals.retain(|n| n != &m.name);
            let new_idx = models.len();
            self.costs_page = new_idx / COSTS_PER_PAGE;
            models.push(m);
        }
        if source == Source::Demo {
            self.db.demo_rates = Some(std::array::from_fn(|i| self.db.demo[i].rates));
        }
        Ok(())
    }

    // Merge preferences into the latest ledger under lock. A producer may have
    // submitted additional responses while the settings panel was open.
    pub fn save_into(&self, target: &mut Store) {
        target.settings = self.db.settings;
        target.manual.clone_from(&self.db.manual);
        target.demo_rates = self.db.demo_rates;
        for name in &self.removals {
            if !target.dismissed.contains(name) {
                target.dismissed.push(name.clone());
            }
        }
        target.live.retain(|m| !self.removals.contains(&m.name));
        // Keep the user's choices ahead of new arrivals that filled a free slot while editing.
        let mut free = MAX_RAIL.saturating_sub(self.db.live.iter().filter(|m| !m.hidden).count());
        for m in &mut target.live {
            if !m.hidden && !self.db.live.iter().any(|draft| draft.name == m.name) {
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
