//! Desktop settings and the rolling ledger. Controls use the same hit rectangles
//! as the main settings sheet, including on left and top anchored windows.
use super::*;

impl Canvas<'_> {
    pub(super) fn desktop_controls(&mut self, s: &State, x: f64, y: f64, a: f64, live: bool) {
        let p = s.db.settings;
        card_a(rect(x + 16., y + 94., 364., 145.), 12., a);
        for (i, title, items, position) in [
            (
                6,
                "Order",
                &["Default", "Recent", "Near limit"][..],
                p.sort as usize,
            ),
            (
                7,
                "Dock",
                &["Left", "Top", "Right"][..],
                match p.edge {
                    Edge::Left => 0,
                    Edge::Top => 1,
                    Edge::Right => 2,
                },
            ),
            (
                8,
                "Display",
                &["Main", "Follow", "Fixed", "All"][..],
                p.monitors as usize,
            ),
        ] {
            let top = y + 101. + 36. * (i - 6) as f64;
            left_a(title, x + 30., top + 14., 12.5, TEXT, a, 72.);
            self.segmented(
                rect(x + 106., top, 262., 28.),
                items,
                position as f64,
                11.5,
                a,
                live,
                |j| Action::Select(i, j),
            );
        }
        if p.monitors == Monitors::Preferred {
            let screens = desktop::screens(MainThreadMarker::new().unwrap());
            let name = screens
                .iter()
                .find(|(id, _)| *id == p.monitor_id)
                .map_or("Offline · using main display", |(_, name)| name.as_str());
            left_a("Monitor", x + 30., y + 219., 11.5, DIM, a, 70.);
            right_a(name, x + 349., y + 219., 11.5, TEXT, a, 238.);
            chevron_glyph(x + 361., y + 219., 1., 3.3, DIM, a);
            if live {
                self.hit(rect(x + 18., y + 204., 360., 32.), Action::NextDisplay);
            }
        } else {
            left_a(
                "Drag the orb to move it along an edge.",
                x + 30.,
                y + 219.,
                11.5,
                MUTE,
                a,
                335.,
            );
        }
        card_a(rect(x + 16., y + 249., 364., 205.), 12., a);
        for (i, (title, desc, value, action)) in [
            (
                "Group shared quotas",
                "One ring for models with the same limit",
                p.group_quotas,
                Action::GroupLimits,
            ),
            (
                "Smart notifications",
                "Alerts at 75%, 90%, 100% and quota reset",
                p.notifications,
                Action::Alerts,
            ),
            (
                "Adaptive orb",
                "Shift color and speed as limits approach",
                p.smart_orb,
                Action::SmartOrb,
            ),
            (
                "Keyboard shortcut",
                "Control + Option + T to expand or collapse",
                p.shortcut,
                Action::Shortcut,
            ),
            (
                "Focus mode",
                "Hide in full screen and presentations",
                p.focus_mode,
                Action::Focus,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 249. + i as f64 * 41.;
            if i > 0 {
                inset_line_a(x + 30., top, 336., a);
            }
            text_w(
                title,
                x + 30.,
                top + 14.,
                12.5,
                W_MEDIUM,
                TEXT,
                a,
                0.,
                286.,
                false,
            );
            left_a(desc, x + 30., top + 28., 10.5, MUTE, a, 286.);
            toggle_switch(x + 332., top + 10.5, if value { 1. } else { 0. }, a);
            if live {
                self.hit(rect(x + 16., top, 364., 41.), action);
            }
        }
    }

    pub(super) fn history_chart(&mut self, s: &State, x: f64, y: f64, a: f64, live: bool) {
        let prefs = s.db.settings;
        let days = s.insights["days"]
            .as_array()
            .map_or(&[][..], |d| d.as_slice());
        let money = |slice: &[serde_json::Value]| {
            let mut total = crate::model::Summary::default();
            for day in slice {
                total.spent += day["spent"].as_f64().unwrap_or_default();
                total.estimated |= day["estimated"] == true;
                total.unpriced |= day["unpriced"] == true;
            }
            total.money_label(prefs)
        };
        let format_total = |slice: &[serde_json::Value]| {
            if s.chart_spend {
                money(slice)
            } else {
                compact(
                    slice
                        .iter()
                        .filter_map(|d| d["tokens"].as_u64())
                        .fold(0u64, u64::saturating_add),
                )
            }
        };
        let number = |day: &serde_json::Value| {
            day[if s.chart_spend { "spent" } else { "tokens" }]
                .as_f64()
                .unwrap_or(0.)
        };
        let max = days.iter().map(number).fold(0., f64::max);
        card_a(rect(x + 16., y + 94., 364., 255.), 12., a);
        text_w(
            "Last 30 days",
            x + 30.,
            y + 119.,
            14.,
            W_SEMIBOLD,
            TEXT,
            a,
            0.,
            144.,
            false,
        );
        self.segmented(
            rect(x + 185., y + 104., 183., 30.),
            &["Tokens", "Spend"],
            f64::from(s.chart_spend),
            12.,
            a,
            live,
            |i| Action::SpendChart(i == 1),
        );
        let totals = [(30, "30 days"), (7, "7 days"), (1, "Today")].map(|(count, label)| {
            (
                format_total(&days[days.len().saturating_sub(count)..]),
                label,
            )
        });
        // Keep a shared point size across columns, even for long currencies.
        let widest = totals
            .iter()
            .map(|(text, _)| measure_w(text, 19., W_MEDIUM))
            .fold(0., f64::max);
        let size = (19. * 96. / widest.max(1.)).clamp(11., 19.);
        for (i, (total, label)) in totals.iter().enumerate() {
            let col = x + 30. + 114. * i as f64;
            left_a(label, col, y + 157., 11.5, DIM, a, 106.);
            text_w(
                total,
                col,
                y + 181.,
                size,
                W_MEDIUM,
                TEXT,
                a,
                0.,
                105.,
                true,
            );
        }
        let step = 336. / 30.;
        let selected = s.chart_day.unwrap_or_else(|| days.len().saturating_sub(1));
        for (i, day) in days.iter().enumerate() {
            let v = number(day);
            let left = x + 30. + step * i as f64;
            let h = if max > 0. {
                (93. * v / max).max(3.)
            } else {
                3.
            };
            let color = if selected == i {
                MINT
            } else if v <= 0. {
                MUTE
            } else {
                meter_color((i as f64 + 1.) / 30.)
            };
            rounded_a(
                rect(left + 1.5, y + 303. - h, step - 3., h),
                3.,
                color,
                a * if selected == i { 1. } else { 0.76 },
            );
            if live {
                self.hit(rect(left, y + 203., step, 105.), Action::ChartDay(i));
            }
        }
        if max == 0. {
            let hint = if s.chart_spend {
                "Add rates in Costs to estimate spending."
            } else {
                "No tokens recorded in the last 30 days."
            };
            mid_a(hint, x + 198., y + 251., 12., DIM, a, 332.);
        }
        if let Some(day) = days.get(selected) {
            left_a(
                day["date"].as_str().unwrap_or_default(),
                x + 30.,
                y + 325.,
                11.5,
                DIM,
                a,
                106.,
            );
            let label = format!(
                "{} tokens   ·   {}",
                exact_tokens(day["tokens"].as_u64().unwrap_or(0)),
                money(std::slice::from_ref(day))
            );
            right_a(&label, x + 366., y + 325., 11.5, TEXT, a, 229.);
        }
        card_a(rect(x + 16., y + 359., 364., 95.), 12., a);
        left_a("Spending forecast", x + 30., y + 380., 12., DIM, a, 320.);
        let forecast = s.insights["forecast"].as_str().filter(|s| !s.is_empty());
        text_w(
            forecast.unwrap_or("Learning your spending pattern"),
            x + 30.,
            y + 405.,
            16.,
            W_MEDIUM,
            TEXT,
            a,
            0.,
            335.,
            false,
        );
        left_a(
            if forecast.is_some() && days.iter().any(|day| day["unpriced"] == true) {
                "Partial forecast. Excludes unpriced tokens."
            } else if forecast.is_some() && days.iter().any(|day| day["estimated"] == true) {
                "Includes API price estimates and idle days."
            } else if forecast.is_some() {
                "Based on recorded costs, including idle days."
            } else {
                "Needs three completed days with costs."
            },
            x + 30.,
            y + 431.,
            11.5,
            MUTE,
            a,
            334.,
        );
    }
}
