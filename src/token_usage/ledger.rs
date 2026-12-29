// Bounded aggregates over the existing token reader's lines. No transcript copy,
// additional watcher or model request. Account attribution needs a log id.
use std::{collections::{BTreeMap, BTreeSet, HashMap, HashSet}, path::{Path, PathBuf}};
use serde_json::{json, Value};
use serde::{Deserialize, Serialize};

const DAY: u64 = 86_400_000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Amount { input: u64, cached: u64, write: u64, write_hour: u64, output: u64 }
impl Amount {
    fn total(self) -> u64 { self.input + self.cached + self.write + self.output }
    fn merge(&mut self, other: Self) {
        self.input += other.input;
        self.cached += other.cached;
        self.write += other.write;
        self.write_hour += other.write_hour;
        self.output += other.output;
    }
    fn delta(self, before: Self) -> Self {
        Self { input:self.input.saturating_sub(before.input), cached:self.cached.saturating_sub(before.cached),
            output:self.output.saturating_sub(before.output), ..Self::default() }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Sum {
    amount: Amount, cost:f64, unpriced:u64,
    #[serde(default)] timed_output: u64,
    #[serde(default)] timed_ms: u64,
}
impl Sum {
    #[cfg(test)]
    fn new(n:Amount, model:&str, custom:&Value) -> Self {
        Self::new_with_remote(n, model, custom, &BTreeMap::new())
    }
    fn new_with_remote(n:Amount, model:&str, custom:&Value, remote:&BTreeMap<String, [f64; 4]>) -> Self {
        let mut sum = Self { amount: n, ..Self::default() };
        if let (Some(input), Some(cached), Some(write), Some(output)) = (
            custom["input"].as_f64(), custom["cached"].as_f64(),
            custom["write"].as_f64(), custom["output"].as_f64(),
        ) {
            sum.cost = (n.input as f64*input + n.cached as f64*cached + n.write as f64*write + n.output as f64*output)/1e6;
        } else if let Some([input, cached, write, output]) = lookup_remote_price(model, remote) {
            let write_1h = write.max(input * 2.0);
            sum.cost = (n.input as f64*input + n.cached as f64*cached + n.output as f64*output
                + n.write.saturating_sub(n.write_hour) as f64*write + n.write_hour as f64*write_1h)/1e6;
        } else if let Some((input, cached, output)) = price(model) {
            sum.cost = (n.input as f64*input + n.cached as f64*cached + n.output as f64*output
                + n.write.saturating_sub(n.write_hour) as f64*input*1.25 + n.write_hour as f64*input*2.0)/1e6;
        } else { sum.unpriced = n.total(); }
        sum
    }
    fn merge(&mut self, other: Self) {
        self.amount.merge(other.amount);
        self.cost += other.cost;
        self.unpriced += other.unpriced;
        self.timed_output += other.timed_output;
        self.timed_ms += other.timed_ms;
    }
    fn average(&self) -> Option<f64> {
        (self.timed_ms > 0).then(|| self.timed_output as f64 * 1000.0 / self.timed_ms as f64)
    }
    fn json(&self) -> Value {
        let Amount { input, cached, write, output, .. } = self.amount;
        let total = self.amount.total();
        let prompt = input + cached + write;
        let share = |n| if total == 0 { 0.0 } else { n as f64 / total as f64 };
        json!({"tokens":total,"input":input,"cached":cached,"write":write,"output":output,
            "avgTps":self.average(),"timedOutput":self.timed_output,"timedMs":self.timed_ms,
            "shares":[share(input),share(cached),share(write),share(output)],
            "cacheHit":(prompt > 0).then(|| cached as f64 / prompt as f64),
            "costUsd":self.cost,"unpricedTokens":self.unpriced})
    }
}
#[derive(Default)]
struct Session {
    desktop_activity: super::codex_activity::Reader,
    receipt_rounds: Vec<ReceiptRound>,
    agy_command: Option<crate::antigravity::CommandStep>,
    agy_question: Option<super::DesktopQuestion>,
    model:String, previous:Amount, last: u64, started: u64,
    project:String, tools: Vec<String>,
    account:String, session_id:String, counted_turn:u64,
}

#[derive(Debug, Clone, PartialEq)]
struct ReceiptRound {
    turn: Option<String>,
    start: u64,
    last: u64,
    next_start: Option<u64>,
    sum: Sum,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct ReceiptRounds {
    scanned_at: u64,
    sessions: BTreeMap<(String, String), Vec<ReceiptRound>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReceiptUsage {
    pub tokens: u64,
    pub usd: Option<f64>,
}

impl ReceiptRounds {
    pub(crate) fn lookup(&self, agent: &str, session: &str, turn: Option<&str>, start: u64, end: u64) -> Option<ReceiptUsage> {
        // A snapshot taken before the completion hook may only contain the first few calls.
        if self.scanned_at < end { return None; }
        let rows = self.sessions.get(&(agent.to_owned(), session.to_owned()))?;
        let mut matches = rows.iter().filter(|r| match (r.turn.as_deref(), turn) {
            (Some(a), Some(b)) => a == b,
            _ => r.start.abs_diff(start) <= 5_000 && r.start <= end && r.last <= end
                && r.next_start.is_none_or(|next| end < next),
        });
        let sum = matches.next()?.sum;
        if matches.next().is_some() || sum.amount.total() == 0 { return None; }
        Some(ReceiptUsage { tokens: sum.amount.total(), usd: (sum.unpriced == 0).then_some(sum.cost) })
    }
}
type Ranking = BTreeMap<(String,String),Sum>;

#[derive(Default)]
struct Day {
    agents: BTreeMap<String,Sum>,
    hours: BTreeMap<u64,Sum>,
    models: Ranking,
    tools: Ranking,
    projects: Ranking,
    accounts: BTreeMap<String,Sum>,
    turns:u64, worked_ms:u64, has_untimed_usage:bool,
}

#[derive(Default)]
struct Period {
    sum: Sum,
    agents: BTreeMap<String, Sum>,
    models: Ranking,
    active_days: u64,
    turns: u64,
    worked_ms: u64,
    partial_activity: bool,
    peak: Option<(String, Sum)>,
}

impl Period {
    fn add(&mut self, date: &str, sum: Sum, live: Option<&Day>, archived: &BTreeMap<String, Sum>) {
        if sum.amount.total() == 0 { return; }
        self.sum.merge(sum);
        self.active_days += 1;
        if self.peak.as_ref().is_none_or(|(_, peak)| sum.amount.total() > peak.amount.total()) {
            self.peak = Some((date.into(), sum));
        }
        if let Some(day) = live {
            self.turns += day.turns;
            self.worked_ms += day.worked_ms;
            self.partial_activity |= day.has_untimed_usage;
            merge(&mut self.models, &day.models);
            merge(&mut self.agents, &day.agents);
        }
        for (agent, usage) in archived {
            // Checkpoints retain agent totals, but do not identify the model or turns.
            self.agents.entry(agent.clone()).or_default().merge(*usage);
            self.models.entry(("归档/其他".into(), agent.clone())).or_default().merge(*usage);
            self.partial_activity = true;
        }
    }

    fn summary(&self) -> Value {
        let mut value = self.sum.json();
        value["activeDays"] = json!(self.active_days);
        value["peakDay"] = json!(self.peak.as_ref().map(|(date, sum)| json!({
            "date": date, "tokens": sum.amount.total(), "costUsd": sum.cost
        })));
        value
    }

    fn json(self, start: String, end: &str) -> Value {
        let mut value = self.summary();
        value["turns"] = json!(self.turns);
        value["workedMs"] = json!(self.worked_ms);
        value["partialActivity"] = json!(self.partial_activity);
        value["startDate"] = json!(start);
        value["endDate"] = json!(end);
        value["models"] = rank(self.models);
        value["agents"] = rank(self.agents.into_iter().map(|(id, sum)| ((id.clone(), id), sum)).collect());
        value
    }
}

#[derive(Default, Serialize, Deserialize)]
struct FileTotals {
    cursor: u64,
    agent: String,
    days: BTreeMap<String,Sum>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accounts: BTreeMap<String,BTreeMap<String,Sum>>,
}
#[derive(Default)]
struct Log { agent: String, project: String, model: String, last: u64, today: Sum, total: Sum }

#[derive(Debug, Default, Clone, PartialEq)]
struct Daily {
    agents: BTreeMap<String,Sum>,
    accounts: BTreeMap<String,Sum>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct DailyUsage(Vec<(String,Daily)>);
impl DailyUsage {
    pub(crate) fn series(&self, agent: &str, usage_key: Option<&str>, is_local: bool) -> Value {
        let account = usage_key.filter(|key| !key.is_empty()).map(|key| format!("{agent}:{key}"));
        let exact = account.as_ref().is_some_and(|key| self.0.iter().any(|(_, day)| day.accounts.contains_key(key)));
        // Providers with account-aware logs never fall back to the machine total.
        let prefix = format!("{agent}:");
        let local = !exact && is_local && !matches!(agent, "codex" | "claude")
            && !self.0.iter().any(|(_, day)| day.accounts.keys().any(|key| key.starts_with(&prefix)));
        if !exact && !local { return Value::Null; }
        let mut has_usage = false;
        let days: Vec<_> = self.0.iter().map(|(date, day)| {
            let sum = if local { day.agents.get(agent) } else { account.as_ref().and_then(|key| day.accounts.get(key)) }
                .copied().unwrap_or_default();
            let tokens = sum.amount.total();
            has_usage |= tokens > 0;
            json!({"date":date,"tokens":tokens,"costUsd":sum.cost,"unpricedTokens":sum.unpriced,"avgTps":sum.average()})
        }).collect();
        if has_usage { json!({"local":local,"days":days}) } else { Value::Null }
    }
}

#[derive(Default)]
pub(crate) struct Ledger {
    pub antigravity_projects: HashMap<String, String>,
    day:u64, month:u64, oldest:u64, utc_day:u64, date:String,
    days:BTreeMap<String,Day>,
    readers:HashMap<PathBuf,Session>, ids:HashSet<String>,
    files:BTreeMap<PathBuf,FileTotals>, previous:BTreeMap<PathBuf,FileTotals>,
    logs:HashMap<PathBuf,Log>, rates:HashMap<(String,String),(u64,f64)>, prices:Value,
    remote_prices: BTreeMap<String, [f64; 4]>,
    prices_at: String,
    dirty:bool, archive_loaded:bool,
}
impl Ledger {
    pub fn start(&mut self, day:u64, date:&str) {
        self.day=day;
        let number=date.rsplit('-').next().and_then(|s|s.parse::<u64>().ok()).unwrap_or(1).clamp(1,31);
        self.month=day.saturating_sub((number-1)*86_400_000);
        self.oldest=day.saturating_sub(364*DAY);
        self.utc_day=super::parse_time(&format!("{date}T00:00:00Z")).unwrap_or(day);
        self.date=date.to_owned();
    }
    pub fn since(&self)->u64 {self.oldest}

    pub fn configure(&mut self, dir: &Path, archive: bool, prices: Value) {
        self.prices = prices;
        if let Some((updated, remote)) = crate::token_prefs::read_price_cache(dir) {
            self.remote_prices = remote;
            self.prices_at = updated;
        } else {
            self.remote_prices.clear();
            self.prices_at.clear();
        }
        if !archive {
            self.previous.clear();
            self.archive_loaded = false;
        } else if !self.archive_loaded {
            self.previous = std::fs::read(dir.join("token-days.json")).ok()
                .and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default();
            self.archive_loaded = true;
            self.dirty = true;
        }
    }

    pub fn remote_prices_snapshot(&self) -> (Value, BTreeMap<String, [f64; 4]>) {
        (self.prices.clone(), self.remote_prices.clone())
    }

    pub fn cursor(&mut self, path: &Path, cursor: u64) {
        if let Some(file) = self.files.get_mut(path) {
            self.dirty |= file.cursor != cursor;
            file.cursor = cursor;
        }
    }

    pub fn persist(&mut self, dir: &Path) {
        if !self.archive_loaded || !self.dirty { return; }
        let oldest = date_of(self.utc_day.saturating_sub(364 * DAY));
        self.previous.retain(|_, file| {
            file.days.retain(|day, _| day >= &oldest);
            file.accounts.retain(|day, _| day >= &oldest);
            !file.days.is_empty()
        });
        for (path, file) in &self.files {
            // Preserve the pre-existing checkpoint until a large live file has
            // caught up with it, so a restart midway through a read loses nothing.
            if self.previous.get(path).is_some_and(|saved| saved.cursor > file.cursor && path.metadata().is_ok_and(|m| m.len() >= saved.cursor)) {
                continue;
            }
            let days = file.days.range(oldest.clone()..).map(|(day, sum)| (day.clone(), *sum)).collect();
            let accounts = file.accounts.range(oldest.clone()..).map(|(day, accounts)| (day.clone(), accounts.clone())).collect();
            self.previous.insert(path.clone(), FileTotals { cursor: file.cursor, agent: file.agent.clone(), days, accounts });
        }
        let temp = dir.join("token-days.tmp");
        self.dirty = serde_json::to_vec(&self.previous).ok().is_none_or(|body|
            std::fs::write(&temp, body).and_then(|()| std::fs::rename(&temp, dir.join("token-days.json"))).is_err());
    }

    pub fn line(&mut self, agent:&str, path:&Path, line:&str) {
        let Ok(e)=serde_json::from_str::<Value>(line) else {return};
        let reader = self.readers.entry(path.to_path_buf()).or_default();
        if agent == "codex" {
            reader.desktop_activity.record(&e, || stamp(&e));
        } else if agent == "agy" {
            if reader.session_id.is_empty() {
                reader.session_id = crate::antigravity::transcript_session(path).unwrap_or_default().into();
            }
            match e["type"].as_str() {
                Some("PLANNER_RESPONSE") => {
                    reader.agy_question = e["tool_calls"].as_array().into_iter().flatten()
                        .find(|c| c["name"].as_str().is_some_and(crate::antigravity::question_tool)).map(|c| super::DesktopQuestion {
                            agent: "agy", session: reader.session_id.clone(), project: reader.project.clone(),
                            questions: crate::agent_hub::parse_questions(&c["args"]),
                            at: stamp(&e), detail: crate::agent_hub::question_detail(&c["args"]),
                            call: c["id"].as_str().map(str::to_owned), asynchronous: false,
                        });
                }
                Some("USER_INPUT" | "GENERIC" | "ERROR_MESSAGE") => reader.agy_question = None,
                _ => {}
            }
            match e["type"].as_str() {
                Some("USER_INPUT") => reader.agy_command = None,
                Some("PLANNER_RESPONSE") => reader.agy_command = crate::antigravity::CommandStep::from_response(&e, stamp(&e)),
                _ => {}
            }
        }
        reader.context(agent, &e);
        reader.observe_receipt_start(agent, &e);
        let Some((amount, id, mut at, model)) = reader.amount(agent, path, &e) else { return };
        let has_hour = at != 0;
        if at == 0 && agent == "reasonix" {
            at = path.file_stem().and_then(|s| s.to_str())
                .and_then(|s| super::parse_time(&format!("{s}T00:00:00Z")))
                .map(|at| (at as i64 + self.day as i64 - self.utc_day as i64).max(1) as u64).unwrap_or(0);
        }
        if at<self.oldest || amount.total()==0{return;}
        if agent!="codex" && agent!="reasonix" && (id.is_empty() || !self.ids.insert(format!("{agent}:{id}"))){return;}
        let custom = lookup_custom_price(&self.prices, &model);
        let mut sum = Sum::new_with_remote(amount, &model, custom, &self.remote_prices);
        let elapsed = reader.measure(if has_hour { at } else { 0 }, &mut sum);
        let event_turn = e["payload"]["turn_id"].as_str().or_else(|| e["turn_id"].as_str());
        if let Some(round) = reader.receipt_rounds.iter_mut().rev().find(|round|
            at >= round.start && event_turn.zip(round.turn.as_deref()).map_or_else(
                || round.next_start.is_none_or(|next| at < next), |(event, current)| event == current))
            .filter(|_| e["isSidechain"] != true)
        {
            round.sum.merge(sum);
            round.last = round.last.max(at);
        }
        let local = (at as i64 - self.day as i64 + self.utc_day as i64).max(0) as u64;
        let date = date_of(local);
        let project = if reader.project.is_empty() { project_of(agent, path) } else { reader.project.clone() };
        let day = self.days.entry(date.clone()).or_default();
        if reader.started > reader.counted_turn && at >= reader.started {
            day.turns += 1;
            reader.counted_turn = reader.started;
        }
        day.agents.entry(agent.into()).or_default().merge(sum);
        let account = (!reader.account.is_empty()).then(|| format!("{agent}:{}",reader.account));
        if let Some(ref key) = account {
            day.accounts.entry(key.clone()).or_default().merge(sum);
        }
        if has_hour {
            day.hours.entry(local / 3_600_000 % 24).or_default().merge(sum);
        } else {
            day.has_untimed_usage = true;
        }
        let alias = custom["alias"].as_str().filter(|s| !s.is_empty()).unwrap_or(if model.is_empty() {"未知模型"} else {&model});
        day.models.entry((alias.into(),agent.into())).or_default().merge(sum);
        day.projects.entry((project.clone(),agent.into())).or_default().merge(sum);
        for tool in &reader.tools { day.tools.entry((tool.clone(),agent.into())).or_default().merge(sum); }
        reader.tools.clear();
        if let Some(ms) = elapsed { day.worked_ms += ms; }
        if !reader.session_id.is_empty() && sum.timed_ms > 0 && crate::agent_hub::now_ms().abs_diff(at) < 15_000 {
            let rate = self.rates.entry((agent.into(),reader.session_id.clone())).or_default();
            if at > rate.0 { *rate = (at, sum.average().unwrap_or_default()); }
        }
        let file = self.files.entry(path.to_path_buf()).or_default();
        file.agent = agent.into();
        if let Some(key) = account {
            file.accounts.entry(date.clone()).or_default().entry(key).or_default().merge(sum);
        }
        file.days.entry(date).or_default().merge(sum);
        self.dirty = true;
        if agent != "reasonix" {
            let log = self.logs.entry(path.to_path_buf()).or_default();
            log.agent = agent.into(); log.project = project; log.last = log.last.max(at);
            if !model.is_empty() { log.model = alias.to_owned(); }
            log.total.merge(sum);
            if at >= self.day { log.today.merge(sum); }
        }
    }

    fn deleted(&self) -> impl Iterator<Item = (&PathBuf, &FileTotals)> {
        self.previous.iter().filter(|(path, _)| !self.files.contains_key(*path)
            && matches!(path.try_exists(), Ok(false)))
    }

    pub(super) fn receipt_rounds(&self, now: u64) -> ReceiptRounds {
        let mut result = ReceiptRounds { scanned_at: now, ..Default::default() };
        for (path, reader) in &self.readers {
            if reader.session_id.is_empty() || reader.receipt_rounds.is_empty() { continue; }
            let Some(log) = self.logs.get(path) else { continue };
            if path.components().any(|part| part.as_os_str() == "subagents") { continue; }
            for round in reader.receipt_rounds.iter().filter(|r| now.saturating_sub(r.last) <= 1_800_000) {
                result.sessions.entry((log.agent.clone(), reader.session_id.clone())).or_default().push(round.clone());
            }
        }
        result
    }

    pub(super) fn daily_usage(&self) -> DailyUsage {
        if self.date.is_empty() { return DailyUsage(Vec::new()); }
        let mut days: BTreeMap<_,_> = (0..14).rev()
            .map(|ago| (date_of(self.utc_day.saturating_sub(ago * DAY)), Daily::default())).collect();
        for (date, daily) in &mut days {
            if let Some(day) = self.days.get(date) {
                merge(&mut daily.agents, &day.agents);
                merge(&mut daily.accounts, &day.accounts);
            }
        }
        let first = date_of(self.utc_day.saturating_sub(13 * DAY));
        for (_, file) in self.deleted() {
            for (date, sum) in file.days.range(first.clone()..=self.date.clone()) {
                if let Some(daily) = days.get_mut(date) {
                    daily.agents.entry(file.agent.clone()).or_default().merge(*sum);
                    if let Some(accounts) = file.accounts.get(date) { merge(&mut daily.accounts, accounts); }
                }
            }
        }
        DailyUsage(days.into_iter().collect())
    }

    pub fn desktop_activity(&self, now: u64) -> Vec<super::DesktopActivity> {
        let mut active: Vec<_> = self.readers.values()
            .filter_map(|reader| reader.desktop_activity.active(&reader.session_id, now))
            .collect();
        active.sort_by(|a, b| b.since.cmp(&a.since).then_with(|| a.session.cmp(&b.session)));
        active
    }

    pub fn desktop_questions(&self, now: u64) -> Vec<super::DesktopQuestion> {
        self.readers.values().filter_map(|reader|
            reader.desktop_activity.question(&reader.session_id, &reader.project, now)
                .or_else(|| reader.agy_question.as_ref().filter(|q|
                    !q.session.is_empty() && now.saturating_sub(q.at) < 3_600_000).cloned())
        ).collect()
    }

    pub fn desktop_results(&self, now: u64) -> Vec<super::DesktopResult> {
        self.readers.values().filter_map(|reader|
            reader.desktop_activity.result(&reader.session_id, &reader.project, now)
        ).collect()
    }

    pub fn desktop_aborts(&self, now: u64) -> Vec<super::DesktopAborted> {
        self.readers.values().filter_map(|reader|
            reader.desktop_activity.aborted(&reader.session_id, now)
        ).collect()
    }

    pub fn codex_delegated(&self) -> BTreeSet<String> {
        self.readers.values()
            .filter(|reader| !reader.session_id.is_empty() && reader.desktop_activity.delegated_review())
            .map(|reader| reader.session_id.clone())
            .collect()
    }

    pub fn agy_commands(&self, now: u64) -> BTreeMap<String, crate::antigravity::CommandStep> {
        let mut commands = BTreeMap::new();
        for reader in self.readers.values().filter(|reader| !reader.session_id.is_empty()) {
            if let Some(command) = reader.agy_command.as_ref().filter(|step| now.saturating_sub(step.at) < 25 * 60 * 1000) {
                let existing = commands.entry(reader.session_id.clone()).or_insert_with(|| command.clone());
                if command.at > existing.at { *existing = command.clone(); }
            }
        }
        commands
    }

    pub fn rates(&mut self, now: u64) -> Value {
        self.rates.retain(|_,(at,_)| now.abs_diff(*at) < 15_000);
        json!(self.rates.iter().map(|((agent,id), (at, rate))|
            (format!("{agent}:{id}"), json!({"at":at,"rate":rate.round().max(1.)})))
            .collect::<BTreeMap<_,_>>())
    }

    pub fn json(&self)->Value {
        if self.date.is_empty() { return Value::Null; }
        let deleted = self.deleted().map(|(_, file)| file).collect::<Vec<_>>();
        let period = |since: &str| {
            let mut day = Day::default();
            for (_, row) in self.days.range(since.to_owned()..=self.date.clone()) {
                merge(&mut day.agents, &row.agents);
                merge(&mut day.accounts, &row.accounts);
            }
            for file in &deleted {
                for (date, sum) in file.days.range(since.to_owned()..=self.date.clone()) {
                    day.agents.entry(file.agent.clone()).or_default().merge(*sum);
                    if let Some(accounts) = file.accounts.get(date) { merge(&mut day.accounts, accounts); }
                }
            }
            let mut result = total(&day.agents).json();
            result["agents"] = json!(day.agents.iter().map(|(id, sum)| (id, sum.json())).collect::<BTreeMap<_,_>>());
            result["accounts"] = json!(day.accounts.iter().map(|(id, sum)| (id, sum.json())).collect::<BTreeMap<_,_>>());
            result
        };
        let prices_at = if self.prices_at.is_empty() { "2026-12-20" } else { self.prices_at.as_str() };
        json!({"today":period(&self.date),
            "week":period(&date_of(self.utc_day.saturating_sub(6*DAY))),
            "month":period(&date_of(self.utc_day.saturating_sub(self.day.saturating_sub(self.month)))),
            "currency":"USD","basis":"standard-api-estimate","pricesAt":prices_at})
    }

    fn display_project<'a>(&'a self, agent: &str, project: &'a str) -> &'a str {
        if agent == "agy" {
            if let Some(name) = self.antigravity_projects.get(project) { return name; }
            if crate::antigravity::opaque_project_id(project) { return "未识别项目"; }
        }
        project
    }

    fn display_session<'a>(&'a self, path: &'a Path, log: &'a Log) -> Option<&'a str> {
        if log.agent == "agy" { Some(self.display_project(&log.agent, &log.project)) }
        else { session_name(path, &log.agent) }
    }

    pub fn statistics(&self) -> Value {
        if self.date.is_empty() { return json!({}); }
        let mut result = self.json();
        let day = self.days.get(&self.date);
        result["turns"] = json!(day.map(|day|day.turns));
        result["workedMs"] = json!(day.map(|day|day.worked_ms));
        result["hours"] = json!((0..24).map(|h| day.and_then(|day| day.hours.get(&h)).copied().unwrap_or_default().json()).collect::<Vec<_>>());
        let mut top = self.logs.iter().filter(|(path, log)| log.today.amount.total() > 0 && path.is_file()).collect::<Vec<_>>();
        top.sort_by_key(|(path, log)| (std::cmp::Reverse(log.today.amount.total()), *path));
        let mut groups = BTreeMap::<(&str, &str), (Sum, Vec<usize>)>::new();
        result["sessions"] = Value::Array(top.into_iter().enumerate().map(|(index, (path, log))| {
            let project = self.display_project(&log.agent, &log.project);
            let group = groups.entry((&log.agent, project)).or_default();
            group.0.merge(log.today);
            group.1.push(index);
            json!({"id":log_id(path),"agent":log.agent,"project":project,"model":log.model,
                "name":self.display_session(path,log),"last":log.last,"usage":log.today.json()})
        }).collect());
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|(_, (sum, _))| std::cmp::Reverse(sum.amount.total()));
        result["todayProjects"] = Value::Array(groups.into_iter().map(|((agent, project), (sum, indices))|
            json!({"id":format!("{agent}:{project}"),"agent":agent,"project":project,
                "usage":sum.json(),"sessions":indices})).collect());
        let mut daily: BTreeMap<String, BTreeMap<String,Sum>> = BTreeMap::new();
        for (date, row) in &self.days { daily.insert(date.clone(), row.agents.clone()); }
        for (_, file) in self.deleted() {
            for (date, sum) in &file.days {
                daily.entry(date.clone()).or_default().entry(file.agent.clone()).or_default().merge(*sum);
            }
        }
        let month = date_of(self.utc_day.saturating_sub(self.day.saturating_sub(self.month)));
        result["rankings"] = json!([self.date.clone(), date_of(self.utc_day.saturating_sub(6*DAY)), month].iter().map(|since|{
            let mut aggregate = Day::default();
            for (_, row) in self.days.range(since.clone()..=self.date.clone()) {
                merge(&mut aggregate.models, &row.models);
                merge(&mut aggregate.tools, &row.tools);
                for ((project, agent), value) in &row.projects {
                    let label = self.display_project(agent, project).to_owned();
                    aggregate.projects.entry((label, agent.clone())).or_default().merge(*value);
                }
            }
            let mut sum = Sum::default();
            for (_, agents) in daily.range(since.clone()..=self.date.clone()) { sum.merge(total(agents)); }
            json!({"total":sum.json(),"models":rank(aggregate.models),"tools":rank(aggregate.tools),"projects":rank(aggregate.projects)})
        }).collect::<Vec<_>>());
        self.add_calendar(&mut result);
        result
    }

    fn add_calendar(&self, result: &mut Value) {
        let mut periods = [("week", 7, Period::default()), ("month", 30, Period::default()),
            ("year", 365, Period::default())];
        let mut streak = 0;
        let first = date_of(self.utc_day.saturating_sub(364 * DAY));
        let mut archived = BTreeMap::<String, BTreeMap<String,Sum>>::new();
        for (_, file) in self.deleted() {
            for (date, sum) in file.days.range(first.clone()..=self.date.clone()) {
                archived.entry(date.clone()).or_default().entry(file.agent.clone()).or_default().merge(*sum);
            }
        }
        let out: Vec<_> = (0..365).rev().map(|ago| {
            let date = date_of(self.utc_day.saturating_sub(ago * DAY));
            let day = self.days.get(&date);
            let archive = archived.remove(&date).unwrap_or_default();
            let mut agents = archive.clone();
            if let Some(day) = day { merge(&mut agents, &day.agents); }
            let sum = total(&agents);
            let tokens = sum.amount.total();
            for (_, length, period) in &mut periods {
                if ago < *length { period.add(&date, sum, day, &archive); }
            }
            if tokens > 0 {
                streak += 1;
            } else if ago != 0 {
                // Today's still in progress. A current streak may end yesterday.
                streak = 0;
            }
            let sum_value = sum.json();
            let agents: BTreeMap<_,_> = agents.into_iter().map(|(id, n)|
                (id,json!({"tokens":n.amount.total(),"costUsd":n.cost,"unpricedTokens":n.unpriced,"avgTps":n.average()}))).collect();
            let mut row = json!({"date":date,"tokens":tokens,"costUsd":sum.cost,"unpricedTokens":sum.unpriced,
                "cacheHit":sum_value["cacheHit"],"agents":agents,"avgTps":sum.average()});
            if ago < 30 {
                let hours = day.map(|d| &d.hours);
                let partial = !archive.is_empty() || day.is_some_and(|day| day.has_untimed_usage);
                row["partialHours"] = json!(partial);
                row["buckets"] = time_buckets(hours, 4, partial);
                if ago < 7 { row["hours"] = time_buckets(hours, 1, partial); }
                if ago < 14 {
                    let entries = hours.into_iter().flatten();
                    row["candle"] = candle(entries.clone().map(|(&h, s)| (h, s.amount.total()))
                        .filter(|&(_, n)| n > 0), |n| n as f64);
                    row["costCandle"] = candle(entries.filter(|(_, s)| s.amount.total() > s.unpriced)
                        .map(|(&h, s)| (h, s.cost)), |cost| cost);
                }
            }
            row
        }).collect();
        result["days"] = Value::Array(out);
        for (name, length, aggregate) in periods {
            let start = date_of(self.utc_day.saturating_sub((length - 1) * DAY));
            if name == "year" {
                let mut legacy = aggregate.summary();
                legacy["streak"] = json!(streak);
                result["year"] = legacy;
            }
            result["periods"][name] = aggregate.json(start, &self.date);
        }
    }

    pub(super) fn all_sessions(&self) -> Value {
        let mut latest: Vec<_> = self.logs.iter().collect();
        latest.sort_unstable_by_key(|(path, log)| (std::cmp::Reverse(log.last), *path));
        json!(latest.into_iter().filter(|(path, _)| path.is_file()).take(100).map(|(path, log)|
            json!({"id":log_id(path),"agent":log.agent,"project":self.display_project(&log.agent,&log.project),"model":log.model,
                "name":self.display_session(path,log),"last":log.last,"usage":log.total.json(),"todayUsage":log.today.json()}))
            .collect::<Vec<_>>())
    }

    pub(super) fn round_sources(&self, statistics: &Value) -> BTreeMap<String,(PathBuf,String)> {
        let ids: HashSet<_> = ["sessions", "allSessions"].iter().flat_map(|key| statistics[key].as_array().into_iter().flatten())
            .filter_map(|item| item["id"].as_str()).collect();
        self.logs.iter().filter_map(|(path, log)| {
            let id = log_id(path);
            ids.contains(id.as_str()).then(|| (id, (path.clone(), log.agent.clone())))
        }).collect()
    }
}

fn session_name<'a>(path: &'a Path, agent: &str) -> Option<&'a str> {
    let name = match agent {
        "agy" | "dsh" => path.parent().and_then(Path::file_name),
        _ => path.file_stem(),
    };
    name.and_then(|name| name.to_str())
}

fn time_buckets(hours: Option<&BTreeMap<u64, Sum>>, width: u64, partial: bool) -> Value {
    Value::Array((0..24 / width).map(|index| {
        let start = index * width;
        let mut sum = Sum::default();
        for (_, value) in hours.into_iter().flat_map(|hours| hours.range(start..start + width)) {
            sum.merge(*value);
        }
        // Unplaced daily usage could fall in any unobserved bucket.
        if partial && sum.amount.total() == 0 { Value::Null } else { sum.json() }
    }).collect())
}

fn candle<T: Copy + PartialOrd + Serialize>(
    mut hours: impl Iterator<Item = (u64, T)>, numeric: impl Fn(T) -> f64,
) -> Value {
    let Some((mut peak_hour, open)) = hours.next() else { return Value::Null; };
    let (mut high, mut low, mut close) = (open, open, open);
    let mut total = numeric(open);
    let mut count = 1;
    for (hour, n) in hours {
        if n > high { high = n; peak_hour = hour; }
        if n < low { low = n; }
        close = n;
        total += numeric(n);
        count += 1;
    }
    json!({"open":open,"high":high,"low":low,"close":close,"avg":total / f64::from(count),"peakHour":peak_hour})
}

fn merge<K: Ord + Clone>(into: &mut BTreeMap<K, Sum>, source: &BTreeMap<K, Sum>) {
    for (key, sum) in source { into.entry(key.clone()).or_default().merge(*sum); }
}

fn total<K>(source: &BTreeMap<K, Sum>) -> Sum {
    let mut sum = Sum::default();
    for value in source.values() { sum.merge(*value); }
    sum
}

fn rank(source: Ranking) -> Value {
    let mut grouped: BTreeMap<String, (Sum, String, u64)> = BTreeMap::new();
    for ((name, agent), usage) in source {
        let (sum, leading, leading_tokens) = grouped.entry(name).or_default();
        sum.merge(usage);
        let tokens = usage.amount.total();
        if tokens > *leading_tokens {
            *leading = agent;
            *leading_tokens = tokens;
        }
    }
    let mut rows = grouped.into_iter().collect::<Vec<_>>();
    rows.sort_by_key(|(_, (sum, _, _))| std::cmp::Reverse(sum.amount.total()));
    json!(rows.into_iter().map(|(name, (sum, agent, _))| json!({"name":name,"agent":agent,"usage":sum.json()})).collect::<Vec<_>>())
}

fn date_of(ms:u64) -> String {
    let z = (ms / DAY) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe/1460 + doe/36524 - doe/146096)/365;
    let doy = doe - (365*yoe + yoe/4 - yoe/100);
    let mp = (5*doy + 2)/153;
    let d = doy - (153*mp + 2)/5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = yoe + era*400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn project_of(agent:&str,path:&Path) -> String {
    let ancestor = if agent == "agy" { 3 } else if agent == "dsh" { 2 } else { 1 };
    let name = if agent == "codex" { None } else { path.ancestors().nth(ancestor).and_then(Path::file_name) };
    name.and_then(|name| name.to_str()).unwrap_or("未知项目").into()
}

fn log_id(path:&Path)->String { super::hash_account(&path.to_string_lossy()).unwrap_or_default() }


#[derive(Clone, Copy, PartialEq)]
enum PromptSource { Native, CodexEvent, CodexResponse }

fn user_prompt<'a>(agent: &str, e: &'a Value) -> Option<(PromptSource, Option<&'a str>)> {
    let p = &e["payload"];
    let message = if agent == "dsh" { &e["data"]["message"] } else { &e["message"] };
    let content = message.get("content").or_else(|| p.get("content")).or_else(|| e.get("content"));
    let text = || content.and_then(|value| value.as_str().or_else(|| value.as_array()?.iter()
        .find_map(|part| part["text"].as_str())));
    if agent == "codex" {
        if p["type"] == "user_message" { return Some((PromptSource::CodexEvent, p["message"].as_str().or_else(text))); }
        if e["type"] == "response_item" && p["role"] == "user" {
            let real = |input: &&str| !input.trim().is_empty() && ![
                "<environment_context>", "# AGENTS.md instructions for", "<permissions instructions>",
            ].iter().any(|prefix| input.trim_start().starts_with(prefix));
            let prompt = p["content"].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str())
                .find(real);
            let image = p["content"].as_array().into_iter().flatten().any(|part| part["type"] == "input_image");
            return (prompt.is_some() || image).then_some((PromptSource::CodexResponse, prompt));
        }
    }
    if agent == "agy" && e["type"] == "USER_INPUT" {
        let prompt = text().map(|raw| raw.split_once("<USER_REQUEST>").and_then(|(_, tail)| tail.split_once("</USER_REQUEST>"))
            .map_or(raw, |(request, _)| request));
        return Some((PromptSource::Native, prompt));
    }
    let user = matches!(e["type"].as_str(), Some("user" | "user/message")) || message["role"] == "user";
    if !user || e["isMeta"] == true || e["isSynthetic"] == true { return None; }
    if let Some(parts) = content.and_then(Value::as_array) {
        // Claude sends local tool results as synthetic user messages.
        if parts.iter().any(|part| matches!(part["type"].as_str(), Some("tool_result" | "toolResult"))) {
            return None;
        }
    }
    Some((PromptSource::Native, text().or_else(|| message.as_str())))
}

fn prompt_summary(text: &str) -> String {
    let clean = text.replace("\\\r\n", " ").replace("\\\n", " ").replace("\\n\\n", " ")
        .replace("\\r\\n", " ").replace("\\\"", "\"").replace("\\*", "*").replace("\\`", "`");
    let summary: String = clean.split_whitespace().flat_map(|word| word.chars().chain([' '])).take(160).collect();
    summary.trim_end().to_owned()
}
impl Session {
    // Match the live rate's window. Keep the numerator paired with its duration,
    // so missing timestamps and idle gaps never inflate aggregate throughput.
    fn measure(&mut self, at: u64, sample: &mut Sum) -> Option<u64> {
        let start = self.last.max(self.started);
        self.last = self.last.max(at);
        let ms = at.checked_sub(start)?;
        if start == 0 || ms > 120_000 { return None; }
        if ms >= 250 && sample.amount.output > 0 {
            sample.timed_output = sample.amount.output;
            sample.timed_ms = ms;
        }
        Some(ms)
    }

    fn observe_receipt_start(&mut self, agent: &str, event: &Value) {
        let payload = &event["payload"];
        let id = if agent == "codex" {
            if payload["type"] != "task_started" && event["type"] != "turn_context" { return; }
            let Some(id) = payload["turn_id"].as_str().filter(|s| !s.is_empty()) else { return };
            if payload["root_turn_id"].as_str().is_some_and(|root| root != id)
                || self.receipt_rounds.iter().any(|r| r.turn.as_deref() == Some(id)) { return; }
            Some(id.to_owned())
        } else {
            if event["isSidechain"] == true || user_prompt(agent, event).is_none() { return; }
            event["turn_id"].as_str().map(str::to_owned)
        };
        let start = stamp(event);
        if start == 0 || self.receipt_rounds.last().is_some_and(|r| r.start > start) { return; }
        if let Some(previous) = self.receipt_rounds.last_mut() { previous.next_start = Some(start); }
        if self.receipt_rounds.len() == 2 { self.receipt_rounds.remove(0); }
        self.receipt_rounds.push(ReceiptRound { turn: id, start, last: start, next_start: None, sum: Sum::default() });
    }

    fn context(&mut self, agent:&str, e:&Value) {
        let p = &e["payload"];
        if self.session_id.is_empty() {
            let id = if e["type"]=="session_meta" { p["id"].as_str() }
            else if agent == "omp" && e["type"] == "session" { e["id"].as_str() } else {
                e["sessionId"].as_str().or_else(||e["session_id"].as_str())
                    .or_else(||e["conversation_id"].as_str())
            };
            if let Some(id) = id.filter(|id|!id.is_empty()) { self.session_id = id.to_owned(); }
        }
        let cwd = p["cwd"].as_str().or_else(||e["cwd"].as_str())
            .or_else(||e["data"]["cwd"].as_str());
        if let Some(cwd) = cwd {
            self.project = cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(cwd).to_owned();
        }
        let creator_account = (agent == "codex" && e["type"] == "session_meta")
            .then(|| p["creator_account_id"].as_str()).flatten()
            .filter(|id| !id.trim().is_empty());
        if let Some(id) = creator_account.or_else(|| p["account_id"].as_str())
            .or_else(|| e["accountUuid"].as_str()).map(str::trim).filter(|id| !id.is_empty()) {
            self.account = super::hash_account(id).unwrap_or_default();
        }
        let model = if e["type"] == "turn_context" {
            &p["model"]
        } else if agent == "codex" && e["type"] == "event_msg" && p["type"] == "thread_settings_applied" {
            &p["thread_settings"]["model"]
        } else {
            &Value::Null
        };
        if let Some(model) = model.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            self.model = model.to_owned();
        }
        let message = if agent == "dsh" { &e["data"]["message"] } else { &e["message"] };
        let content = message.get("content").or_else(||p.get("content")).or_else(||e.get("content"));
        if user_prompt(agent, e).is_some() || p["type"] == "task_started" && self.started <= self.last {
            self.started = stamp(e);
        }
        let tool = |v: &Value| matches!(v["type"].as_str(), Some("tool_use"|"toolCall"|"function_call"|"custom_tool_call"));
        let agy_calls = (agent == "agy").then(|| e["tool_calls"].as_array()).flatten();
        for item in std::iter::once(p).chain(content.and_then(Value::as_array).into_iter().flatten())
            .filter(|item| tool(item)).chain(agy_calls.into_iter().flatten()) {
            if let Some(name) = item["name"].as_str().filter(|s| !s.is_empty() && s.len() < 160) {
                if !self.tools.iter().any(|tool| tool == name) { self.tools.push(name.to_owned()); }
            }
        }
    }

    fn amount(&mut self, agent:&str, path:&Path, e:&Value)->Option<(Amount,String,u64,String)> {
        let at=stamp(e);
        let mut model=e["model"].as_str().or_else(||e["message"]["model"].as_str()).unwrap_or("").to_string();
        let n=|u:&Value,k:&str|u[k].as_u64().unwrap_or(0);
        let (amount,id)=match agent {
            "codex"=>{
                let u=&e["payload"]["info"]["total_token_usage"];
                if e["payload"]["type"]!="token_count" || !u.is_object(){return None;}
                let input=n(u,"input_tokens"); let cached=n(u,"cached_input_tokens").min(input);
                let total=Amount{input:input-cached,cached,output:n(u,"output_tokens"),..Amount::default()};
                // Repeated snapshots contribute zero, including rate-limit-only events.
                let delta=total.delta(self.previous);self.previous=total;
                model=self.model.clone(); (delta,String::new())
            }
            "claude"=>{
                let u=&e["message"]["usage"];
                if e["type"]!="assistant" || !u.is_object(){return None;}
                (Amount{input:n(u,"input_tokens"),cached:n(u,"cache_read_input_tokens"),
                    write:n(u,"cache_creation_input_tokens"),write_hour:n(&u["cache_creation"],"ephemeral_1h_input_tokens").min(n(u,"cache_creation_input_tokens")),
                    output:n(u,"output_tokens")},e["message"]["id"].as_str().unwrap_or("").to_string())
            }
            "agy"=>{
                let index=e["step_index"].as_u64()?;
                (Amount{input:n(&e,"input_tokens"),cached:n(&e,"cache_read_tokens"),output:n(&e,"output_tokens"),..Amount::default()},format!("{}:{index}",path.display()))
            }
            "dsh"=>{
                if e["type"]!="assistant/message" {return None;}
                let u=&e["data"]["usage"];
                model=e["data"]["message"]["model"].as_str().or_else(||e["data"]["model"].as_str()).unwrap_or("").to_string();
                (Amount{input:n(u,"inputTokens"),cached:n(u,"cacheReadTokens"),write:n(u,"cacheWriteTokens"),output:n(u,"outputTokens"),..Amount::default()},e["data"]["message"]["id"].as_str().unwrap_or("").to_string())
            }
            "omp"=>{
                let u=if e["type"]=="model_usage" {&e["usage"]} else if e["type"]=="message" && e["message"]["role"]=="assistant" {&e["message"]["usage"]} else{return None};
                let id=e["id"].as_str().or_else(||e["message"]["id"].as_str())?;
                (Amount{input:n(u,"input"),cached:n(u,"cacheRead"),write:n(u,"cacheWrite"),output:n(u,"output"),..Amount::default()},format!("{}:{id}",path.display()))
            }
            "reasonix"=>{
                if e["turn"]==true || !e["total"].is_number(){return None;}
                (Amount{input:n(&e,"prompt"),output:n(&e,"completion"),..Amount::default()},String::new())
            }
            _=>return None,
        };
        Some((amount,id,at,model))
    }
}

fn stamp(e:&Value)->u64 {
    e["timestamp"].as_str().or_else(||e["created_at"].as_str()).and_then(super::parse_time)
        .or_else(||e["time"].as_u64()).or_else(||e["ts"].as_u64()).unwrap_or(0)
}


#[derive(Default)]
struct Round {
    started: u64,
    ended: u64,
    prompt: String,
    model: String,
    usage: Sum,
    input: Option<(PromptSource, [u8; 32])>,
    mirrored: bool,
}
impl Round {
    fn finish(&mut self, tools: &mut Vec<String>, rows: &mut Vec<Value>) {
        let round = std::mem::take(self);
        let tools = std::mem::take(tools);
        if round.input.is_none() && round.usage.amount.total() == 0 { return; }
        let at = if round.started > 0 { round.started } else { round.ended };
        rows.push(json!({"at":at,"startedAt":at,"endedAt":round.ended.max(at),"prompt":round.prompt,
            "model":round.model,"tools":tools,"usage":round.usage.json()}));
    }
}

#[cfg(test)]
pub(super) fn rounds(agent: &str, path: &Path) -> Result<Value, String> {
    rounds_with_prices(agent, path, &Value::Null, &BTreeMap::new())
}

pub(super) fn rounds_with_prices(agent: &str, path: &Path, custom_prices: &Value, remote_prices: &BTreeMap<String, [f64; 4]>) -> Result<Value,String> {
    let full = path.with_file_name("transcript_full.jsonl");
    let path = if agent == "agy" && full.is_file() { full.as_path() } else { path };
    let mut reader = Session::default();
    let mut round = Round::default();
    let mut turn_id = String::new();
    let mut rows = Vec::new();
    let mut ids = HashSet::new();
    let mut cursor = 0;
    let decoder = path.extension().is_some_and(|ext| ext == "zstd").then(crate::token_zstd::Zstd::load).flatten();
    loop {
        let (text, to) = if path.extension().is_some_and(|ext| ext == "zstd") { super::new_frames(path, cursor, decoder.as_ref()) }
            else { super::new_lines(path, cursor) }.ok_or("会话日志已不可用")?;
        if to <= cursor { break; }
        cursor = to;
        for line in text.lines() {
            let Ok(event) = serde_json::from_str::<Value>(line) else { continue };
            let at = stamp(&event);
            if agent == "codex" {
                let p = &event["payload"];
                let next = p["turn_id"].as_str().unwrap_or("");
                if p["type"] == "task_started" && (next.is_empty() || next != turn_id)
                    || event["type"] == "turn_context" && !turn_id.is_empty() && !next.is_empty() && turn_id != next {
                    round.finish(&mut reader.tools, &mut rows);
                    round.started = at;
                }
                if p["type"] == "task_started" || event["type"] == "turn_context" && !next.is_empty() {
                    turn_id = next.to_owned();
                }
                if p["type"] == "task_complete" { round.ended = round.ended.max(at); }
            }
            if let Some((source, prompt)) = user_prompt(agent, &event) {
                let text = prompt.unwrap_or("");
                let hash = super::sha256(text.trim().as_bytes()).unwrap_or_default();
                let mirror = !round.mirrored && source != PromptSource::Native
                    && round.input.is_some_and(|(previous, other)| previous != source && other == hash);
                if mirror {
                    round.mirrored = true;
                } else {
                    if round.input.is_some() || (round.started == 0 && round.usage.amount.total() > 0) {
                        round.finish(&mut reader.tools, &mut rows);
                    }
                    if at > 0 { round.started = at; }
                    round.input = Some((source, hash));
                    round.prompt = prompt_summary(text);
                }
            }
            reader.context(agent, &event);
            let Some((amount, id, at, model)) = reader.amount(agent, path, &event) else { continue };
            if amount.total() == 0 || (!id.is_empty() && !ids.insert(id)) { continue; }
            let custom = lookup_custom_price(custom_prices, &model);
            let mut sample = Sum::new_with_remote(amount, &model, custom, remote_prices);
            reader.measure(at, &mut sample);
            round.usage.merge(sample);
            round.ended = round.ended.max(at);
            if round.model.is_empty() { round.model = model; }
        }
    }
    round.finish(&mut reader.tools, &mut rows);
    Ok(json!(rows))
}

fn lookup_custom_price<'a>(prices: &'a Value, model: &str) -> &'a Value {
    if !prices[model].is_null() {
        return &prices[model];
    }
    let Some(map) = prices.as_object() else { return &Value::Null };
    let norm = model.trim().rsplit('/').next().unwrap_or(model).trim().to_ascii_lowercase();
    if norm.is_empty() { return &Value::Null; }
    map.iter()
        .find(|(k, _)| k.trim().rsplit('/').next().unwrap_or(k).trim().eq_ignore_ascii_case(&norm))
        .map(|(_, v)| v)
        .unwrap_or(&Value::Null)
}

fn normalize_version_separators(norm: &str) -> String {
    // 将数字之间的版本号分隔符 '.' 统一转为 '-'，兼容 claude-opus-5.5 <-> claude-opus-5-5，
    // 且不会把日期后缀 -20261201 误转为点号。
    let bytes = norm.as_bytes();
    let mut out = String::with_capacity(norm.len());
    for (i, ch) in norm.char_indices() {
        let prev_digit = i > 0 && bytes[i - 1].is_ascii_digit();
        let next_digit = i + ch.len_utf8() < bytes.len() && bytes[i + ch.len_utf8()].is_ascii_digit();
        if ch == '.' && prev_digit && next_digit {
            out.push('-');
        } else {
            out.push(ch);
        }
    }
    out
}

fn lookup_remote_price(model: &str, remote: &BTreeMap<String, [f64; 4]>) -> Option<[f64; 4]> {
    if remote.is_empty() { return None; }
    let raw = model.trim().rsplit('/').next()?.trim().to_ascii_lowercase();
    let norm = raw.split(':').next().unwrap_or(&raw);
    if norm.is_empty() { return None; }
    if let Some(&rates) = remote.get(norm) {
        return Some(rates);
    }
    let norm_h = normalize_version_separators(norm);
    // 精确等价匹配（如 claude-opus-5-5 <-> claude-opus-5.5）
    for (key, &rates) in remote {
        if normalize_version_separators(key) == norm_h {
            return Some(rates);
        }
    }
    // 边界前缀最长匹配：如 gpt-6.3-astra-2026-12-15 -> gpt-6.3-astra，防止 gpt-6.20 误匹配 gpt-6.2
    let mut best: Option<(usize, [f64; 4])> = None;
    for (key, &rates) in remote {
        if key.len() < 4 { continue; }
        let key_h = normalize_version_separators(key);
        let matched = norm.strip_prefix(key.as_str()).is_some_and(|suffix| {
            suffix.starts_with('-') || (key == "gpt-5" && suffix.starts_with('.'))
        }) || norm_h.strip_prefix(key_h.as_str()).is_some_and(|suffix| {
            suffix.starts_with('-')
        });
        if matched && best.is_none_or(|(len, _)| key.len() > len) {
            best = Some((key.len(), rates));
        }
    }
    best.map(|(_, rates)| rates)
}

// Standard text API estimates in USD per million tokens (input, cache hit,
// output), fallback table when offline or cache is not yet fetched (updated 2026-12-20).
// Sources: models.dev, openrouter.ai, developers.openai.com/api/docs/pricing,
// platform.claude.com/docs/en/about-claude/pricing, ai.google.dev/gemini-api/docs/pricing.
fn price(model:&str)->Option<(f64,f64,f64)> {
    let model = model.trim().rsplit('/').next()?.to_ascii_lowercase();
    let entries = [
        ("gpt-6.3-astra",(8.,0.40,40.)), ("gpt-6.3",(2.,0.10,10.)),
        ("gpt-6.2-astra",(8.,0.40,40.)), ("gpt-6.2",(2.,0.10,10.)),
        ("gpt-6.1-terra",(1.,0.05,5.)), ("gpt-6.1",(2.,0.10,10.)),
        ("gpt-6-astra",(10.,1.,50.)), ("gpt-6-sol",(2.,0.20,10.)), ("gpt-6-luna",(0.10,0.01,0.50)),
        ("gpt-5.6",(4.,0.40,20.)), ("gpt-5.5-pro",(30.,30.,180.)), ("gpt-5.5",(5.,0.50,30.)),
        ("gpt-5.4-pro",(30.,30.,180.)), ("gpt-5.4-mini",(0.75,0.075,4.5)),
        ("gpt-5.4-nano",(0.20,0.02,1.25)), ("gpt-5.4",(2.5,0.25,15.)),
        ("gpt-5.3-codex",(1.75,0.175,14.)), ("gpt-5.2-pro",(21.,21.,168.)),
        ("gpt-5.2",(1.75,0.175,14.)), ("gpt-5.1",(1.25,0.125,10.)),
        ("gpt-5-mini",(0.25,0.025,2.)), ("gpt-5-nano",(0.05,0.005,0.40)),
        ("gpt-5",(1.25,0.125,10.)),
        ("claude-opus-5-5",(4.,0.20,20.)), ("claude-opus-5",(5.,0.50,25.)),
        ("claude-sonnet-5-5",(2.,0.10,10.)), ("claude-sonnet-5",(2.,0.20,10.)),
        ("claude-opus-4-1",(15.,1.50,75.)), ("claude-opus-4-0",(15.,1.50,75.)),
        ("claude-opus-4",(5.,0.50,25.)), ("claude-sonnet-4",(3.,0.30,15.)), ("claude-haiku-4",(1.,0.10,5.)),
        ("gemini-4-hydrogen",(1.50,0.075,7.50)), ("gemini-4-neon",(3.,0.15,15.)),
        ("gemini-4-carbon",(2.,0.10,10.)), ("gemini-4-argon",(2.,0.10,10.)), ("gemini-4",(3.,0.15,15.)),
        ("gemini-2.5-flash-lite",(0.10,0.01,0.40)), ("gemini-2.5-flash",(0.30,0.03,2.50)),
        ("gemini-2.5",(1.25,0.125,10.)),
        ("deepseek-v4-pro",(1.32,0.044,3.96)), ("deepseek-v4-flash",(0.15,0.003,0.60)), ("deepseek",(0.30,0.006,1.20)),
    ];
    // Match a complete family or a delimited variant, preferring specific tiers.
    entries.into_iter().find(|(key, _)| model == *key || model.strip_prefix(key).is_some_and(|suffix|
        suffix.starts_with('-') || (*key == "gpt-5" && suffix.starts_with('.'))
    )).map(|(_, rates)| rates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_periods_use_inclusive_calendar_dates_and_balance_both_rankings() {
        let today = super::super::parse_time("2026-03-03T00:00:00Z").unwrap();
        let mut ledger = Ledger::default();
        ledger.start(today, "2026-03-03");
        let usage = |input| Sum { amount: Amount { input, ..Amount::default() }, cost: input as f64 / 100., ..Sum::default() };
        for (ago, input) in [(0, 11), (6, 12), (7, 13), (29, 14), (30, 15), (364, 16), (365, 90)] {
            let day = ledger.days.entry(date_of(today - ago * DAY)).or_default();
            day.agents.insert("claude".into(), usage(input));
            day.models.insert(("model".into(), "claude".into()), usage(input));
            day.turns = 2;
            day.worked_ms = 1200;
        }
        ledger.previous.insert(PathBuf::from("missing-rolling-period-archive"), FileTotals {
            agent: "agy".into(), days: BTreeMap::from([(date_of(today - DAY), usage(20))]), ..FileTotals::default()
        });
        let stats = ledger.statistics();
        assert_eq!(stats["month"]["tokens"], 31, "calendar month still feeds the compact view");
        for (period, size, tokens, live_days) in [("week", 7, 43, 2), ("month", 30, 70, 4), ("year", 365, 101, 6)] {
            let p = &stats["periods"][period];
            assert_eq!(p["startDate"], date_of(today - (size - 1) * DAY));
            assert_eq!(p["endDate"], "2026-03-03");
            assert_eq!(p["tokens"], tokens);
            assert_eq!(p["turns"], live_days * 2);
            assert_eq!(p["workedMs"], live_days * 1200);
            assert_eq!(p["activeDays"], live_days + 1);
            assert_eq!(p["peakDay"]["date"], date_of(today - DAY));
            assert_eq!(p["partialActivity"], true);
            for key in ["agents", "models"] {
                let rows = p[key].as_array().unwrap();
                assert_eq!(rows.iter().map(|r| r["usage"]["tokens"].as_u64().unwrap()).sum::<u64>(), tokens);
                let cost = rows.iter().map(|r| r["usage"]["costUsd"].as_f64().unwrap()).sum::<f64>();
                assert!((cost - p["costUsd"].as_f64().unwrap()).abs() < 1e-12);
            }
            assert_eq!(p["models"][1]["name"], "归档/其他");
            assert_eq!(p["agents"][1]["name"], "agy");
        }
    }

    #[test]
    fn recent_heat_buckets_and_cost_candles_respect_unknown_hours_and_prices() {
        let today = super::super::parse_time("2026-03-03T00:00:00Z").unwrap();
        let mut ledger = Ledger::default();
        ledger.start(today, "2026-03-03");
        ledger.prices = json!({"zero":{"input":0,"cached":0,"write":0,"output":0},
            "priced":{"input":10000,"cached":500,"write":500,"output":10000}});
        for (hour, model, tokens) in [(0, "zero", 20), (3, "priced", 10), (4, "priced", 35), (5, "unknown", 20), (23, "unknown", 50)] {
            ledger.line("omp", Path::new("meter.jsonl"), &json!({"time": today + hour * 3_600_000, "id":hour.to_string(),
                "type":"model_usage","model":model,"usage":{"input":tokens}}).to_string());
        }
        ledger.line("reasonix", Path::new("2026-03-02.jsonl"), r#"{"total":100,"prompt":100,"model":"zero"}"#);
        ledger.line("omp", Path::new("meter.jsonl"), &json!({"time":today - 3 * DAY + 3_600_000,"id":"unpriced-day",
            "type":"model_usage","model":"unknown","usage":{"input":40}}).to_string());
        ledger.previous.insert(PathBuf::from("missing-hourly-archive"), FileTotals {
            agent: "agy".into(), days: ["2026-03-01","2026-03-03"].map(|day| (day.into(),
                Sum { amount: Amount { input: 19, ..Amount::default() }, ..Sum::default() })).into(), ..FileTotals::default()
        });
        let stats = ledger.statistics();
        let week = &stats["periods"]["week"];
        assert_eq!(week["tokens"], 313);
        assert_eq!(week["unpricedTokens"], 110);
        assert!((week["costUsd"].as_f64().unwrap() - 0.45).abs() < 1e-12);
        let rows = stats["days"].as_array().unwrap();
        assert_eq!(rows.len(), 365);
        assert!(rows[334].get("buckets").is_none());
        assert_eq!(rows[335]["buckets"].as_array().unwrap().len(), 6);
        assert!(rows[357].get("hours").is_none());
        assert_eq!(rows[358]["hours"].as_array().unwrap().len(), 24);
        assert_eq!(rows[358]["hours"][0]["tokens"], 0);
        assert!(rows[350].get("costCandle").is_none());
        assert_eq!(rows[361]["hours"][1]["unpricedTokens"], 40);
        assert_eq!(rows[361]["candle"]["high"], 40);
        assert!(rows[361]["costCandle"].is_null());
        for day in &rows[362..364] {
            assert_eq!(day["partialHours"], true);
            assert!(day["hours"].as_array().unwrap().iter().all(Value::is_null));
            assert!(day["buckets"].as_array().unwrap().iter().all(Value::is_null));
            assert!(day["costCandle"].is_null());
        }
        let day = &rows[364];
        assert_eq!(day["tokens"], 154);
        assert_eq!(day["partialHours"], true);
        assert_eq!(day["hours"][23]["unpricedTokens"], 50);
        assert!(day["hours"][22].is_null());
        assert_eq!(day["buckets"][0]["tokens"], 30);
        assert_eq!(day["buckets"][1]["tokens"], 55);
        assert_eq!(day["buckets"][1]["unpricedTokens"], 20);
        assert!(day["buckets"][2].is_null());
        let c = &day["costCandle"];
        assert_eq!(c["open"], 0.);
        assert_eq!(c["low"], 0.);
        assert_eq!(c["high"], 0.35);
        assert_eq!(c["close"], 0.35);
        assert_eq!(c["peakHour"], 4);
        assert!((c["avg"].as_f64().unwrap() - 0.15).abs() < 1e-12);
    }

    #[test]
    fn annual_merges_archived_days_but_candles_use_recorded_active_hours() {
        let today = super::super::parse_time("2026-11-27T00:00:00Z").unwrap();
        let mut ledger = Ledger::default();
        ledger.start(today, "2026-11-27");
        let sum = |input| Sum {amount:Amount {input,..Amount::default()},..Sum::default()};
        ledger.previous.insert(PathBuf::from("missing-annual-archive-fixture"), FileTotals {
            cursor: 20, agent: "agy".into(),
            days: BTreeMap::from([("2026-11-26".into(),sum(300)),("2026-11-27".into(),sum(50))]),
            ..FileTotals::default()
        });
        let live = ledger.days.entry("2026-11-27".into()).or_default();
        live.agents.insert("codex".into(), sum(110));
        live.hours = BTreeMap::from([(2,sum(40)),(3,sum(0)),(15,sum(60)),(22,sum(10))]);
        let stats = ledger.statistics();
        let year = &stats["year"];
        let days = stats["days"].as_array().unwrap();
        assert_eq!(days.len(), 365);
        assert_eq!(days[0]["date"], "2025-11-28");
        assert!(days[350].get("candle").is_none());
        assert!(days[363]["candle"].is_null());
        assert_eq!(days[364]["tokens"], 160);
        assert_eq!(days[364]["agents"]["agy"]["tokens"], 50);
        let c = &days[364]["candle"];
        assert_eq!((c["open"].as_u64(),c["high"].as_u64(),c["low"].as_u64(),c["close"].as_u64()),
            (Some(40),Some(60),Some(10),Some(10)));
        assert_eq!(c["peakHour"], 15);
        assert!((c["avg"].as_f64().unwrap()-110.0/3.0).abs()<1e-9);
        assert_eq!(year["tokens"], 460);
        assert_eq!(year["activeDays"], 2);
        assert_eq!(year["streak"], 2);
        assert_eq!(year["peakDay"]["date"], "2026-11-26");
    }

    #[test]
    fn receipt_uses_only_the_matching_turn_and_its_actual_prices() {
        let mut ledger = Ledger::default();
        let file = Path::new("receipt.jsonl");
        ledger.prices = json!({"fixture":{"input":2,"cached":1,"write":3,"output":5}});
        let event = |time, payload| json!({"time":time,"type":"event_msg","payload":payload});
        let usage = |time, input, cached, output| event(time, json!({"type":"token_count","info":{"total_token_usage":{
            "input_tokens":input,"cached_input_tokens":cached,"output_tokens":output}}}));
        for line in [
            json!({"type":"session_meta","payload":{"id":"session"}}),
            event(100,json!({"type":"task_started","turn_id":"a"})),
            usage(105,100,20,10),
            event(200,json!({"type":"task_started","turn_id":"b"})),
            json!({"time":201,"type":"turn_context","payload":{"turn_id":"b","model":"fixture"}}),
            usage(210,130,25,20),usage(211,130,25,20),
        ] { ledger.line("codex", file, &line.to_string()); }
        let rounds = ledger.receipt_rounds(220);
        let b = rounds.lookup("codex","session",Some("b"),200,220).unwrap();
        assert_eq!(b.tokens, 40);
        assert!((b.usd.unwrap() - 0.000105).abs() < 1e-12);
        let a = rounds.lookup("codex","session",Some("a"),100,110).unwrap();
        assert_eq!((a.tokens,a.usd),(110,None));
        assert!(rounds.lookup("codex","session",Some("c"),200,220).is_none());
        assert!(rounds.lookup("codex","elsewhere",Some("b"),200,220).is_none());
        assert!(rounds.lookup("codex","session",Some("b"),200,221).is_none());
    }

    #[test]
    fn receipt_without_turn_id_matches_a_single_prompt_in_the_same_session() {
        let mut ledger = Ledger::default();
        let file = Path::new("claude-session.jsonl");
        for (start, output, id) in [(1000, 10, "first"), (2000, 30, "second")] {
            ledger.line("claude", file, &json!({"time":start,"type":"user","sessionId":"s",
                "message":{"role":"user","content":"Review"}}).to_string());
            let reply = json!({"time":start+100,"type":"assistant","message":{"id":id,
                "usage":{"output_tokens":output}}});
            ledger.line("claude", file, &reply.to_string());
            ledger.line("claude", file, &reply.to_string());
        }
        let rounds = ledger.receipt_rounds(2500);
        assert_eq!(rounds.lookup("claude","s",None,1002,1500).unwrap().tokens, 10);
        assert_eq!(rounds.lookup("claude","s",None,2002,2400).unwrap().tokens, 30);
        assert!(rounds.lookup("codex","s",None,2002,2400).is_none());
    }

    fn round_fixture(agent: &str, events: &[Value]) -> Value {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("waku-rounds-{agent}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("fixture.jsonl");
        let jsonl = events.iter().map(|event| format!("{event}\n")).collect::<String>();
        std::fs::write(&path, jsonl).unwrap();
        let result = rounds(agent, &path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let _ = std::fs::remove_dir(&folder);
        result
    }

    #[test]
    fn codex_merges_tool_turn_counts_and_both_prompt_representations() {
        let event = |time, payload| json!({"type":"event_msg","time":time,"payload":payload});
        let task = |time, id| event(time, json!({"type":"task_started","turn_id":id}));
        let tool = |name| json!({"type":"response_item","payload":{"type":"function_call","name":name}});
        let prompt = "  Read \\*usage\\*   now\nand check C:\\work  ";
        let usage = |time, input, cached, output| event(time, json!({"type":"token_count","info":{"total_token_usage":{
            "input_tokens":input,"cached_input_tokens":cached,"output_tokens":output}}}));
        let bytes = round_fixture("codex", &[
            task(100,"round-a"),
            json!({"type":"response_item","time":101,"payload":{"role":"user","content":[{"text":"<environment_context>Injected context</environment_context>"}]}}),
            json!({"type":"turn_context","time":102,"payload":{"turn_id":"round-a","model":"gpt-6.2-sol"}}),
            event(103,json!({"type":"user_message","message":prompt})),
            tool("read"), usage(110,100,25,10), tool("read"), tool("edit"), usage(120,180,45,30),
            json!({"type":"response_item","time":121,"payload":{"role":"user","content":[{"text":prompt}]}}),
            usage(122,180,45,30), event(125,json!({"type":"task_complete","turn_id":"round-a"})),
            task(130,"round-b"),
            json!({"type":"turn_context","time":131,"payload":{"turn_id":"round-b","model":"gpt-6.2-sol"}}),
            json!({"type":"response_item","time":132,"payload":{"role":"user","content":[{"text":prompt}]}}),
            usage(140,220,50,50),
        ]);
        let rows = bytes.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["prompt"], r"Read *usage* now and check C:\work");
        assert_eq!(rows[0]["usage"]["tokens"], 210);
        assert_eq!(rows[0]["usage"]["cached"], 45);
        assert_eq!(rows[0]["usage"]["output"], 30);
        assert_eq!(rows[0]["tools"], json!(["read","edit"]));
        assert_eq!(rows[0]["model"], "gpt-6.2-sol");
        assert_eq!(rows[0]["startedAt"], 103);
        assert_eq!(rows[0]["endedAt"], 125);
        assert_eq!(rows[1]["usage"]["tokens"], 60);
        assert_eq!(rows[1]["prompt"], rows[0]["prompt"]);
    }

    #[test]
    fn other_providers_merge_calls_without_treating_tool_results_as_prompts() {
        let reply = |id, count| json!({"type":"assistant","message":{"id":id,"model":"claude-sonnet-4",
            "usage":{"input_tokens":count},"content":[{"type":"tool_use","name":"Read"}]}});
        let claude = round_fixture("claude", &[
            json!({"type":"user","message":{"role":"user","content":"Read the log"}}), reply("first",10),
            json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"tool output"},
                {"type":"text","text":"<system-reminder>Tool completed</system-reminder>"}]}}),
            reply("second",20), reply("second",20),
        ]);
        assert_eq!(claude.as_array().unwrap().len(), 1);
        assert_eq!(claude[0]["usage"]["tokens"], 30);
        assert_eq!(claude[0]["tools"], json!(["Read"]));

        let agy = round_fixture("agy", &[
            json!({"type":"USER_INPUT","content":"<USER_REQUEST>Read this</USER_REQUEST><ADDITIONAL_METADATA>context</ADDITIONAL_METADATA>"}),
            json!({"step_index":1,"type":"PLANNER_RESPONSE","output_tokens":4,"tool_calls":[{"name":"read_file"}]}),
            json!({"step_index":2,"type":"PLANNER_RESPONSE","output_tokens":6,"tool_calls":[{"name":"read_file"}]}),
        ]);
        assert_eq!(agy.as_array().unwrap().len(), 1);
        assert_eq!(agy[0]["prompt"], "Read this");
        assert_eq!(agy[0]["usage"]["output"], 10);
        assert_eq!(agy[0]["tools"], json!(["read_file"]));

        let dsh_reply = |id, output| json!({"type":"assistant/message","data":{"message":{"id":id,"model":"deepseek"},
            "usage":{"outputTokens":output}}});
        let dsh = round_fixture("dsh", &[
            json!({"type":"user/message","time":10,"data":{"message":{"role":"user","content":[{"type":"text","text":"Same round"}]}}}),
            dsh_reply("a",3), dsh_reply("b",5),
        ]);
        assert_eq!(dsh.as_array().unwrap().len(), 1);
        assert_eq!(dsh[0]["prompt"], "Same round");
        assert_eq!(dsh[0]["usage"]["output"], 8);
    }

    #[test]
    fn fourteen_days_keep_exact_accounts_and_label_only_unattributed_local_usage() {
        let folder = std::env::temp_dir().join(format!("waku-account-days-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let archive = folder.join("token-days.json");
        let today = super::super::parse_time("2026-11-02T00:00:00Z").unwrap();
        let mut ledger = Ledger::default();
        ledger.start(today, "2026-11-02");
        ledger.configure(&folder, true, json!({}));
        let key = super::super::hash_account("alice").unwrap();
        let mut codex = |name, account, at, model, input| {
            let file = folder.join(name);
            ledger.line("codex", &file, &json!({"type":"session_meta","payload":{"creator_account_id":account}}).to_string());
            ledger.line("codex", &file, &json!({"type":"turn_context","payload":{"model":model}}).to_string());
            ledger.line("codex", &file, &json!({"timestamp":at,"payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":input}}}}).to_string());
        };
        codex("deleted-alice", "alice", "2026-10-20T11:00:00Z", "gpt-6.2-sol", 100);
        codex("older-alice", "alice", "2026-10-19T11:00:00Z", "gpt-6.2-sol", 900);
        codex("today-alice", "alice", "2026-11-02T10:00:00Z", "test-model-without-price", 200);
        codex("today-other", "bob", "2026-11-02T10:15:00Z", "gpt-6.2-sol", 600);
        ledger.line("agy", &folder.join("deleted-agy"), &json!({"timestamp":"2026-10-24T10:00:00Z","step_index":1,
            "model":"gemini-4-neon","input_tokens":50}).to_string());
        let claude_key = super::super::hash_account("claude-user").unwrap();
        ledger.line("claude", &folder.join("claude"), &json!({"timestamp":"2026-11-02T10:00:00Z","type":"assistant",
            "accountUuid":"claude-user","message":{"id":"test","usage":{"input_tokens":8}}}).to_string());
        ledger.persist(&folder);

        for daily in [ledger.daily_usage(), {
            let mut reopened = Ledger::default();
            reopened.start(today, "2026-11-02");
            reopened.configure(&folder, true, json!({}));
            reopened.daily_usage()
        }] {
            let exact = daily.series("codex", Some(&key), false);
            assert_eq!(exact["local"], false);
            let days = exact["days"].as_array().unwrap();
            assert_eq!(days.len(), 14);
            assert_eq!(days[0]["date"], "2026-10-20");
            assert_eq!(days[0]["tokens"], 100);
            assert!(days[0]["costUsd"].as_f64().unwrap() > 0.0);
            assert_eq!(days[1]["tokens"], 0);
            assert_eq!(days[13]["date"], "2026-11-02");
            assert_eq!(days[13]["tokens"], 200);
            assert_eq!(days[13]["unpricedTokens"], 200);
            assert_eq!(daily.series("claude", Some(&claude_key), true)["days"][13]["tokens"], 8);
            assert!(daily.series("codex", Some("unrelated"), true).is_null());
            assert!(daily.series("claude", None, true).is_null());
            assert!(daily.series("agy", None, false).is_null());
            let local = daily.series("agy", None, true);
            assert_eq!(local["local"], true);
            assert_eq!(local["days"][4]["tokens"], 50);
            assert!(daily.series("omp", None, true).is_null());
        }
        std::fs::remove_file(archive).unwrap();
        let _ = std::fs::remove_dir(folder);
    }

    #[test]
    fn codex_rollout_threads_supply_model_and_account_before_token_counts() {
        let mut ledger = Ledger::default();
        let day = super::super::parse_time("2026-11-26T00:00:00Z").unwrap();
        ledger.start(day, "2026-11-26");
        let usage = r#"{"timestamp":"2026-11-26T01:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":20}}}}"#;
        for (field, model_record, model) in [
            ("creator_account_id", r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6.2-sol"}}}"#, "gpt-6.2-sol"),
            ("account_id", r#"{"type":"turn_context","payload":{"model":"gpt-6.1-sol"}}"#, "gpt-6.1-sol"),
        ] {
            let path = Path::new(field);
            ledger.line("codex", path, &format!(r#"{{"type":"session_meta","payload":{{"{field}":"workspace"}}}}"#));
            ledger.line("codex", path, model_record);
            ledger.line("codex", path, usage);
            assert_eq!(ledger.readers[path].model, model);
        }
        let key = format!("codex:{}", super::super::hash_account("workspace").unwrap());
        let snapshot = ledger.json();
        assert_eq!(snapshot["today"]["accounts"][&key]["tokens"], 240);
        assert_eq!(snapshot["today"]["accounts"][&key]["cacheHit"], 0.4);
        assert!((snapshot["month"]["accounts"][&key]["costUsd"].as_f64().unwrap() - 0.000648).abs() < 1e-12);
        assert_eq!(ledger.statistics()["rankings"][0]["models"][0]["agent"], "codex");
    }

    #[test]
    fn rates_match_specific_tiers_before_the_series() {
        assert_eq!(price("gpt-6.2-sol"), Some((2.,0.1,10.)));
        assert_eq!(price("openai/gpt-6.2-astra-2026-11-18"), Some((8.,0.4,40.)));
        assert_eq!(price("gpt-6.1-terra-preview"), Some((1.,0.05,5.)));
        assert_eq!(price("google/gemini-4-neon-xhigh"), Some((3.,0.15,15.)));
        assert_eq!(price("gemini-4-hydrogen-tiered-high"), Some((1.50,0.075,7.50)));
        assert_eq!(price("gemini-2.5-flash-lite-preview"), Some((0.10,0.01,0.40)));
        assert_eq!(price("gpt-6.20-other"), None);
        assert_eq!(price("claude-opus-4-10"), Some((5.,0.5,25.)));
        let n = Amount { input: 1_000_000, ..Amount::default() };
        let custom = json!({"input":7.,"cached":0.,"write":0.,"output":0.});
        assert_eq!(Sum::new(n, "gemini-4-neon-xhigh", &custom).cost, 7.);
        assert_eq!(price("gpt-6.3-astra"), Some((8., 0.4, 40.)));

        let mut remote = BTreeMap::new();
        remote.insert("gpt-7.0-nova".into(), [3.0, 0.3, 3.75, 15.0]);
        remote.insert("gpt-7.0".into(), [1.0, 0.1, 1.25, 5.0]);
        remote.insert("claude-opus-5.5".into(), [4.0, 0.2, 5.0, 20.0]);
        assert_eq!(lookup_remote_price("openai/gpt-7.0-nova-2027-01-15", &remote), Some([3.0, 0.3, 3.75, 15.0]));
        assert_eq!(lookup_remote_price("gpt-7.00-other", &remote), None);
        assert_eq!(lookup_remote_price("claude-opus-5-5-20261201", &remote), Some([4.0, 0.2, 5.0, 20.0]));
        let priced = Sum::new_with_remote(n, "gpt-7.0-nova-preview", &Value::Null, &remote);
        assert_eq!(priced.unpriced, 0);
        assert_eq!(priced.cost, 3.0);
        let overridden = Sum::new_with_remote(n, "gpt-7.0-nova-preview", &custom, &remote);
        assert_eq!(overridden.cost, 7.0);
    }
    #[test]
    fn average_output_weights_valid_intervals_and_keeps_every_session() {
        let mut ledger = Ledger::default();
        let day = super::super::parse_time("2026-03-03T00:00:00Z").unwrap();
        ledger.start(day, "2026-03-03");
        for (i, (ms, out)) in [(1000, 100), (3000, 60), (150000, 400)].into_iter().enumerate() {
            let path = Path::new(["Cargo.toml", "Cargo.lock", "build.rs"][i]);
            ledger.line("claude", path, &json!({"type":"user","time":day+1000,"cwd":"work/demo",
                "message":{"role":"user","content":"test"}}).to_string());
            ledger.line("claude", path, &json!({"type":"assistant","time":day+1000+ms as u64,
                "message":{"id":format!("reply-{i}"),"usage":{"input_tokens":5000,"output_tokens":out}}}).to_string());
        }
        let data = ledger.statistics();
        assert_eq!(data["today"]["output"], 560);
        for sum in [&data["today"], &data["periods"]["week"], &data["days"][364],
            &data["hours"][0], &data["todayProjects"][0]["usage"]] {
            assert_eq!(sum["avgTps"], 40.);
        }
        let sessions = data["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 3);
        assert_eq!(data["todayProjects"][0]["sessions"].as_array().unwrap().len(), 3);
        assert!(sessions[0]["usage"]["avgTps"].is_null());
        assert_eq!(sessions[1]["usage"]["avgTps"], 100.);
        assert_eq!(sessions[2]["usage"]["avgTps"], 20.);
    }

    #[test]
    fn average_output_ignores_untimed_legacy_and_short_samples() {
        let old: Sum = serde_json::from_value(json!({"amount":{"input":1,"output":999,
            "cached":0,"write":0,"write_hour":0},"cost":0.0,"unpriced":0})).unwrap();
        assert!(old.average().is_none());
        let mut reader = Session { started: 1000, ..Default::default() };
        let mut total = old;
        for (at, output) in [(0, 100), (1200, 500), (1450, 10), (3000, 0), (4000, 40)] {
            let mut sample = Sum { amount: Amount { output, ..Default::default() }, ..Default::default() };
            reader.measure(at, &mut sample);
            total.merge(sample);
        }
        assert_eq!(total.average(), Some(40.));
    }

    #[test]
    fn rate_uses_recent_output_for_the_same_session() {
        let now=crate::agent_hub::now_ms();
        let mut ledger=Ledger::default();
        let (midnight, date) = super::super::local_midnight();
        ledger.start(midnight,&date);
        let log=Path::new("rate.jsonl");
        let prompt=json!({"time":now-2000,"type":"user","sessionId":"session-a",
            "message":{"role":"user","content":"Example"}});
        let response=json!({"time":now,"type":"assistant","message":{"id":"reply","usage":{"output_tokens":96}}});
        ledger.line("claude",log,&prompt.to_string());
        ledger.line("claude",log,&response.to_string());
        assert_eq!(ledger.rates(now)["claude:session-a"]["rate"],48.0);
        assert!(ledger.rates(now+15_000)["claude:session-a"].is_null());
    }

    #[test]
    fn antigravity_question_uses_encoded_options_until_response() {
        let mut ledger = Ledger::default();
        let path = Path::new("brain/abc/.system_generated/logs/transcript.jsonl");
        let args = json!([{"question":"颜色","options":["红","蓝"]}]).to_string();
        let now = crate::agent_hub::now_ms();
        ledger.start(now - 1000, "2026-12-26");
        ledger.line("agy", path, &json!({"type":"PLANNER_RESPONSE","time":now,"tool_calls":[
            {"name":"ask_question","args":{"questions":args}}]}).to_string());
        let list = ledger.desktop_questions(now);
        assert_eq!(list[0].session, "abc");
        assert_eq!(list[0].detail, "颜色 · 红 / 蓝");
        ledger.line("agy", path, &json!({"type":"GENERIC","time":now+1}).to_string());
        assert!(ledger.desktop_questions(now+1).is_empty());
    }

    #[test]
    fn antigravity_ask_and_question_transcripts_merge_with_the_hook() {
        let mut ledger = Ledger::default();
        let hub = crate::agent_hub::AgentHub::new(0);
        hub.set_approval_visible(true);
        let path = Path::new("brain/abc/.system_generated/logs/transcript.jsonl");
        let now = crate::agent_hub::now_ms();
        ledger.start(now - 1000, "2026-12-26");
        for (i, name) in ["ask", "question", "ask_question"].into_iter().enumerate() {
            let at = now + 2 * i as u64;
            let call = json!({"name":name,"id":"q","args":{"question":"颜色","options":["红","蓝"]}});
            ledger.line("agy", path, &json!({"type":"PLANNER_RESPONSE","time":at,"tool_calls":[call]}).to_string());
            let list = ledger.desktop_questions(at);
            assert_eq!(list.len(), 1, "{name}");
            hub.ingest_hook("agy", &json!({"conversationId":"abc","hookEventName":"PreToolUse","toolCall":call}), None);
            hub.observe_questions(&list);
            assert_eq!(hub.live_ids().len(), 1, "{name}");
            ledger.line("agy", path, &json!({"type":"GENERIC","time":at+1}).to_string());
            hub.observe_questions(&ledger.desktop_questions(at+1));
            assert!(hub.live_ids().is_empty());
        }
    }

    #[test]
    fn antigravity_transcript_uses_conversation_directory_for_rates_and_commands() {
        let now = crate::agent_hub::now_ms();
        let path = Path::new("brain/5064aa2e/.system_generated/logs/transcript.jsonl");
        let mut ledger = Ledger::default();
        ledger.start(now.saturating_sub(60_000), "2026-11-29");
        ledger.line("agy", path, &json!({"type":"USER_INPUT","step_index":7,"time":now-5000}).to_string());
        ledger.line("agy", path, &json!({"type":"PLANNER_RESPONSE","step_index":8,"time":now-1000,
            "input_tokens":1000,"output_tokens":320,"tool_calls":[{"name":"run_command",
                "args":{"CommandLine":"cargo test --release --locked --offline"}}]}).to_string());
        assert_eq!(ledger.rates(now)["agy:5064aa2e"]["rate"], 80.0);
        let commands = ledger.agy_commands(now);
        assert_eq!(commands["5064aa2e"].index, 8);
        assert_eq!(commands["5064aa2e"].text, "cargo test --release --locked --offline");
        ledger.line("agy", path, &json!({"type":"PLANNER_RESPONSE","step_index":10,"time":now}).to_string());
        assert!(ledger.agy_commands(now).is_empty());
    }
    #[test]
    fn archive_recovers_deleted_logs_and_keeps_prompts_out_of_storage() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("waku-token-days-{}-{}",std::process::id(),crate::agent_hub::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("sample.jsonl");
        let day = super::super::parse_time("2026-11-09T00:00:00Z").unwrap();
        let prompt = r#"{"type":"user","timestamp":"2026-11-09T00:59:59Z","message":{"role":"user","content":"PRIVATE FIXTURE PROMPT"}}"#;
        let line = r#"{"type":"assistant","timestamp":"2026-11-09T01:00:00Z","message":{"id":"unique","model":"claude-sonnet-4-6","usage":{"input_tokens":8,"cache_read_input_tokens":10,"cache_creation_input_tokens":2,"output_tokens":4},"content":[{"type":"tool_use","name":"Edit"}]}}"#;
        std::fs::write(&log,format!("{prompt}\n{line}\n")).unwrap();
        let load = || {
            let mut ledger = Ledger::default();
            ledger.start(day,"2026-11-09");
            ledger.configure(&dir,true,Value::Null);
            ledger
        };
        let mut ledger=load();
        ledger.line("claude",&log,prompt);
        ledger.line("claude",&log,line);
        ledger.cursor(&log,log.metadata().unwrap().len());
        ledger.persist(&dir);
        let stats=ledger.statistics();
        assert_eq!(stats["today"]["cacheHit"],0.5);
        assert_eq!(stats["hours"][1]["tokens"],24);
        assert_eq!(stats["rankings"][0]["tools"][0]["name"],"Edit");
        let expanded = rounds("claude",&log).unwrap();
        assert_eq!(expanded[0]["prompt"],"PRIVATE FIXTURE PROMPT");
        assert_eq!(expanded[0]["usage"]["avgTps"], 4.);
        assert_eq!(stats["sessions"][0]["usage"]["avgTps"], 4.);
        let archive=dir.join("token-days.json");
        assert!(!std::fs::read_to_string(&archive).unwrap().contains("PRIVATE FIXTURE PROMPT"));
        std::fs::remove_file(log).unwrap();
        let ledger=load();
        let stats=ledger.statistics();
        assert_eq!(stats["today"]["tokens"],24);
        assert_eq!(stats["today"]["output"],4);
        assert_eq!(stats["today"]["avgTps"], 4.);
        assert_eq!(stats["sessions"],json!([]));
        std::fs::remove_file(archive).unwrap();
        let _ = std::fs::remove_dir(dir);
    }
    #[test]
    fn codex_cumulative_clock_cache_duplicate_model_and_month_boundary(){
        let mut l=Ledger::default();let day=super::super::parse_time("2026-11-09T00:00:00Z").unwrap();l.start(day,"2026-11-09");
        let p=Path::new("one.jsonl");
        l.line("codex",p,r#"{"type":"turn_context","payload":{"model":"gpt-6.1-sol"}}"#);
        let event=|date:&str,i:u64,c:u64,o:u64|json!({"timestamp":date,"payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":i,"cached_input_tokens":c,"output_tokens":o}}}}).to_string();
        l.line("codex",p,&event("2026-10-31T23:59:00Z",100,50,10));
        l.line("codex",p,&event("2026-11-08T12:00:00Z",1100,550,110));
        let today=event("2026-11-09T12:00:00Z",2100,1050,210);
        l.line("codex",p,&today);l.line("codex",p,&today);
        let v=l.json();assert_eq!(v["today"]["tokens"],1100);assert_eq!(v["month"]["tokens"],2200);
        assert!((v["today"]["costUsd"].as_f64().unwrap()-0.00205).abs()<1e-10);
        l.line("codex",p,r#"{"type":"turn_context","payload":{"model":"unknown"}}"#);
        l.line("codex",p,&event("2026-11-09T12:01:00Z",2200,1050,220));
        assert_eq!(l.json()["today"]["unpricedTokens"],110);
    }
    #[test]
    fn claude_deduplicates_and_separates_cache_write_ttl(){
        let mut l=Ledger::default();
        l.start(super::super::parse_time("2026-11-09T00:00:00Z").unwrap(),"2026-11-09");
        let e=r#"{"type":"assistant","timestamp":"2026-11-09T12:00:00Z","message":{"id":"a","model":"claude-sonnet-4-6","usage":{"input_tokens":100,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200,"cache_creation":{"ephemeral_1h_input_tokens":100},"output_tokens":10}}}"#;
        l.line("claude",Path::new("a"),e);l.line("claude",Path::new("b"),e);
        let v=l.json();assert_eq!(v["today"]["tokens"],1310);
        assert!((v["today"]["costUsd"].as_f64().unwrap()-0.001725).abs()<1e-10);
        assert_eq!(price("unknown-model"),None);
    }
}
