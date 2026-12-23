use super::*;
use chrono::{Datelike, Days, Local, NaiveDate};
use scoria::usage::{Ledger, PROVIDERS, Total, Usage};

// Provider credentials are shared by native peers; their account caches must
// stop displaying an old identity even when another peer changed the key.
static CREDENTIAL_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) fn credential_epoch() -> u64 {
    CREDENTIAL_EPOCH.load(Ordering::Acquire)
}
type AccountRows = Vec<(String, bool, Option<Value>)>;
#[derive(Default)]
pub(super) struct UsageUi {
    pub(super) scope: usize,
    accounts: BTreeMap<String, Value>,
    connected: std::collections::BTreeSet<String>,
    busy: bool,
    epoch: u64,
    visible_epoch: u64,
    cancel: Arc<AtomicBool>,
    fixture: bool,
    credential_epoch: u64,
}

impl UsageUi {
    pub(super) fn new(fixture: bool) -> Self {
        Self {
            fixture,
            scope: 0,
            accounts: BTreeMap::new(),
            connected: Default::default(),
            busy: false,
            epoch: 0,
            visible_epoch: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            credential_epoch: CREDENTIAL_EPOCH.load(Ordering::Acquire),
        }
    }
}
impl Drop for UsageUi {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
const COLORS: [u32; 12] = [
    0x54c8ca, 0xaf93ec, 0xff984f, 0x6499f2, 0xef80bd, 0x54c8ca, 0xaf93ec, 0x6499f2, 0x54c8ca,
    0xff984f, 0x8cc784, 0xf1d367,
];
fn count(value: f64) -> String {
    if value == 0. {
        "0".into()
    } else {
        format!("{value:.0}")
    }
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
    pub(super) fn invalidate_usage(&mut self) {
        self.usage.credential_epoch = CREDENTIAL_EPOCH
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.usage.cancel.store(true, Ordering::Release);
        self.usage.epoch = self.usage.epoch.wrapping_add(1);
        self.usage.busy = false;
        self.usage.accounts.clear();
        self.usage.connected.clear();
    }
    pub(super) fn begin_usage(&mut self, cx: &mut Context<Self>) {
        self.usage.scope = 0;
        self.usage.visible_epoch = self.usage.visible_epoch.wrapping_add(1);
        let visible = self.usage.visible_epoch;
        self.refresh_usage(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let mut stop = false;
                if this
                    .update(cx, |this, cx| {
                        if this.settings.as_deref() != Some("usage")
                            || this.usage.visible_epoch != visible
                        {
                            stop = true;
                            return;
                        }
                        this.refresh_usage(cx);
                    })
                    .is_err()
                    || stop
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn refresh_usage(&mut self, cx: &mut Context<Self>) {
        let credential_epoch = CREDENTIAL_EPOCH.load(Ordering::Acquire);
        if self.usage.credential_epoch != credential_epoch {
            self.usage.cancel.store(true, Ordering::Release);
            self.usage.epoch = self.usage.epoch.wrapping_add(1);
            self.usage.busy = false;
            self.usage.accounts.clear();
            self.usage.connected.clear();
            self.usage.credential_epoch = credential_epoch;
        }
        if self.usage.busy {
            return;
        }
        if self.usage.fixture {
            self.usage.accounts =
                serde_json::from_str(include_str!("../../../fixtures/accounts.json"))
                    .expect("Bundled public account fixture must be valid");
            self.usage.connected = self.usage.accounts.keys().cloned().collect();
            cx.notify();
            return;
        }
        let configs = self
            .shared_providers
            .lock()
            .map(|all| all.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|(id, _)| {
                self.store
                    .read(&format!("providers/{id}"))
                    .ok()
                    .flatten()
                    .is_some()
            })
            .collect::<Vec<_>>();
        let mut cli = std::collections::BTreeSet::new();
        if self.auth.connected() {
            cli.insert("chatgpt".to_owned());
        }
        if self.copilot.connected() {
            cli.insert("copilot".to_owned());
        }
        if self.antigravity.connected() {
            cli.insert("antigravity".to_owned());
        }
        let auth = self.auth.service.clone();
        self.usage.cancel.store(true, Ordering::Release);
        self.usage.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.usage.cancel.clone();
        self.usage.epoch = self.usage.epoch.wrapping_add(1);
        let epoch = self.usage.epoch;
        self.usage.busy = true;
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("scoria-usage-accounts".into())
            .spawn(move || {
                let (out, input) = mpsc::channel();
                std::thread::scope(|scope| {
                    for (id, mut config) in configs {
                        let out = out.clone();
                        let cancel = cancel.clone();
                        let auth = auth.clone();
                        let cli = cli.contains(&id);
                        scope.spawn(move || {
                            if cancel.load(Ordering::Acquire) {
                                return;
                            }
                            if config.api_key.is_empty()
                                && !matches!(
                                    id.as_str(),
                                    "chatgpt" | "antigravity" | "custom" | "local" | "basalt"
                                )
                            {
                                config.api_key = providers::credential_get(&id)
                                    .ok()
                                    .flatten()
                                    .unwrap_or_default();
                            }
                            let connected = match id.as_str() {
                                "chatgpt" => {
                                    cli || auth.as_ref().is_some_and(|auth| {
                                        auth.view().is_ok_and(|view| view["connected"] == true)
                                    })
                                }
                                "antigravity" => cli,
                                "copilot" => cli || !config.api_key.is_empty(),
                                "custom" | "local" | "basalt" => !config.base_url.is_empty(),
                                _ => !config.api_key.is_empty(),
                            };
                            let data = if connected {
                                match id.as_str() {
                                    "chatgpt" => auth.and_then(|auth| auth.limits(&cancel).ok()),
                                    "antigravity" => scoria::antigravity::account(&config, &cancel)
                                        .ok()
                                        .flatten(),
                                    _ => scoria::accounts::account(&config, &cancel).ok().flatten(),
                                }
                            } else {
                                None
                            };
                            let _ = out.send((id, connected, data));
                        });
                    }
                });
                drop(out);
                let _ = tx.send(input.into_iter().collect::<Vec<_>>());
            });
        if worker.is_err() {
            self.usage.busy = false;
            self.status = "Account figures could not be refreshed. Try again.".into();
            return;
        }
        self.consume_usage(rx, epoch, credential_epoch, cx);
    }
    fn consume_usage(
        &self,
        rx: mpsc::Receiver<AccountRows>,
        epoch: u64,
        credential_epoch: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let mut done = false;
                if this
                    .update(cx, |this, cx| {
                        if this.usage.epoch != epoch {
                            done = true;
                            return;
                        }
                        if CREDENTIAL_EPOCH.load(Ordering::Acquire) != credential_epoch {
                            this.usage.cancel.store(true, Ordering::Release);
                            this.usage.accounts.clear();
                            this.usage.connected.clear();
                            this.usage.busy = false;
                            done = true;
                            cx.notify();
                            return;
                        }
                        match rx.try_recv() {
                            Ok(rows) => {
                                done = true;
                                this.usage.busy = false;
                                this.usage.connected.clear();
                                for (id, connected, data) in rows {
                                    if connected {
                                        this.usage.connected.insert(id.clone());
                                    } else {
                                        this.usage.accounts.remove(&id);
                                    }
                                    if let Some(data) = data {
                                        this.usage.accounts.insert(id, data);
                                    }
                                }
                                cx.notify();
                            }
                            Err(mpsc::TryRecvError::Disconnected) => {
                                done = true;
                                this.usage.busy = false;
                                cx.notify();
                            }
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        })
        .detach();
    }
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
    fn usage_cells(&self, scope: &str, cells: Vec<(String, f64)>) -> AnyElement {
        div()
            .flex()
            .gap(design(20.))
            .children(cells.into_iter().enumerate().map(|(at, (name, value))| {
                div()
                    .id(format!("usage-cell-{scope}-{at}"))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(design(6.))
                    .child(self.hint(name))
                    .child(div().text_size(design(24.)).child(count(value)))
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
                "summary",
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
        let total_30_tokens: f64 = periods[2].values().map(|t| t.tokens).sum();
        summary.push(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(design(8.))
                        .child(if scope.is_empty() {
                            self.label(self.t("usage.last30"))
                        } else {
                            self.label(scope.to_owned())
                        })
                        .child(self.hint(format!("{} tokens", total_30_tokens as u64))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(10.))
                        .child(
                            div()
                                .id("usage-refresh")
                                .role(Role::Button)
                                .size(design(24.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(self.palette().surface)))
                                .child(
                                    svg()
                                        .path("refresh.svg")
                                        .size(design(12.))
                                        .text_color(rgb(self.palette().muted)),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(Command::UsageRefresh, window, cx)
                                })),
                        )
                        .child(self.icon_button(
                            "usage-earlier",
                            self.t("usage.earlier"),
                            "photo-previous.svg",
                            13.,
                            Command::UsageStep(1),
                            cx,
                        ))
                        .child(self.icon_button(
                            "usage-later",
                            self.t("usage.later"),
                            "photo-next.svg",
                            13.,
                            Command::UsageStep(-1),
                            cx,
                        )),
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
                .h(design(120.))
                .items_end()
                .gap(design(3.))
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
                        .h(design(height as f32))
                        .rounded_t(design(3.))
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
                                            .h(design((height * value / sum) as f32))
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
                            .map(|(day, _)| day.format("%b %-d").to_string())
                            .unwrap_or_default(),
                    ),
                )
                .child(
                    self.hint(
                        days.last()
                            .map(|(day, _)| {
                                if *day == today {
                                    "Today".to_owned()
                                } else {
                                    day.format("%b %-d").to_string()
                                }
                            })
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
            summary.push(
                div()
                    .flex()
                    .justify_end()
                    .child(self.hint(self.t("usage.start")))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .p(design(16.))
                .rounded(design(16.))
                .bg(rgb(self.palette().raised))
                .border(design(1.))
                .border_color(rgb(self.palette().border))
                .flex()
                .flex_col()
                .gap(design(12.))
                .children(summary)
                .into_any_element(),
        );
        for (provider, color) in PROVIDERS.iter().zip(COLORS) {
            let connected = self.usage.credential_epoch == CREDENTIAL_EPOCH.load(Ordering::Acquire)
                && self.usage.connected.contains(*provider);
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
            rows.extend(self.usage_account_rows(provider, &ledger));
            if total.tokens == 0. {
                rows.push(self.hint(self.t("usage.none")));
            } else {
                rows.push(if month.is_some() {
                    self.usage_cells(
                        provider,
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
                        provider,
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
    fn usage_limit(&self, name: String, used: f64, resets: i64) -> AnyElement {
        let mut reset = String::new();
        if resets > 0 {
            let left = resets.saturating_sub(chrono::Utc::now().timestamp_millis());
            let minutes = (left as f64 / 60000.).round() as i64;
            reset = if left < 60000 {
                self.t("usage.reset.soon")
            } else if minutes < 60 {
                self.t("usage.reset.minutes")
                    .replace("{m}", &minutes.to_string())
            } else if minutes < 1440 {
                self.t("usage.reset.hours")
                    .replace("{h}", &(minutes / 60).to_string())
                    .replace("{m}", &(minutes % 60).to_string())
            } else {
                self.t("usage.reset.at").replace(
                    "{when}",
                    &chrono::DateTime::from_timestamp_millis(resets)
                        .map(|at| {
                            at.with_timezone(&Local)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_default(),
                )
            };
        }
        if used >= 100. {
            reset = if reset.is_empty() {
                self.t("usage.reached")
            } else {
                format!("{} · {reset}", self.t("usage.reached"))
            };
        }
        div()
            .flex()
            .flex_col()
            .gap(design(5.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(self.hint(name))
                    .child(self.label(format!("{:.0}%", used.clamp(0., 100.)))),
            )
            .child(
                div()
                    .h(design(5.))
                    .w_full()
                    .rounded(design(3.))
                    .bg(rgb(self.palette().border))
                    .child(
                        div()
                            .h_full()
                            .w(relative((used / 100.).clamp(0., 1.) as f32))
                            .bg(rgb(if used >= 100. { 0xf07c7c } else { 0x54c8ca })),
                    ),
            )
            .when(!reset.is_empty(), |s| s.child(self.hint(reset)))
            .into_any_element()
    }
    fn usage_account_rows(&self, provider: &str, ledger: &Ledger) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let data = if self.usage.credential_epoch == CREDENTIAL_EPOCH.load(Ordering::Acquire) {
            self.usage.accounts.get(provider).unwrap_or(&Value::Null)
        } else {
            &Value::Null
        };
        let money = |value: f64, currency: &str| format!("{currency} {value:.2}");
        let note = |label: &str, value: String| self.hint(format!("{}: {value}", self.t(label)));
        match provider {
            "openai" => {
                if let Some(available) = data["available"].as_f64() {
                    let granted = data["granted"].as_f64().unwrap_or(0.);
                    let used = if granted > 0. {
                        data["used"].as_f64().unwrap_or(0.) / granted * 100.
                    } else if available <= 0. {
                        100.
                    } else {
                        0.
                    };
                    out.push(
                        self.usage_limit(
                            self.t("usage.credits")
                                .replace("{n}", &money(available, "USD")),
                            used,
                            0,
                        ),
                    );
                } else if let Some(spent) = data["spent30"].as_f64().filter(|spent| *spent != 0.) {
                    out.push(
                        self.hint(self.t("usage.spent30").replace("{n}", &money(spent, "USD"))),
                    );
                }
            }
            "anthropic" => {
                if let Some(spent) = data["spent30"].as_f64().filter(|spent| *spent != 0.) {
                    out.push(
                        self.hint(self.t("usage.spent30").replace("{n}", &money(spent, "USD"))),
                    );
                }
            }
            "deepseek" => {
                if let Some(rows) = data.as_array().filter(|rows| !rows.is_empty()) {
                    let balance = rows
                        .iter()
                        .filter_map(|row| {
                            Some(money(row["total"].as_f64()?, row["currency"].as_str()?))
                        })
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if !balance.is_empty() {
                        out.push(note("usage.balance", balance));
                    }
                }
            }
            "openrouter" => {
                if data["free"] == true {
                    out.push(note("usage.plan", self.t("usage.freeTier")));
                } else if let Some(left) = data["left"].as_f64() {
                    out.push(note("usage.left", money(left, "USD")));
                } else if let Some(spent) = data["spent"].as_f64().filter(|spent| *spent != 0.) {
                    out.push(note("usage.spent", money(spent, "USD")));
                }
            }
            "opencode-go" => {
                if let Some(plan) = data["plan"].as_str() {
                    out.push(note("usage.plan", plan.into()));
                }
                if let Some(limit) = data["limit"].as_f64().filter(|limit| *limit > 0.)
                    && let Some(used) = data["used"].as_f64()
                {
                    out.push(self.usage_limit(self.t("usage.allowance"), used / limit * 100., 0));
                } else if let Some(left) = data["remaining"].as_f64() {
                    out.push(note("usage.left", count(left)));
                }
            }
            "copilot" => {
                let premium = &data["premium"];
                if let Some(total) = premium["total"].as_f64().filter(|total| *total > 0.)
                    && let Some(used) = premium["used"].as_f64()
                {
                    out.push(self.usage_limit(self.t("usage.premium"), used / total * 100., 0));
                } else if let Some(left) = premium["remaining"].as_f64() {
                    out.push(self.hint(self.t("usage.credits").replace("{n}", &count(left))));
                }
            }
            "antigravity" => {
                for limit in data["limits"].as_array().into_iter().flatten() {
                    if let Some(remaining) = limit["remaining"].as_f64() {
                        out.push(self.usage_limit(
                            format!(
                                "{} · {}",
                                limit["name"].as_str().unwrap_or(""),
                                limit["window"].as_str().unwrap_or("")
                            ),
                            100. - remaining,
                            limit["resets"].as_i64().unwrap_or(0),
                        ));
                    }
                }
            }
            "chatgpt" if !data.is_null() => {
                if let Some(plan) = data["plan"].as_str() {
                    out.push(note(
                        "usage.plan",
                        match plan {
                            "free" => "Free",
                            "go" => "Go",
                            "plus" => "Plus",
                            "prolite" => "Pro 5x",
                            "pro" => "Pro 20x",
                            "team" => "Team",
                            "business" | "self_serve_business_usage_based" => "Business",
                            "enterprise" | "enterprise_cbp_usage_based" => "Enterprise",
                            "edu" => "Edu",
                            other => other,
                        }
                        .into(),
                    ));
                }
                let mut windows = data["windows"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|span| (String::new(), span))
                    .collect::<Vec<_>>();
                for model in data["models"].as_array().into_iter().flatten() {
                    for span in model["windows"].as_array().into_iter().flatten() {
                        windows.push((
                            format!("{} · ", model["name"].as_str().unwrap_or("")),
                            span.clone(),
                        ));
                    }
                }
                if windows.is_empty() {
                    out.push(self.hint(self.t("usage.limits.none")));
                }
                for (prefix, span) in windows {
                    let seconds = span["seconds"].as_u64().unwrap_or(0);
                    let name = if (27 * 86400..=32 * 86400).contains(&seconds) {
                        self.t("usage.window.month")
                    } else if seconds == 7 * 86400 {
                        self.t("usage.window.week")
                    } else if seconds == 86400 {
                        self.t("usage.window.day")
                    } else if seconds > 86400 && seconds.is_multiple_of(86400) {
                        self.usage_count("usage.window.days", (seconds / 86400) as f64)
                    } else if seconds >= 3600 && seconds.is_multiple_of(3600) {
                        self.usage_count("usage.window.hours", (seconds / 3600) as f64)
                    } else {
                        self.usage_count(
                            "usage.window.minutes",
                            (seconds as f64 / 60.).round().max(1.),
                        )
                    };
                    out.push(self.usage_limit(
                        format!("{prefix}{name}"),
                        span["used"].as_f64().unwrap_or(0.),
                        span["resets"].as_i64().unwrap_or(0),
                    ));
                }
                if data["credits"]["unlimited"] == true {
                    out.push(self.hint(self.t("usage.credits.unlimited")));
                } else if let Some(balance) = data["credits"].get("balance") {
                    let balance = balance
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| balance.to_string());
                    out.push(self.hint(self.t("usage.credits").replace("{n}", &balance)));
                }
            }
            _ => {}
        }
        for (key, label) in [
            ("tokens", "usage.rateTokens"),
            ("requests", "usage.rateRequests"),
        ] {
            let row = &ledger.data["rates"][provider][key];
            let Some(left) = row["left"].as_f64() else {
                continue;
            };
            if let Some(limit) = row["limit"].as_f64().filter(|limit| *limit > 0.) {
                let resets = row["at"]
                    .as_i64()
                    .unwrap_or(0)
                    .saturating_add((row["resetAfterSec"].as_f64().unwrap_or(0.) * 1000.) as i64);
                out.push(self.usage_limit(
                    self.t(label),
                    (1. - left / limit) * 100.,
                    if row["resetAfterSec"].as_f64().unwrap_or(0.) > 0. {
                        resets
                    } else {
                        0
                    },
                ));
            } else {
                out.push(note(label, count(left)));
            }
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
                    .gap(design(12.))
                    .items_center()
                    .child(div().w(design(180.)).child(ledger.name(id)))
                    .child(
                        div()
                            .flex_1()
                            .h(design(5.))
                            .rounded(design(3.))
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

#[cfg(test)]
mod tests {
    use super::{CREDENTIAL_EPOCH, Ledger, Scoria, TextInput};
    use gpui::{AppContext, TestAppContext};
    use serde_json::json;
    use std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };
    struct Profile(PathBuf);
    impl Profile {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("scoria-usage-ui-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            for (name, data) in [
                ("awake", json!({"on":false})),
                ("notify", json!({"on":false,"sound":false})),
                ("quick", json!({"on":false})),
            ] {
                std::fs::write(path.join(format!("{name}.json")), data.to_string()).unwrap();
            }
            Self(path)
        }
    }
    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tick(cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(31));
        cx.run_until_parked();
    }
    #[gpui::test]
    fn another_peer_credential_change_cancels_pending_accounts_and_late_results_cannot_replace_a_new_identity(
        cx: &mut TestAppContext,
    ) {
        let profile = Profile::new();
        let mut main = None;
        let mut peer = None;
        let _host = cx.add_window(|window, cx| {
            main = Some(cx.new(|cx| Scoria::new(profile.0.clone(), None, None, false, window, cx)));
            peer = Some(cx.new(|cx| Scoria::new(profile.0.clone(), None, None, false, window, cx)));
            TextInput::new("", true, cx)
        });
        let main = main.unwrap();
        let peer = peer.unwrap();
        let (old_out, old_input) = mpsc::channel();
        let old_cancel = main.update(cx, |this, cx| {
            this.read_only = true;
            this.usage.credential_epoch = CREDENTIAL_EPOCH.load(Ordering::Acquire);
            this.usage.epoch = 1;
            this.usage.busy = true;
            this.consume_usage(old_input, 1, this.usage.credential_epoch, cx);
            this.usage.cancel.clone()
        });
        peer.update(cx, |this, _| {
            this.read_only = true;
            this.invalidate_usage();
        });
        tick(cx);
        main.read_with(cx, |this, _| {
            assert!(!this.usage.busy);
            assert!(this.usage.accounts.is_empty());
            assert!(old_cancel.load(Ordering::Acquire));
            assert!(
                this.usage_account_rows(
                    "openai",
                    &Ledger::from_value(scoria::usage::blank()).unwrap()
                )
                .is_empty()
            );
        });
        let (new_out, new_input) = mpsc::channel();
        main.update(cx, |this, cx| {
            this.usage.epoch = 2;
            this.usage.busy = true;
            this.usage.cancel = Arc::new(AtomicBool::new(false));
            this.usage.credential_epoch = CREDENTIAL_EPOCH.load(Ordering::Acquire);
            this.consume_usage(new_input, 2, this.usage.credential_epoch, cx);
        });
        // An old vendor result can still arrive after cancellation. It must neither
        // paint old money nor clear the new query's busy/cancel state.
        let _ = old_out.send(vec![(
            "openai".into(),
            true,
            Some(json!({"available":999.})),
        )]);
        new_out
            .send(vec![(
                "openai".into(),
                true,
                Some(json!({"available":7.5})),
            )])
            .unwrap();
        tick(cx);
        main.read_with(cx, |this, _| {
            assert_eq!(this.usage.accounts["openai"]["available"], 7.5);
            assert!(!this.usage.busy);
            assert!(!this.usage.cancel.load(Ordering::Acquire));
            assert!(this.usage.connected.contains("openai"));
        });
        peer.update(cx, |this, _| this.invalidate_usage());
        main.read_with(cx, |this, _| {
            assert!(
                this.usage_account_rows(
                    "openai",
                    &Ledger::from_value(scoria::usage::blank()).unwrap()
                )
                .is_empty(),
                "A changed credential hides old figures before a refresh"
            );
        });
    }
}
