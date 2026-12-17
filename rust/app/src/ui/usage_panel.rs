use super::*;
use chrono::{Datelike, Days, Local, NaiveDate};
use scoria::usage::{Ledger, PROVIDERS, Total, Usage};

#[derive(Default)]
pub(super) struct UsageUi {
    pub(super) scope: usize,
}
const COLORS: [u32; 12] = [
    0x54c8ca, 0xaf93ec, 0xff984f, 0x6499f2, 0xef80bd, 0x54c8ca, 0xaf93ec, 0x6499f2, 0x54c8ca,
    0xff984f, 0x8cc784, 0xf1d367,
];
fn count(value: f64) -> String {
    format!("{value:.0}")
}
fn scopes(ledger: &Ledger, today: NaiveDate) -> Vec<String> {
    let mut output = vec![String::new()];
    let Some(first) = ledger.months().into_iter().next() else {
        return output;
    };
    let mut date = today.with_day(1).unwrap_or(today);
    for _ in 0..240 {
        let key = date.format("%Y-%m").to_string();
        if key < first {
            break;
        }
        output.push(key);
        let Some(previous) = date
            .checked_sub_days(Days::new(1))
            .and_then(|day| day.with_day(1))
        else {
            break;
        };
        date = previous;
    }
    output
}
impl Scoria {
    pub(super) fn usage_step(&mut self, delta: i32) {
        let Ok(ledger) = Usage(self.store.clone()).read() else {
            return;
        };
        let choices = scopes(&ledger, Local::now().date_naive());
        self.usage.scope = (self.usage.scope as i64 + i64::from(delta))
            .clamp(0, choices.len().saturating_sub(1) as i64) as usize;
    }
    fn usage_count(&self, key: &str, value: f64) -> String {
        self.t(key).replace("{n}", &count(value))
    }
    fn usage_cells(&self, cells: Vec<(String, f64)>) -> AnyElement {
        div()
            .flex()
            .gap(px(20.))
            .children(cells.into_iter().map(|(name, value)| {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(self.hint(name))
                    .child(div().text_size(px(24.)).child(count(value)))
            }))
            .into_any_element()
    }
    pub(super) fn usage_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![self.hint(self.t("usage.lead"))];
        let ledger = match Usage(self.store.clone()).read() {
            Ok(value) => value,
            Err(error) => {
                out.push(self.hint(format!("Usage could not be loaded: {error}")));
                return out;
            }
        };
        let today = Local::now().date_naive();
        let periods = [1, 7, 30, 0].map(|days| ledger.totals(days, today));
        let choices = scopes(&ledger, today);
        let scope = choices
            .get(self.usage.scope)
            .map(String::as_str)
            .unwrap_or("");
        let month = (!scope.is_empty())
            .then(|| ledger.between(&format!("{scope}-01"), &format!("{scope}-31")));
        let mut summary = vec![
            self.usage_cells(
                ["usage.today", "usage.week", "usage.month", "usage.all"]
                    .into_iter()
                    .zip(&periods)
                    .map(|(label, totals)| {
                        (
                            self.t(label),
                            totals.values().map(|total| total.tokens).sum(),
                        )
                    })
                    .collect(),
            ),
        ];
        summary.push(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(if scope.is_empty() {
                    self.label(self.t("usage.last30"))
                } else {
                    self.label(scope.to_owned())
                })
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .when(self.usage.scope + 1 < choices.len(), |s| {
                            s.child(self.button(
                                "usage-earlier",
                                self.t("usage.earlier"),
                                Command::UsageStep(1),
                                cx,
                            ))
                        })
                        .when(self.usage.scope > 0, |s| {
                            s.child(self.button(
                                "usage-later",
                                self.t("usage.later"),
                                Command::UsageStep(-1),
                                cx,
                            ))
                        }),
                )
                .into_any_element(),
        );
        let days = if let Ok(first) = NaiveDate::parse_from_str(&format!("{scope}-01"), "%Y-%m-%d")
        {
            (0..31)
                .filter_map(|n| first.checked_add_days(Days::new(n)))
                .take_while(|day| day.month() == first.month())
                .map(|day| (day, ledger.day(day)))
                .collect()
        } else {
            ledger.daily(30, today)
        };
        let maximum = days
            .iter()
            .map(|(_, providers)| providers.values().sum::<f64>())
            .fold(1_f64, f64::max);
        summary.push(
            div()
                .flex()
                .h(px(120.))
                .items_end()
                .gap(px(3.))
                .children(days.iter().enumerate().map(|(at, (_, providers))| {
                    let sum = providers.values().sum::<f64>();
                    let height = if sum > 0. {
                        (sum / maximum * 110.).max(4.)
                    } else {
                        2.
                    };
                    div()
                        .id(format!("usage-day-{at}"))
                        .flex_1()
                        .flex()
                        .flex_col()
                        .h(px(height as f32))
                        .rounded_t(px(3.))
                        .overflow_hidden()
                        .bg(rgb(self.palette().border))
                        .children(
                            PROVIDERS
                                .iter()
                                .zip(COLORS)
                                .filter_map(|(provider, color)| {
                                    let value = providers.get(*provider).copied().unwrap_or(0.);
                                    (value > 0. && sum > 0.).then(|| {
                                        div()
                                            .w_full()
                                            .h(px((height * value / sum) as f32))
                                            .bg(rgb(color))
                                    })
                                }),
                        )
                }))
                .into_any_element(),
        );
        summary.push(
            div()
                .flex()
                .justify_between()
                .child(
                    self.hint(
                        days.first()
                            .map(|(day, _)| day.to_string())
                            .unwrap_or_default(),
                    ),
                )
                .child(
                    self.hint(
                        days.last()
                            .map(|(day, _)| day.to_string())
                            .unwrap_or_default(),
                    ),
                )
                .into_any_element(),
        );
        if let Some(since) = ledger.data["since"]
            .as_i64()
            .filter(|since| *since > 0)
            .and_then(chrono::DateTime::from_timestamp_millis)
        {
            summary.push(self.hint(self.t("usage.since").replace(
                "{date}",
                &since.with_timezone(&Local).date_naive().to_string(),
            )));
        } else {
            summary.push(self.hint(self.t("usage.start")));
        }
        out.push(self.block(summary));
        for (provider, color) in PROVIDERS.iter().zip(COLORS) {
            let connected = self
                .shared_providers
                .lock()
                .ok()
                .and_then(|all| all.get(*provider).cloned())
                .is_some_and(|config| !config.model.is_empty());
            if !periods[3].contains_key(*provider) && !connected {
                continue;
            }
            let total = month
                .as_ref()
                .unwrap_or(&periods[3])
                .get(*provider)
                .cloned()
                .unwrap_or_default();
            let mut rows = vec![
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_color(rgb(color))
                            .child(self.t(&format!("usage.name.{provider}"))),
                    )
                    .when(!connected, |s| s.child(self.hint(self.t("usage.off"))))
                    .into_any_element(),
            ];
            if total.tokens == 0. {
                rows.push(self.hint(self.t("usage.none")));
            } else {
                rows.push(if month.is_some() {
                    self.usage_cells(
                        [
                            ("usage.cell.tokens", total.tokens),
                            ("usage.cell.input", total.input),
                            ("usage.cell.output", total.output),
                            ("usage.cell.requests", total.requests),
                        ]
                        .into_iter()
                        .map(|(key, value)| (self.t(key), value))
                        .collect(),
                    )
                } else {
                    self.usage_cells(
                        ["usage.today", "usage.week", "usage.month", "usage.all"]
                            .into_iter()
                            .zip(&periods)
                            .map(|(key, totals)| {
                                (
                                    self.t(key),
                                    totals
                                        .get(*provider)
                                        .map(|total| total.tokens)
                                        .unwrap_or(0.),
                                )
                            })
                            .collect(),
                    )
                });
                rows.extend(self.usage_details(&ledger, &total, color));
            }
            out.push(self.block(rows));
        }
        out
    }
    fn usage_details(&self, ledger: &Ledger, total: &Total, color: u32) -> Vec<AnyElement> {
        let mut facts = vec![
            self.usage_count("usage.input", total.input),
            self.usage_count("usage.output", total.output),
            self.usage_count(
                if total.requests == 1. {
                    "usage.request"
                } else {
                    "usage.requests"
                },
                total.requests,
            ),
        ];
        if total.input != 0. && total.cached != 0. {
            facts.insert(
                1,
                self.usage_count("usage.cache", (total.cached / total.input * 100.).round()),
            );
        }
        let mut out = vec![self.hint(facts.join(" · "))];
        let mut models = total.models.iter().collect::<Vec<_>>();
        models.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        for (id, tokens) in models {
            out.push(
                div()
                    .flex()
                    .gap(px(12.))
                    .items_center()
                    .child(div().w(px(180.)).child(ledger.name(id)))
                    .child(
                        div()
                            .flex_1()
                            .h(px(5.))
                            .rounded(px(3.))
                            .bg(rgb(self.palette().border))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(if total.tokens > 0. {
                                        (*tokens / total.tokens).clamp(0., 1.) as f32
                                    } else {
                                        0.
                                    }))
                                    .bg(rgb(color)),
                            ),
                    )
                    .child(self.label(count(*tokens)))
                    .into_any_element(),
            );
        }
        out
    }
}
