use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{mpsc::{self, Receiver, Sender}, Arc},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::{
    SystemInformation::GetLocalTime,
    Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime},
};

mod codex_activity;
mod ledger;
pub(crate) use ledger::Ledger;
pub(crate) use ledger::{ReceiptRounds, ReceiptUsage};
mod output;
pub use output::hash_account;
pub(crate) use codex_activity::{DesktopAborted, DesktopActivity, DesktopQuestion, DesktopResult};
use output::sha256;

const MAX_READ: u64 = 64 * 1024 * 1024;
const UTC_EPOCH: u64 = 116_444_736_000_000_000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TokenAmount {
    pub input: u64,
    pub cached: u64,
    pub write: u64,
    pub output: u64,
}

impl TokenAmount {
    pub fn total(self) -> u64 {
        self.input.saturating_add(self.cached).saturating_add(self.write).saturating_add(self.output)
    }

    pub fn add(&mut self, that: Self) {
        self.input = self.input.saturating_add(that.input);
        self.cached = self.cached.saturating_add(that.cached);
        self.write = self.write.saturating_add(that.write);
        self.output = self.output.saturating_add(that.output);
    }

}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct UsageTotals {
    pub amount: TokenAmount,
    pub usd: f64,
    pub unpriced: u64,
}

impl UsageTotals {
    pub fn add(&mut self, that: Self) {
        self.amount.add(that.amount);
        self.usd += that.usd;
        self.unpriced = self.unpriced.saturating_add(that.unpriced);
    }

    pub fn cache_hit(self) -> Option<f64> {
        let input = self.amount.input.saturating_add(self.amount.cached).saturating_add(self.amount.write);
        (input > 0).then(|| self.amount.cached as f64 / input as f64)
    }

}


struct Source {
    agent: &'static str,
    root: PathBuf,
    depth: u32,
}

fn sources() -> Vec<Source> {
    let env = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let Some(home) = env("USERPROFILE").or_else(|| env("HOME")) else { return Vec::new() };
    let mut out = Vec::new();
    let mut add = |agent, root, depth| out.push(Source { agent, root, depth });
    add("claude", env("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")).join("projects"), 4);
    add("codex", env("CODEX_HOME").unwrap_or_else(|| home.join(".codex")).join("sessions"), 5);
    for product in ["antigravity-cli", "antigravity", "antigravity-ide"] {
        add("agy", home.join(".gemini").join(product).join("brain"), 0);
    }
    add("dsh", env("DSH_HOME").unwrap_or_else(|| home.join(".dsh")).join("sessions"), 2);
    let omp = home.join(env("PI_CONFIG_DIR").unwrap_or_else(|| PathBuf::from(".omp")));
    add("omp", env("PI_CODING_AGENT_DIR").unwrap_or_else(|| omp.join("agent")).join("sessions"), 3);
    for item in std::fs::read_dir(omp.join("profiles")).into_iter().flatten().flatten() {
        add("omp", item.path().join("agent/sessions"), 3);
    }
    add("reasonix", env("REASONIX_HOME").unwrap_or_else(|| {
        env("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming")).join("reasonix")
    }).join("stats"), 1);
    out
}


fn log_files(root: &Path, agent: &str, depth: u32, since: u64, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if agent == "agy" {
            let transcript = path.join(".system_generated/logs/transcript.jsonl");
            if kind.is_dir() && recent(&transcript, since) { out.push(transcript); }
        } else if kind.is_dir() && depth > 0 {
            log_files(&path, agent, depth - 1, since, out);
        } else if kind.is_file() {
            let file = entry.file_name();
            let name = file.to_str().unwrap_or("");
            let wanted = if agent == "dsh" {
                name.starts_with("session.v") && (name.ends_with(".jsonl.zstd") || name.ends_with(".jsonl"))
            } else {
                name.ends_with(".jsonl")
            };
            if wanted && recent(&path, since) { out.push(path); }
        }
    }
}

fn recent(path: &Path, since: u64) -> bool {
    std::fs::metadata(path).and_then(|info| info.modified()).ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .is_some_and(|age| age.as_millis() as u64 >= since)
}

fn read_from(path: &Path, offset: u64) -> Option<(Vec<u8>, u64)> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let offset = if offset <= size { offset } else { 0 };
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_READ).read_to_end(&mut bytes).ok()?;
    Some((bytes, offset))
}


fn parse_time(s: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| s.get(range)?.parse().ok();
    let mut time = SYSTEMTIME { wYear: number(0..4)?, wMonth: number(5..7)?, wDay: number(8..10)?,
        wHour: number(11..13)?, wMinute: number(14..16)?, wSecond: number(17..19)?, ..Default::default() };
    let end = s.get(19..)?;
    let end = if let Some(fraction) = end.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        let millis = fraction.get(..digits.min(3))?;
        time.wMilliseconds = millis.parse::<u16>().ok()? * 10_u16.pow(3 - millis.len() as u32);
        fraction.get(digits..)?
    } else { end };
    let mut raw = FILETIME::default();
    if end.is_empty() {
        let mut utc = SYSTEMTIME::default();
        unsafe { TzSpecificLocalTimeToSystemTime(None, &time, &mut utc).ok()?; }
        time = utc;
    }
    unsafe { SystemTimeToFileTime(&time, &mut raw).ok()?; }
    let ticks = (u64::from(raw.dwHighDateTime) << 32) | u64::from(raw.dwLowDateTime);
    let ms = ticks.checked_sub(UTC_EPOCH)? / 10000;
    match end.as_bytes().first() {
        Some(b'+' | b'-') => {
            let h = end.get(1..3)?.parse::<u64>().ok()?;
            let m = end.get(4..6)?.parse::<u64>().ok()?;
            let offset = h * 3_600_000 + m * 60_000;
            if end.starts_with('+') { ms.checked_sub(offset) } else { ms.checked_add(offset) }
        }
        _ => Some(ms),
    }
}


#[derive(Debug, Default, Clone, PartialEq)]
pub struct UsageSnapshot {
    pub ready: bool,
    pub totals: [UsageTotals; 3],
    pub by_agent: BTreeMap<&'static str, [UsageTotals; 3]>,
    pub statistics: Arc<Value>,
    pub rates: Value,
    pub(crate) receipt_rounds: Arc<ReceiptRounds>,
    pub(crate) desktop_activity: Vec<DesktopActivity>,
    pub(crate) desktop_questions: Vec<DesktopQuestion>,
    pub(crate) desktop_results: Vec<DesktopResult>,
    pub(crate) desktop_aborts: Vec<DesktopAborted>,
    pub(crate) codex_delegated: Arc<BTreeSet<String>>,
    pub(crate) agy_commands: Arc<BTreeMap<String, crate::antigravity::CommandStep>>,
    pub(crate) daily_usage: Arc<ledger::DailyUsage>,
    pub(crate) round_sources: Arc<BTreeMap<String, (PathBuf, String)>>,
    pub(crate) round_prices: Arc<(Value, BTreeMap<String, [f64; 4]>)>,
    pub(crate) preview_account_series: Arc<BTreeMap<(String, String), Value>>,
}

impl UsageSnapshot {
    pub fn account_series(&self, agent: &str, key: Option<&str>, is_local: bool) -> Value {
        if let Some(sample) = key.and_then(|key| self.preview_account_series.get(&(agent.into(), key.into()))) {
            return sample.clone();
        }
        self.daily_usage.series(agent, key, is_local)
    }

    pub fn set_preview_account_series(&mut self, agent: &str, key: &str, series: Value) {
        Arc::make_mut(&mut self.preview_account_series).insert((agent.into(), key.into()), series);
    }

    pub fn rounds(&self, id: &str) -> Result<Value, String> {
        let (path, agent) = self.round_sources.get(id).ok_or("找不到会话日志")?;
        ledger::rounds_with_prices(agent, path, &self.round_prices.0, &self.round_prices.1)
    }
}

#[derive(Clone, Default)]
struct ReaderConfig {
    data: Option<PathBuf>,
    settings: Value,
}

pub struct UsageReader {
    config: ReaderConfig,
    wake: Sender<ReaderConfig>,
    snapshot: Receiver<UsageSnapshot>,
    in_flight: bool,
}

impl Default for UsageReader {
    fn default() -> Self {
        let (wake, rx) = mpsc::channel::<ReaderConfig>();
        let (sender, snapshot) = mpsc::channel();
        std::thread::spawn(move || {
            let mut scanner = Scanner::default();
            let decoder = crate::token_zstd::Zstd::load();
            while let Ok(config) = rx.recv() {
                let value = scanner.poll(&sources(), decoder.as_ref(), &config);
                if sender.send(value).is_err() {
                    break;
                }
            }
        });
        Self { config: ReaderConfig::default(), wake, snapshot, in_flight: false }
    }
}

impl UsageReader {
    pub fn configure(&mut self, native_data: &Path, settings: Value) {
        self.config = ReaderConfig { data: Some(native_data.to_owned()), settings };
    }

    pub fn poll(&mut self) -> Option<UsageSnapshot> {
        let value = self.snapshot.try_recv().ok();
        if value.is_some() {
            self.in_flight = false;
        }
        if !self.in_flight {
            self.in_flight = self.wake.send(self.config.clone()).is_ok();
        }
        value
    }
}

#[derive(Default)]
struct Scanner {
    date: String,
    archive: bool,
    data: Option<PathBuf>,
    prices: Value,
    price_cache_stamp: Option<(SystemTime, u64)>,
    ledger: ledger::Ledger,
    antigravity_workspaces: crate::antigravity::WorkspaceIndex,
    cursors: HashMap<PathBuf, u64>,
}

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Scanner {
    fn poll(&mut self, sources: &[Source], decoder: Option<&crate::token_zstd::Zstd>, config: &ReaderConfig) -> UsageSnapshot {
        let (day, date) = local_midnight();
        let archive = config.settings["tokenArchive"] == true;
        let prices = &config.settings["tokenPrices"];
        let price_cache_stamp = config
            .data
            .as_deref()
            .and_then(|dir| file_stamp(&crate::token_prefs::price_cache_path(dir)));
        if self.date != date
            || self.data != config.data
            || self.archive != archive
            || &self.prices != prices
            || self.price_cache_stamp != price_cache_stamp
        {
            *self = Self {
                date,
                archive,
                data: config.data.clone(),
                prices: prices.clone(),
                price_cache_stamp,
                ..Self::default()
            };
        }
        self.ledger.start(day, &self.date);
        if let Some(dir) = config.data.as_deref() {
            self.ledger.configure(dir, archive, prices.clone());
        }
        let mut logs = Vec::new();
        let mut visited = HashSet::new();
        for source in sources {
            let mut paths = Vec::new();
            log_files(&source.root, source.agent, source.depth, self.ledger.since(), &mut paths);
            for path in paths {
                if visited.insert(path.to_string_lossy().to_ascii_lowercase()) {
                    logs.push((source.agent, path));
                }
            }
        }
        // Cumulative Codex/Reasonix entries may be overwritten. The totals and rankings
        // are rebuilt together so none of the dimensions retain a stale reading.
        if logs.iter().any(|(agent, path)| {
            matches!(*agent, "codex" | "reasonix") && self.cursors.get(path).is_some_and(|cursor| {
                path.metadata().is_ok_and(|metadata| metadata.len() < *cursor)
            })
        }) {
            self.cursors.clear();
            self.ledger = ledger::Ledger::default();
            self.ledger.start(day, &self.date);
            if let Some(dir) = config.data.as_deref() {
                self.ledger.configure(dir, archive, prices.clone());
            }
        }
        for (agent, path) in logs {
            let from = self.cursors.get(&path).copied().unwrap_or(0);
            let reading = if path.extension().is_some_and(|ext| ext == "zstd") {
                new_frames(&path, from, decoder)
            } else {
                new_lines(&path, from)
            };
            let Some((text, to)) = reading else { continue; };
            self.cursors.insert(path.clone(), to);
            for line in text.lines() {
                self.ledger.line(agent, &path, line);
            }
            self.ledger.cursor(&path, to);
        }
        if let Some(dir) = config.data.as_deref() {
            self.ledger.persist(dir);
        }
        for source in sources.iter().filter(|source| source.agent == "agy") {
            if let Some(root) = source.root.parent() { self.antigravity_workspaces.refresh(root); }
        }
        self.ledger.antigravity_projects = self.antigravity_workspaces.names();
        let mut statistics = self.ledger.statistics();
        statistics["allSessions"] = self.ledger.all_sessions();
        let display = output::display_config(config.data.as_deref(), &config.settings);
        let fees: f64 = display["subscriptions"].as_object().into_iter().flat_map(|rows| rows.values())
            .filter(|row| row["enabled"] != false).filter_map(|row| row["usd"].as_f64()).sum();
        statistics["display"] = display;
        statistics["subscriptionTotalUsd"] = json!(fees);
        let day_keys = ["today", "week", "month"];
        let totals = day_keys.map(|period| UsageTotals::from_stats(&statistics[period]));
        let by_agent = ["claude", "codex", "agy", "dsh", "omp", "reasonix"].into_iter()
            .filter_map(|agent| {
                let rows = day_keys.map(|period| &statistics[period]["agents"][agent]);
                rows.iter().any(|value| !value.is_null()).then(|| (agent, rows.map(UsageTotals::from_stats)))
            }).collect();
        let rates = if config.settings["tokenRate"] == true {
            self.ledger.rates(crate::agent_hub::now_ms())
        } else { Value::Null };
        let now_ms = crate::agent_hub::now_ms();
        let mut desktop_activity = self.ledger.desktop_activity(now_ms);
        if config.data.is_some()
            && !desktop_activity.is_empty()
            && !crate::jump_native::any_desktop_program_running("codex")
        {
            desktop_activity.clear();
        }
        UsageSnapshot {
            ready: true, totals, by_agent, rates,
            receipt_rounds: Arc::new(self.ledger.receipt_rounds(now_ms)),
            desktop_activity,
            desktop_questions: self.ledger.desktop_questions(now_ms),
            desktop_results: self.ledger.desktop_results(now_ms),
            desktop_aborts: self.ledger.desktop_aborts(now_ms),
            codex_delegated: Arc::new(self.ledger.codex_delegated()),
            agy_commands: Arc::new(self.ledger.agy_commands(now_ms)),
            round_sources: Arc::new(self.ledger.round_sources(&statistics)),
            round_prices: Arc::new(self.ledger.remote_prices_snapshot()),
            statistics: Arc::new(statistics),
            daily_usage: Arc::new(self.ledger.daily_usage()),
            preview_account_series: Default::default(),
        }
    }
}

impl UsageTotals {
    pub(crate) fn from_stats(value: &Value) -> Self {
        let n = |key: &str| value[key].as_u64().unwrap_or_default();
        Self {
            amount: TokenAmount { input: n("input"), cached: n("cached"), write: n("write"), output: n("output") },
            usd: value["costUsd"].as_f64().unwrap_or_default(),
            unpriced: n("unpricedTokens"),
        }
    }
}

pub(crate) fn local_midnight() -> (u64, String) {
    let today = unsafe { GetLocalTime() };
    let date = format!("{:04}-{:02}-{:02}", today.wYear, today.wMonth, today.wDay);
    let at = parse_time(&format!("{date}T00:00:00"))
        .or_else(|| parse_time(&format!("{date}T00:00:00Z"))).unwrap_or(0);
    (at, date)
}

fn new_lines(path: &Path, from: u64) -> Option<(String, u64)> {
    let (mut bytes, from) = read_from(path, from)?;
    let whole = bytes.iter().rposition(|&byte| byte == b'\n').map_or(0, |index| index + 1);
    bytes.truncate(whole);
    Some((String::from_utf8_lossy(&bytes).into_owned(), from + whole as u64))
}

fn new_frames(path: &Path, from: u64, decoder: Option<&crate::token_zstd::Zstd>) -> Option<(String, u64)> {
    let decoder = decoder?;
    let (mut bytes, mut from) = read_from(path, from)?;
    if from > 0 && bytes.len() >= 4 && !bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        (bytes, from) = read_from(path, 0)?;
    }
    let mut text = Vec::new();
    let mut remaining = bytes.as_slice();
    while let Some((frame, count)) = decoder.frame(remaining) {
        text.extend(frame);
        remaining = &remaining[count..];
    }
    Some((String::from_utf8_lossy(&text).into_owned(), from + (bytes.len() - remaining.len()) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_sources_keep_incremental_totals_and_real_sessions() {
        use std::fs;
        use std::io::Write;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("six-token-readers-{}", std::process::id()));
        let (_, day) = local_midnight();
        let at = format!("{day}T12:00:00");
        let fixtures = [
            ("claude", "project/log.jsonl".into(), vec![
                json!({"timestamp":at,"type":"assistant","message":{"id":"cl-reply","model":"claude-opus-4","usage":{"input_tokens":40,"cache_read_input_tokens":40,"cache_creation_input_tokens":10,"output_tokens":10}}}),
            ]),
            ("codex", "year/month/rollout.jsonl".into(), vec![
                json!({"type":"session_meta","payload":{"id":"codex-session","creator_account_id":"token-fixture-account","cwd":"C:\\fixture"}}),
                json!({"type":"turn_context","payload":{"model":"gpt-6.2-sol"}}),
                json!({"timestamp":at,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":80,"cached_input_tokens":50,"output_tokens":20}}}}),
            ]),
            ("agy", "session/.system_generated/logs/transcript.jsonl".into(), vec![
                json!({"created_at":at,"step_index":11,"model":"gemini-4-neon","input_tokens":40,"cache_read_tokens":40,"output_tokens":20}),
            ]),
            ("dsh", "project/session/session.v5.jsonl".into(), vec![
                json!({"timestamp":at,"type":"assistant/message","data":{"message":{"id":"dsh-reply","model":"deepseek-v4-pro"},"usage":{"inputTokens":40,"cacheReadTokens":40,"cacheWriteTokens":10,"outputTokens":10}}}),
            ]),
            ("omp", "project/pi.jsonl".into(), vec![
                json!({"timestamp":at,"type":"model_usage","id":"omp-message","model":"gpt-6.2-sol","usage":{"input":60,"cacheRead":20,"cacheWrite":10,"output":10}}),
            ]),
            ("reasonix", format!("{day}.jsonl"), vec![
                json!({"total":100,"prompt":90,"completion":10,"model":"test-unknown-model"}),
            ]),
        ];
        let mut sources = Vec::new();
        let mut file_paths = Vec::new();
        for (agent, file, rows) in fixtures {
            let dir = root.join(agent);
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = rows.iter().map(|row| format!("{row}\n")).collect::<String>();
            fs::write(&path, text).unwrap();
            file_paths.push(path);
            sources.push(Source { agent, root: dir, depth: 4 });
        }
        let mut scanner = Scanner::default();
        let config = ReaderConfig::default();
        let snapshot = scanner.poll(&sources, None, &config);
        for source in &sources {
            assert_eq!(snapshot.by_agent[source.agent][0].amount.total(), 100, "{}", source.agent);
        }
        assert_eq!(snapshot.totals[0].amount.total(), 600);
        assert_eq!(snapshot.totals[0].unpriced, 100);
        assert_eq!(snapshot.statistics["week"]["tokens"], 600);
        let key = hash_account("token-fixture-account").unwrap();
        assert_eq!(snapshot.account_series("codex", Some(&key), false)["days"][13]["tokens"], 100);
        assert!(snapshot.account_series("claude", None, true).is_null());
        let codex = snapshot.statistics["allSessions"].as_array().unwrap().iter()
            .find(|row| row["agent"] == "codex").unwrap();
        assert!(snapshot.rounds(codex["id"].as_str().unwrap()).is_ok());
        assert_eq!(scanner.poll(&sources, None, &config).totals[0].amount.total(), 600);
        let mut appended = fs::OpenOptions::new().append(true).open(&file_paths[0]).unwrap();
        let extra = json!({"timestamp":at,"type":"assistant","message":{"id":"next-cl-reply","model":"claude-opus-4","usage":{"output_tokens":5}}});
        write!(appended, "{extra}").unwrap();
        assert_eq!(scanner.poll(&sources, None, &config).totals[0].amount.total(), 600);
        writeln!(appended).unwrap();
        assert_eq!(scanner.poll(&sources, None, &config).totals[0].amount.total(), 605);
        drop(appended);
        let mut folders = Vec::new();
        for path in &file_paths {
            fs::remove_file(path).unwrap();
            folders.extend(path.ancestors().skip(1).take_while(|dir| *dir != root).map(Path::to_path_buf));
        }
        folders.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
        folders.dedup();
        for dir in folders {
            let _ = fs::remove_dir(dir);
        }
        let _ = fs::remove_dir(root);
    }
}
