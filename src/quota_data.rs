use crate::design::colors::quota_brand;
use crate::token_usage::{UsageReader, UsageSnapshot, UsageTotals};
use serde_json::Value;
use skia_safe::Color;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Small positive balances must stay distinct from an exhausted quota.
pub(crate) fn remaining_number(fraction: f32) -> String {
    let percent = fraction * 100.0;
    if percent > 0.0 && percent < 1.0 { "<1".into() }
    else if (percent.round() - percent).abs() < 0.05 { format!("{percent:.0}") }
    else { format!("{percent:.1}") }
}

pub(crate) fn remaining_percent(fraction: f32) -> String {
    let mut number = remaining_number(fraction);
    number.push('%');
    number
}

/// Fixed taskbar slots reserve room for "100%" but not a fractional digit.
pub(crate) fn compact_percent(fraction: f32) -> String {
    if fraction > 0.0 && fraction < 0.01 { return "<1%".into(); }
    format!("{:.0}%", fraction * 100.0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaWindow {
    pub label: String,
    pub group: Option<String>,
    pub balance: Option<String>,
    pub remaining: Option<f32>, // 0.0..=1.0
    pub reset_text: String,
    pub resets_at: Option<f64>,
    pub window_minutes: Option<f64>,
    pub is_week: bool,
    pub is_5h: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentAccountQuota {
    pub id: String,
    pub current: bool,
    pub sample: String,
    pub cached: bool,
    pub label: String,
    pub usage_key: Option<String>,
    pub switch_id: Option<String>,
    pub plan: String,
    pub windows: Vec<QuotaWindow>,
}

/// 聚合后的单个 Agent 额度与本机用量（仅包含有真实账号信息的 Agent）
#[derive(Debug, Clone, PartialEq)]
pub struct AgentQuotaRecord {
    pub id: String,
    pub name: String,
    pub color: Color,
    pub glyph_idx: usize,
    pub primary_account: String,
    pub primary_plan: String,
    pub wk: Option<f32>,
    pub h5: Option<f32>,
    pub accounts: Vec<AgentAccountQuota>,
    pub today_usd: f64,
    pub today_unpriced: u64,
    pub today_tokens: u64,
    pub month_usd: f64,
    pub month_unpriced: u64,
    pub month_tokens: u64,
    pub has_usage_data: bool,
}

pub struct QuotaStore {
    legacy_dir: Option<PathBuf>,
    last_poll: Instant,
    preview_snapshot: bool,
    last_usage_poll: Instant,
    usage_settings: Value,
    pub agents: Vec<AgentQuotaRecord>,
    pub today_all_tokens: u64,
    pub today_all_output: u64,
    pub updated_label: String,
    pub usage: UsageSnapshot,
    pub usage_by_agent: Vec<AgentUsage>,
    pub account_snapshot: Value,
    pub token_display: Value,
    pub switch_feedback: String,
    pub price_refresh_status: String,
    token_config: Option<(PathBuf, crate::config::AppConfig)>,
    display_files: crate::token_prefs::DisplayFiles,
    exchange_refresh: Option<Instant>,
    price_refresh: Option<Instant>,
    price_refresh_in_flight: Option<std::sync::mpsc::Receiver<bool>>,
    switch_status: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    usage_reader: UsageReader,
    companion: Option<(PathBuf, u16)>,
    child: Option<Child>,
    retry: Option<Instant>,
    enabled: bool,
}

impl QuotaStore {
    pub fn new(legacy_multi_data: Option<PathBuf>) -> Self {
        let mut s = Self {
            legacy_dir: legacy_multi_data,
            last_poll: Instant::now() - std::time::Duration::from_secs(30),
            preview_snapshot: false,
            last_usage_poll: Instant::now(),
            usage_settings: Value::Null,
            agents: Vec::new(),
            today_all_tokens: 0,
            today_all_output: 0,
            updated_label: "未读取".into(),
            usage: UsageSnapshot::default(),
            usage_by_agent: Vec::new(),
            account_snapshot: Value::Null,
            token_display: Value::Null,
            switch_feedback: String::new(),
            price_refresh_status: String::new(),
            token_config: None,
            display_files: Default::default(),
            exchange_refresh: None,
            price_refresh: None,
            price_refresh_in_flight: None,
            switch_status: None,
            usage_reader: UsageReader::default(),
            companion: None,
            child: None,
            retry: None,
            enabled: true,
        };
        s.poll_now();
        s
    }

    pub fn configure_reader(&mut self, native: Option<(PathBuf, u16)>, enabled: bool) {
        self.companion = native;
        self.enabled = enabled;
        self.poll_now();
    }

    pub fn configure_tokens(&mut self, store: &crate::config::ConfigStore) {
        let cfg = &store.cfg;
        let native = &store.paths.native_dir;
        if self.token_config.as_ref().is_some_and(|(dir, old)| dir == native
            && old.token_currency == cfg.token_currency && old.token_rates == cfg.token_rates
            && old.token_archive == cfg.token_archive && old.token_rate == cfg.token_rate
            && old.token_subscriptions == cfg.token_subscriptions && old.token_prices == cfg.token_prices)
            && (self.companion.is_none() || !self.usage_settings.is_null()) {
            return;
        }
        self.display_files = crate::token_prefs::DisplayFiles::inspect(native, self.legacy_dir.as_deref());
        self.token_display = crate::token_prefs::read_display(cfg, native, self.legacy_dir.as_deref());
        self.token_config = Some((native.clone(), cfg.clone()));
        if self.companion.is_some() {
            let config = serde_json::json!({"tokenCurrency":cfg.token_currency,"tokenArchive":cfg.token_archive,
                "tokenRate":cfg.token_rate,"tokenRates":cfg.token_rates,"tokenSubscriptions":cfg.token_subscriptions,
                "tokenPrices":cfg.token_prices});
            if self.usage_settings != config {
                self.usage_settings = config.clone();
                self.usage_reader.configure(native, config);
            }
        }
    }

    pub fn switch_busy(&self) -> bool { self.switch_status.is_some() }

    pub fn refresh_prices_now(&mut self) {
        if self.price_refresh_in_flight.is_some() { return; }
        let Some(path) = self.token_config.as_ref().map(|(path, _)| path.clone()) else { return };
        self.price_refresh_status = "正在更新模型价目…".into();
        self.spawn_price_refresh(path, true);
    }

    fn spawn_price_refresh(&mut self, native: PathBuf, force: bool) {
        if self.price_refresh_in_flight.is_some() { return; }
        self.price_refresh = Some(Instant::now());
        let (send, recv) = std::sync::mpsc::channel();
        self.price_refresh_in_flight = Some(recv);
        std::thread::spawn(move || {
            let updated = crate::token_prefs::refresh_model_prices(&native, force);
            let _ = send.send(updated);
        });
    }

    pub fn switch_codex(&mut self, id: &str) {
        if self.switch_status.is_some() { return; }
        if !self.agents.iter().filter(|agent| agent.id == "codex")
            .flat_map(|agent| &agent.accounts).any(|account| account.switch_id.as_deref() == Some(id)) {
            self.switch_feedback = "请先刷新额度并确认账号授权有效".into();
            return;
        }
        let Some((native, _)) = self.companion.as_ref() else { return };
        let (native, legacy, id) = (native.clone(), self.legacy_dir.clone(), id.to_string());
        let (send, recv) = std::sync::mpsc::channel();
        self.switch_status = Some(recv);
        self.switch_feedback = "正在切换账号…".into();
        std::thread::spawn(move || { let _ = send.send(crate::tracked_accounts::switch_codex(&native, legacy.as_deref(), &id)); });
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.poll_now();
        }
    }

    pub fn poll_if_due(&mut self, antigravity_running: bool) {
        if self.preview_snapshot { return; }
        if let Some(result) = self.switch_status.as_ref().and_then(|r| r.try_recv().ok()) {
            self.switch_status = None;
            self.switch_feedback = result.err().unwrap_or_else(|| "已切换账号".into());
            self.poll_now();
        }
        if let Some(updated) = self.price_refresh_in_flight.as_ref().and_then(|r| r.try_recv().ok()) {
            self.price_refresh_in_flight = None;
            if updated {
                self.price_refresh_status = "模型价目已更新".into();
                self.refresh_display(true);
                self.poll_usage();
            } else if self.price_refresh_status == "正在更新模型价目…" {
                self.price_refresh_status = "更新失败，保留当前价目".into();
            }
        }
        if self.last_poll.elapsed().as_secs() >= 5 {
            self.poll_now();
        } else if (antigravity_running || self.usage_settings["tokenRate"] == true)
            && self.last_usage_poll.elapsed().as_millis() >= 850
        {
            self.poll_usage();
        }
    }

    fn refresh_display(&mut self, force: bool) {
        let Some((path, cfg)) = &self.token_config else { return; };
        let files = crate::token_prefs::DisplayFiles::inspect(path, self.legacy_dir.as_deref());
        if force || files != self.display_files {
            self.token_display = crate::token_prefs::read_display(cfg, path, self.legacy_dir.as_deref());
            self.display_files = files;
        }
    }

    pub fn poll_now(&mut self) {
        if self.preview_snapshot { return; }
        self.last_poll = Instant::now();
        self.refresh_display(false);
        let mut trigger_price: Option<PathBuf> = None;
        if let Some((path, cfg)) = &self.token_config {
            if self.companion.is_some() && cfg.token_currency != "USD"
                && self.exchange_refresh.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600))
            {
                self.exchange_refresh = Some(Instant::now());
                let path = path.clone();
                std::thread::spawn(move || crate::token_prefs::refresh_exchange(&path));
            }
            if self.companion.is_some() && self.price_refresh_in_flight.is_none() {
                let has_unpriced = self.usage.totals[0].unpriced > 0 || self.usage.totals[2].unpriced > 0;
                let interval = if has_unpriced { Duration::from_secs(900) } else { Duration::from_secs(3600) };
                if self.price_refresh.is_none_or(|at| at.elapsed() >= interval) {
                    trigger_price = Some(path.clone());
                }
            }
        }
        if let Some(path) = trigger_price {
            self.spawn_price_refresh(path, false);
        }
        self.poll_usage();
        let mut live = None;
        if let Some((dir, port)) = self.companion.clone() {
            if self.enabled { self.ensure_reader(&dir, port); }
            live = read_snapshot(&dir.join("builtin-plugins/codex-quota/snapshot.js"));
            if let Some(snapshot) = live.as_mut() {
                filter_cancelled_accounts(snapshot, &dir);
            }
        }
        self.account_snapshot = live.as_ref().map_or(Value::Null, |root|
            root["widget"]["view"]["agentAccounts"].clone());
        if !self.enabled {
            self.stop_reader();
            self.agents.clear();
            return;
        }

        self.agents = live.as_ref().and_then(|root| parse_codex_quota_snapshot(root, &self.usage)).unwrap_or_default();
        let now = crate::agent_hub::now_ms();
        self.updated_label = if live.as_ref().and_then(|state| state["at"].as_u64())
            .is_some_and(|at| now.saturating_sub(at) < 20_000)
        { "已同步".into() } else { "等待读取器".into() };
    }

    fn poll_usage(&mut self) {
        self.last_usage_poll = Instant::now();
        if let Some(recent) = self.usage_reader.poll() { self.apply_usage(recent); }
    }

    fn apply_usage(&mut self, recent: UsageSnapshot) {
        self.usage = recent;
        self.today_all_tokens = self.usage.totals[0].amount.total();
        self.today_all_output = self.usage.totals[0].amount.output;
        self.usage_by_agent = self.usage.by_agent.iter().map(|(&id, periods)| {
            let (name, color, _) = provider_meta(id);
            AgentUsage { id: id.into(), name: if name.is_empty() { id.into() } else { name.into() },
                color, periods: *periods }
        }).collect();
    }

    pub(crate) fn seed_monitor_preview(&mut self) {
        use crate::token_usage::TokenAmount;
        use serde_json::json;
        // Rendering every period and material can exceed the live reader's poll interval.
        self.preview_snapshot = true;

        let mut usage = UsageSnapshot { ready: true, ..UsageSnapshot::default() };
        for (id, base, cost, unpriced) in [
            ("codex", 46_500_000, 19.52, 0), ("agy", 24_800_000, 6.31, 1_700_000),
            ("claude", 12_500_000, 10.27, 0), ("dsh", 7_750_000, 1.12, 0),
            ("omp", 5_300_000, 1.92, 0), ("reasonix", 2_300_000, 0.0, 2_300_000),
        ] {
            let periods = [1, 3, 11].map(|factor| {
                let amount = base * factor;
                UsageTotals {
                    amount: TokenAmount { input: amount / 5, cached: amount * 7 / 10, write: amount / 50, output: amount * 8 / 100 },
                    usd: cost * factor as f64, unpriced: unpriced * factor,
                }
            });
            for (i, total) in periods.into_iter().enumerate() { usage.totals[i].add(total); }
            usage.by_agent.insert(id, periods);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        let win = |name, minutes, remaining, hours| json!({"name":name,"minutes":minutes,"remaining":remaining,"resetsAt":now + hours * 3600.0});
        let codex = json!({"status":"live","sampledAt":now,"account":{"label":"l***o@example.com","plan":"Team","usageKey":"preview-codex"},
            "windows":[win("5 小时",300,58,4.0),win("每周",10080,17,99.0)]});
        let mut snapshot = json!({"at":crate::agent_hub::now_ms(), "widget":{"view":codex}});
        snapshot["widget"]["view"]["agentAccounts"] = json!({
            "codexTracked":[{"id":"101","status":"cached","sampledAt":now - 80.0,"account":{"label":"s***u@example.com","plan":"Plus"},
                "windows":[win("5 小时",300,82,3.0),win("每周",10080,41,75.0)]}],
            "agy":{"status":"live","sampledAt":now,"account":{"label":"m***u@example.com","plan":"Google AI Pro"},"windows":[
                {"name":"每周","minutes":10080,"group":"Gemini","remaining":57.1,"resetsAt":now + 138000.0},
                {"name":"5 小时","minutes":300,"group":"Gemini","remaining":100,"resetsAt":now + 5400.0},
                {"name":"每周","minutes":10080,"group":"Claude / GPT","remaining":0,"resetsAt":now + 138000.0},
                {"name":"5 小时","minutes":300,"group":"Claude / GPT","disabled":true,"reason":"weekly_exhausted"}
            ]},
            "claude":{"status":"live","sampledAt":now,"account":{"label":"a***e@example.com","plan":"Max"},
                "windows":[win("5 小时",300,42,4.0),win("每周",10080,100,95.0)]},
            "dsh":{"status":"live","sampledAt":now,"account":{"label":"DeepSeek API","plan":""},"windows":[]}
        });
        self.apply_usage(usage);
        self.agents = parse_codex_quota_snapshot(&snapshot, &self.usage).unwrap_or_default();
        self.last_poll = Instant::now();
    }

    fn ensure_reader(&mut self, native: &Path, port: u16) {
        if let Some(child) = &mut self.child {
            if child.try_wait().is_ok_and(|status| status.is_none()) { return; }
            self.child = None;
        }
        if self.retry.is_some_and(|at| at.elapsed() < Duration::from_secs(15)) { return; }
        self.retry = Some(Instant::now());
        let Ok((python, script)) = crate::tracked_accounts::reader_files(self.legacy_dir.as_deref(), "app.py") else { return };
        self.child = Command::new(python).arg("-B").arg(script)
            .arg("--plugin-dir").arg(native.join("builtin-plugins/codex-quota"))
            .arg("--state-dir").arg(native.join("quota-reader"))
            .arg("--port").arg(port.to_string()).current_dir(native)
            .creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().ok();
    }

    fn stop_reader(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn format_tokens(amount: u64) -> String {
        if amount < 1000 { return amount.to_string(); }
        let (number, unit) = if amount >= 1_000_000_000 { (amount as f64 / 1e9, 'B') }
            else if amount >= 1_000_000 { (amount as f64 / 1e6, 'M') }
            else { (amount as f64 / 1e3, 'K') };
        let rounded = format!("{number:.1}");
        format!("{}{unit}", rounded.trim_end_matches(".0"))
    }

    pub fn format_estimate(usd: f64, tokens: u64, unpriced: u64) -> String {
        if tokens == 0 { "0".into() }
        else if unpriced >= tokens { "—".into() }
        else if unpriced > 0 { format!("≥ ${usd:.2}") }
        else { format!("≈ ${usd:.2}") }
    }

}

impl Drop for QuotaStore {
    fn drop(&mut self) {
        self.stop_reader();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentUsage {
    pub id: String,
    pub name: String,
    pub color: Color,
    pub periods: [UsageTotals; 3],
}

fn format_reset_eta(resets_at: Option<f64>) -> String {
    let Some(ts) = resets_at else {
        return String::new();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let diff = (ts - now).max(0.0) as u64;
    if diff < 60 {
        "即将重置".into()
    } else if diff < 3600 {
        format!("{} 分钟后重置", diff / 60)
    } else if diff < 86400 {
        let h = diff / 3600;
        let m = (diff % 3600) / 60;
        if m > 0 {
            format!("{h}时{m}分后重置")
        } else {
            format!("{h} 小时后重置")
        }
    } else {
        let d = diff / 86400;
        let h = (diff % 86400) / 3600;
        if h > 0 {
            format!("{d}天{h}时后重置")
        } else {
            format!("{d} 天后重置")
        }
    }
}

fn parse_windows(arr: &[Value], fresh: bool, now: f64) -> Vec<QuotaWindow> {
    let mut out = Vec::new();
    for w in arr {
        let name = w.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let key = w.get("key").and_then(|v| v.as_str()).unwrap_or("");
        let minutes = w.get("minutes").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let group = w.get("group").and_then(|v| v.as_str()).map(|s| s.to_string());
        let disabled = w.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false);
        let reset = w["resetsAt"].as_f64();
        let valid = fresh && reset.is_none_or(|value| value > now);
        let remaining = if disabled || !valid {
            None
        } else {
            w.get("remaining")
                .and_then(|v| v.as_f64())
                .map(|r| (r as f32 / 100.0).clamp(0.0, 1.0))
        };
        let is_5h = key == "5h" || (minutes >= 250.0 && minutes <= 360.0) || name.contains("5小时") || name.contains("5 小时") || name.contains("5h");
        let is_week = key == "week" || (minutes >= 9000.0 && minutes <= 11000.0) || name.contains("每周") || name.contains("Weekly");
        let reset_text = if disabled {
            match w["reason"].as_str() {
                Some("weekly_exhausted") => "每周额度已用尽，5 小时暂不可用".into(),
                Some("unavailable") | None => "暂不可用".into(),
                Some(reason) => reason.into(),
            }
        } else if !fresh {
            "等待读取最新额度".into()
        } else if !valid {
            "等待重置".into()
        } else {
            format_reset_eta(reset)
        };
        let window_label = if let Some(group) = &group {
            if let Some(label) = name.strip_prefix(group).map(str::trim).filter(|label| !label.is_empty()) {
                match label {
                    "Weekly" => "每周".into(),
                    "5h" => "5 小时".into(),
                    _ => label.into(),
                }
            } else if name == *group { String::new() } else { name }
        } else if name.is_empty() { key.to_string() } else { name };
        out.push(QuotaWindow {
            label: window_label,
            group,
            balance: (!disabled && valid).then(|| w["amount"].as_f64().map(|amount| {
                let currency = w["currency"].as_str().unwrap_or("");
                format!("{currency} {amount:.2}").trim().to_owned()
            })).flatten(),
            remaining,
            reset_text,
            resets_at: reset,
            window_minutes: if minutes.is_finite() && minutes > 0.0 { Some(minutes) }
                else if is_5h { Some(300.0) } else if is_week { Some(10080.0) } else { None },
            is_week,
            is_5h,
        });
    }
    out
}

fn parse_account_item(item: &Value, now: f64, current: bool) -> Option<AgentAccountQuota> {
    if matches!(item["status"].as_str(), Some("pending" | "failed" | "disabled")) { return None; }
    let acc = &item["account"];
    let label = acc["label"].as_str().filter(|s| !s.trim().is_empty())
        .or_else(|| item["label"].as_str().filter(|s| !s.trim().is_empty()))
        .map(str::to_owned).or_else(|| {
            // Key-based services may only return a balance, with no email or profile.
            if current || !matches!(item["status"].as_str(), Some("live" | "cached"))
                || !item["windows"].as_array().is_some_and(|w| !w.is_empty()) { return None; }
            item["id"].as_str().filter(|id| !id.is_empty()).map(crate::tracked_accounts::account_label)
        })?;
    let plan = acc
        .get("plan")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let windows = item
        .get("windows")
        .and_then(|v| v.as_array())
        .map(|a| parse_windows(a, matches!(item["status"].as_str(), Some("live" | "cached"))
            && item["sampledAt"].as_f64().is_some_and(|at| now - at <= 300.0), now))
        .unwrap_or_default();
    let cached = item["status"] == "cached";
    let age = item["sampledAt"].as_f64().map(|at| (now - at).max(0.0) as u64);
    let elapsed = age.map(|age| match age {
        0..=59 => "刚刚更新".into(),
        60..=3599 => format!("{}分钟前更新", age / 60),
        _ => format!("{}小时前更新", age / 3600),
    }).unwrap_or_default();
    let sample = if cached && !elapsed.is_empty() { format!("上次读数 · {elapsed}") } else { elapsed };
    Some(AgentAccountQuota {
        id: item["identity"].as_str().or_else(|| item["id"].as_str())
            .filter(|id| !id.is_empty()).unwrap_or(&label).to_owned(),
        current,
        usage_key: acc["usageKey"].as_str().map(str::to_owned),
        switch_id: (!current && item["source"] != "token-monitor" && item["status"] == "live"
            && age.is_some_and(|value| value <= 300)).then(|| item["id"].as_str())
            .flatten().filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).map(str::to_owned),
        sample,
        cached,
        label,
        plan,
        windows,
    })
}

pub fn agent_style(id: &str) -> (&str, Color) {
    let (name, color, _) = provider_meta(id);
    (if name.is_empty() { id } else { name }, color)
}

fn provider_meta(id: &str) -> (&'static str, Color, usize) {
    let (name, glyph) = match id {
        "codex" => ("Codex", 0),
        "claude" => ("Claude Code", 1),
        "agy" => ("Antigravity", 2),
        "cursor" => ("Cursor", 0),
        "copilot" => ("Copilot", 0),
        "kimi" => ("Kimi Code", 1),
        "moonshot" => ("Kimi API", 0),
        "synthetic" => ("Synthetic", 0),
        "kilo" => ("Kilo Code", 0),
        "minimax" => ("MiniMax", 0),
        "openrouter" => ("OpenRouter", 0),
        "factory" => ("Factory Droid", 0),
        "grok" => ("Grok", 0),
        "opencode" => ("OpenCode", 0),
        "zcode" => ("Z.ai / GLM", 0),
        "dsh" => ("DeepSeek", 0),
        "omp" => ("oh-my-pi", 0),
        "reasonix" => ("Reasonix", 0),
        "workbuddy" => ("WorkBuddy", 0),
        _ => ("", 0),
    };
    (name, quota_brand(id), glyph)
}

fn read_snapshot(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    let json_str = &raw[start..=end];
    serde_json::from_str(json_str).ok()
}

fn filter_cancelled_accounts(root: &mut Value, data: &Path) {
    let Some(accounts) = root.pointer_mut("/widget/view/agentAccounts").and_then(Value::as_object_mut) else { return; };
    accounts.remove("codexManaged");
    for key in ["codexTracked", "tracked", "trackedAccounts"] {
        if let Some(rows) = accounts.get_mut(key).and_then(Value::as_array_mut) {
            rows.retain(|item| {
                let provider = if key == "codexTracked" { "codex" } else { item["provider"].as_str().unwrap_or("") };
                item["id"].as_str().is_some_and(|id| crate::tracked_accounts::has_active_credentials(data, provider, id))
            });
        }
    }
}

fn parse_codex_quota_snapshot(root: &Value, usage: &UsageSnapshot) -> Option<Vec<AgentQuotaRecord>> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    let view = root.get("widget")?.get("view")?;

    let mut grouped: HashMap<String, Vec<AgentAccountQuota>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut push_acc = |provider: &str, item: &Value, current: bool| {
        let Some(mut acc) = parse_account_item(item, now, current) else { return };
        if provider != "codex" { acc.switch_id = None; }
        let entry = grouped.entry(provider.to_string()).or_default();
        // Older error snapshots omitted identity. Never merge by masked e-mail alone.
        let duplicate = entry.iter_mut().find(|a| a.id == acc.id || (provider == "codex" && a.current
            && (view["identity"].as_str().is_none() || item["identity"].as_str().is_none())
            && a.usage_key.as_deref().is_some_and(|key| !key.is_empty() && Some(key) == acc.usage_key.as_deref())
            && a.label.eq_ignore_ascii_case(&acc.label)));
        if let Some(existing) = duplicate {
            let usable = |a: &AgentAccountQuota| a.windows.iter().any(|w| w.remaining.is_some() || w.balance.is_some());
            if provider == "codex" && usable(&acc) && (!usable(existing) || existing.cached && !acc.cached) {
                // Keep the local account's identity and never offer to switch to itself.
                if existing.current {
                    acc.current = true;
                    acc.switch_id = None;
                    acc.id.clone_from(&existing.id);
                }
                *existing = acc;
            }
        } else {
            entry.push(acc);
        }
        if !order.iter().any(|k| k == provider) {
            order.push(provider.to_string());
        }
    };

    // 1. 主 Codex 账号（view 顶层）
    push_acc("codex", view, true);

    if let Some(aa) = view.get("agentAccounts") {
        if let Some(arr) = aa["codexTracked"].as_array() {
            for item in arr {
                push_acc("codex", item, false);
            }
        }
        for (provider, item) in aa.as_object().into_iter().flatten() {
            push_acc(provider, item, true);
        }
        if let Some(arr) = aa.get("tracked").or_else(|| aa.get("trackedAccounts")).and_then(|v| v.as_array()) {
            for item in arr {
                let provider = item
                    .get("provider")
                    .and_then(|v| v.as_str())
                    .unwrap_or("other");
                push_acc(provider, item, false);
            }
        }
    }

    let mut records = Vec::new();
    for id in order {
        let Some(accounts) = grouped.remove(&id) else {
            continue;
        };
        if accounts.is_empty() {
            continue;
        }
        let (name, color, glyph_idx) = provider_meta(&id);
        let primary = &accounts[0];
        let (h5, wk) = same_account_limits(&accounts);
        let [today, _, month] = usage.by_agent.get(id.as_str()).copied().unwrap_or_default();

        records.push(AgentQuotaRecord {
            id: id.clone(),
            name: if name.is_empty() { id.clone() } else { name.into() },
            color,
            glyph_idx,
            primary_account: primary.label.clone(),
            primary_plan: primary.plan.clone(),
            wk,
            h5,
            accounts,
            today_usd: today.usd,
            today_unpriced: today.unpriced,
            today_tokens: today.amount.total(),
            month_usd: month.usd,
            month_unpriced: month.unpriced,
            month_tokens: month.amount.total(),
            has_usage_data: today.amount.total() > 0 || month.amount.total() > 0,
        });
    }
    Some(records)
}

pub fn display_plan(plan: &str) -> &str {
    if plan.trim().eq_ignore_ascii_case("Google AI Pro") { "Pro" } else { plan }
}

pub fn compact_model_group(group: &str) -> &str {
    match group {
        "Gemini Models" => "Gemini",
        "Claude and GPT models" => "Claude / GPT",
        _ => group,
    }
}

fn same_account_limits(accounts: &[AgentAccountQuota]) -> (Option<f32>, Option<f32>) {
    accounts.iter().find_map(|account| {
        let h5 = account.windows.iter().filter(|window| window.is_5h).find_map(|window| window.remaining);
        let wk = account.windows.iter().filter(|window| window.is_week).find_map(|window| window.remaining);
        (h5.is_some() || wk.is_some()).then_some((h5, wk))
    }).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unrelated_settings_click_keeps_snapshot_until_poll_but_currency_is_immediate() {
        let base = std::env::temp_dir().join(format!("ciallo-rate-cache-{}", std::process::id()));
        let mut store = crate::config::ConfigStore::load_from(crate::config::DataPaths::for_program(base.clone(), None));
        let dir = &store.paths.native_dir;
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("token-rates.json");
        let mut quota = QuotaStore::new(None);
        store.cfg.token_rates.clear();
        store.cfg.token_currency = "CNY".into();
        std::fs::write(&path, br#"{"rates":{"CNY":7}}"#).unwrap();
        quota.configure_tokens(&store);
        assert_eq!(quota.token_display["rate"], 7);
        std::fs::write(&path, br#"{"rates":{"CNY":8.25}}"#).unwrap();
        store.cfg.tasklet_width = 440.0;
        quota.configure_tokens(&store);
        assert_eq!(quota.token_display["rate"], 7);
        quota.poll_now();
        assert_eq!(quota.token_display["rate"], 8.25);
        store.cfg.token_currency = "USD".into();
        quota.configure_tokens(&store);
        assert_eq!(quota.token_display["currency"], "USD");
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn tracked_api_balances_without_emails_stay_distinct_and_visible() {
        let now = crate::agent_hub::now_ms() as f64 / 1000.0;
        let root = json!({"widget":{"view":{"agentAccounts":{"tracked":[
            {"provider":"moonshot", "id":"701", "status":"live", "sampledAt":now,
             "account":{"label":"","plan":"API"}, "windows":[{"key":"balance","currency":"CNY","amount":0}]},
            {"provider":"moonshot", "id":"702", "status":"live", "sampledAt":now,
             "windows":[{"key":"balance","currency":"CNY","amount":42.5}]},
            {"provider":"moonshot", "id":"703", "status":"unavailable"}
        ]}}}});
        let agents = parse_codex_quota_snapshot(&root, &UsageSnapshot::default()).unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].accounts.len(), 2);
        assert_ne!(agents[0].accounts[0].label, agents[0].accounts[1].label);
        assert_eq!(agents[0].accounts[0].windows[0].balance.as_deref(), Some("CNY 0.00"));
        assert_eq!(agents[0].accounts[1].windows[0].balance.as_deref(), Some("CNY 42.50"));
    }

    #[test]
    fn codex_failures_merge_by_identity_and_keep_the_best_same_account_reading() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
        let mut view = json!({"status":"network", "identity":"a",
            "account":{"label":"t***t@example.test","usageKey":"workspace-a"},
            "agentAccounts":{"codexTracked":[
                {"id":"1", "status":"timeout", "account":{"label":"t***t@example.test","usageKey":"workspace-a"}},
                {"id":"2", "identity":"b", "status":"network", "account":{"label":"t***t@example.test","usageKey":"workspace-b"}}
            ]}});
        let parse = |view: &Value| parse_codex_quota_snapshot(&json!({"widget":{"view":view}}),
            &UsageSnapshot::default()).unwrap().remove(0);
        let agent = parse(&view);
        assert_eq!(agent.accounts.len(), 2);
        assert!(agent.accounts[0].current);
        assert_eq!(agent.accounts[1].id, "b");
        assert!(agent.h5.is_none());

        let tracked = &mut view["agentAccounts"]["codexTracked"][0];
        tracked["identity"] = json!("a");
        tracked["status"] = json!("live");
        tracked["sampledAt"] = json!(now);
        tracked["windows"] = json!([{"minutes":300,"remaining":77}]);
        let agent = parse(&view);
        assert_eq!(agent.accounts.len(), 2);
        assert_eq!(agent.h5, Some(0.77));
        assert_eq!(agent.accounts[0].windows[0].remaining, Some(0.77));
        assert!(agent.accounts[0].current && agent.accounts[0].switch_id.is_none());
    }

    #[test]
    fn failed_or_stale_codex_accounts_cannot_replace_the_local_login() {
        let account = |status, sampled| parse_account_item(&json!({"id":"100", "status":status, "sampledAt":sampled,
            "account":{"label":"Test"}, "windows":[{"key":"5h","remaining":50}]}), 1000.0, false).unwrap();
        assert_eq!(account("live", 980).switch_id.as_deref(), Some("100"));
        assert!(account("authentication", 980).switch_id.is_none());
        assert!(account("unavailable", 980).switch_id.is_none());
        assert!(account("live", 10).switch_id.is_none());
    }

    #[test]
    fn subscription_without_week_or_five_hour_limit_has_a_taskbar_reading() {
        let now = crate::agent_hub::now_ms() as f64 / 1000.0;
        let root = json!({"widget":{"view":{"agentAccounts":{"tracked":[{
            "provider":"synthetic", "id":"18", "status":"live", "sampledAt":now,
            "windows":[{"key":"subscription","remaining":75}]
        }]}}}});
        let agents = parse_codex_quota_snapshot(&root, &UsageSnapshot::default()).unwrap();
        assert_eq!(crate::account_quota_view::primary_reading(&agents[0]).0, "75%");
        let mut compact = agents[0].clone();
        for (remaining, short, full) in [(0.0, "0%", "0%"), (0.003, "<1%", "<1%"),
            (0.0099, "<1%", "<1%"), (0.01, "1%", "1%"), (0.182, "18%", "18.2%"), (1.0, "100%", "100%")]
        {
            compact.h5 = Some(remaining);
            assert_eq!(crate::account_quota_view::primary_reading(&compact).0, short);
            assert_eq!(remaining_percent(remaining), full);
        }
        assert_eq!((agents[0].h5, agents[0].wk), (None, None));
    }

    #[test]
    fn cancelling_tracking_also_filters_an_in_flight_snapshot() {
        let root = std::env::temp_dir().join(format!("waku-tracking-cancel-{}", std::process::id()));
        let folder = root.join("tracked-accounts/42");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("credential.dat"), b"fixture").unwrap();
        std::fs::write(folder.join("metadata.json"), br#"{"provider":"agy","method":"browser"}"#).unwrap();
        let now = crate::agent_hub::now_ms() as f64 / 1000.0;
        let snapshot = serde_json::json!({"widget":{"view":{"agentAccounts":{"tracked":[{
            "provider":"agy","id":"42","status":"live","sampledAt":now,"account":{"label":"Tracked"},
            "windows":[{"name":"Gemini Models Weekly","group":"Gemini Models","key":"week","remaining":57.1},
                {"name":"Claude and GPT models 5h","group":"Claude and GPT models","key":"5h","remaining":100,"disabled":true}]
        }]}}}});
        let mut before = snapshot.clone();
        filter_cancelled_accounts(&mut before, &root);
        let records = parse_codex_quota_snapshot(&before, &UsageSnapshot::default()).unwrap();
        assert_eq!(records[0].accounts[0].windows[0].label, "每周");
        assert_eq!(records[0].accounts[0].windows[1].remaining, None);
        assert_eq!(crate::tracked_accounts::rows(&root, &before["widget"]["view"]["agentAccounts"]).len(), 1);

        crate::tracked_accounts::apply(&root, None, &crate::tracked_accounts::Action::Stop("agy".into(), "42".into()), None, "international").unwrap();
        let mut after = snapshot;
        filter_cancelled_accounts(&mut after, &root);
        assert!(parse_codex_quota_snapshot(&after, &UsageSnapshot::default()).unwrap().is_empty());
        assert!(crate::tracked_accounts::rows(&root, &after["widget"]["view"]["agentAccounts"]).is_empty());
        for file in [folder.join("metadata.json"), folder.join("disabled"), root.join("quota-reader/control.json")] {
            std::fs::remove_file(file).unwrap();
        }
        for dir in [folder, root.join("tracked-accounts"), root.join("quota-reader"), root] {
            std::fs::remove_dir(dir).unwrap();
        }
    }

    #[test]
    fn ring_values_stay_on_one_account_and_disabled_is_unavailable() {
        let read = |name, windows| parse_account_item(
            &json!({"status":"live","sampledAt":10,"account":{"label":name},"windows":windows}),
            10.0, true
        ).unwrap();
        let first = read("one", json!([{"key":"5h","remaining":0},{"key":"week","remaining":100,"disabled":true,"reason":"weekly_exhausted"}]));
        let second = read("two", json!([{"key":"week","remaining":100}]));
        assert_eq!(same_account_limits(&[first.clone(), second]), (Some(0.0), None));
        assert_eq!(first.windows[1].remaining, None);
        assert_ne!(first.windows[1].reset_text, "");
        let expired = read("past", json!([{"key":"week","remaining":100,"resetsAt":10}]));
        assert_eq!(same_account_limits(&[expired]), (None, None));
    }

    #[test]
    fn usd_estimates_distinguish_known_partial_and_missing_prices() {
        assert_eq!(QuotaStore::format_estimate(0.0, 0, 0), "0");
        assert_eq!(QuotaStore::format_estimate(0.0, 20, 20), "—");
        assert_eq!(QuotaStore::format_estimate(12.8, 80, 5), "≥ $12.80");
        assert_eq!(QuotaStore::format_estimate(42.3, 80, 0), "≈ $42.30");
    }
}
