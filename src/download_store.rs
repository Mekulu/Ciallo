use crate::jump_native::shell_open;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const LIVE_MS: u64 = 15_000;
const ACTION_MS: u64 = 8_000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct DownloadTask {
    pub source: String,
    extension: bool,
    fresh: bool,
    pub id: String,
    pub name: String,
    pub state: String, // "running" | "paused" | "complete" | "error"
    pub received: u64,
    pub total: u64,
    pub bytes_per_second: Option<f64>,
    pub path: Option<String>,
    pub error: Option<String>,
    pub detail: String,
    pub started_at: String,
    pub capabilities: Vec<String>, // "pause" | "resume" | "cancel"
    pub unavailable: bool,
}

impl DownloadTask {
    pub fn file_op(&self) -> bool {
        matches!(self.source.as_str(), "copy" | "move" | "delete" | "files")
    }
    pub fn active(&self) -> bool {
        !self.unavailable && matches!(self.state.as_str(), "running" | "paused")
    }
    pub fn label(&self) -> &'static str {
        DownloadStore::source_label(&self.source)
    }
    pub fn key(&self) -> (String, String, String) {
        // A temporary file and a late browser/extension record describe the same run.
        if matches!(self.source.as_str(), "browser" | "edge" | "chrome" | "firefox") {
            if let Some(path) = self.path.as_ref().filter(|path| !path.is_empty()) {
                return ("browser".into(), path.to_lowercase(), String::new());
            }
        }
        if self.file_op() {
            return ("files".into(), self.id.clone(), self.started_at.clone());
        }
        (self.source.clone(), self.id.clone(), self.started_at.clone())
    }
    pub fn speed_eta(&self) -> String {
        if self.state != "running" { return String::new(); }
        if self.file_op() { return self.detail.clone(); }
        let Some(rate) = self.bytes_per_second.filter(|v| *v > 1.0) else { return String::new() };
        let mut label = DownloadStore::format_speed(rate);
        if self.total > self.received {
            let remaining = ((self.total - self.received) as f64 / rate).ceil() as u64;
            let eta = match remaining {
                0..=59 => format!("{remaining} 秒"),
                60..=3599 => format!("{} 分", remaining.div_ceil(60)),
                _ => format!("{} 小时", remaining.div_ceil(3600)),
            };
            label.push_str(&format!(" · 剩 {eta}"));
        }
        label
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DownloadSourceStatus {
    pub source: String,
    pub available: bool,
    pub realtime: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DownloadSnapshot {
    pub tasks: Vec<DownloadTask>,
    pub sources: Vec<DownloadSourceStatus>,
}

struct RateSample {
    at: u64,
    received: u64,
    value: Option<f64>,
}

#[cfg(test)]
mod transfer_feed_tests {
    use super::*;

    #[test]
    fn a_closed_shell_dialog_retains_its_last_real_reading_without_success() {
        let store = DownloadStore::new();
        for state in ["running", "stopped"] {
            store.ingest(&json!({"source":"delete", "tasks":[{"id":"shell-id", "state":state,
                "name":"工作副本","received":94,"total":100}]}),true).unwrap();
        }
        let events = store.take_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].state, "stopped");
        assert_eq!(store.snapshot().tasks[0].received, 94);
    }

    #[test]
    fn extension_and_generic_reader_share_one_task_and_one_outcome() {
        let store = DownloadStore::new();
        let send = |source, id, state, local| {
            store.ingest(&json!({"source":source, "provider":"extension",
                "tasks":[{"id":id,"name":"test.txt","path":"E:/test.txt","state":state,
                    "fresh":true,"received":100,"total":100}]}),local).unwrap();
        };
        send("browser", "generic", "running", true);
        send("edge", "web", "running", false);
        assert_eq!(store.snapshot().tasks.len(), 1);
        send("edge", "web", "complete", false);
        send("browser", "generic", "complete", true);
        assert_eq!(store.take_events().len(), 1);
        assert_eq!(store.snapshot().tasks.len(), 1);
        send("edge", "second", "complete", false);
        assert_eq!(store.take_events().len(), 1, "new tiny download of the same file");
        send("edge", "second", "complete", false);
        assert!(store.take_events().is_empty());
    }
}

struct Feed {
    at: u64,
    provider: String, // "extension" | "reader"
    tasks: Vec<DownloadTask>,
}

struct PendingCommand {
    source: String,
    id: String,
    action: String,
    at: u64,
    delivered: bool,
    result: Option<Result<(), String>>,
}

#[derive(Default)]
struct Inner {
    events: VecDeque<DownloadTask>,
    recent: VecDeque<(u64, DownloadTask)>,
    feeds: BTreeMap<String, Feed>,
    commands: BTreeMap<String, PendingCommand>,
    rates: BTreeMap<(String, String, String), RateSample>,
    seq: u64,
}

/// 移植原版 `download_activity.rs` 的事件驱动下载聚合状态机
#[derive(Clone)]
pub struct DownloadStore {
    inner: Arc<Mutex<Inner>>,
}

impl DownloadStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
        }
    }

    pub fn source_label(source: &str) -> &'static str {
        match source {
            "edge" => "Edge",
            "chrome" => "Chrome",
            "quark" => "夸克网盘",
            "steam" => "Steam",
            "firefox" => "Firefox",
            "browser" => "浏览器",
            "idm" => "IDM",
            "copy" => "复制",
            "move" => "移动",
            "delete" => "删除",
            "files" => "文件操作",
            _ => "下载",
        }
    }

    /// 接收来自浏览器扩展或 Python 读取器的 `POST /activities/downloads`
    pub fn accept_feed(&self, input: &Value) -> Result<Value, String> {
        self.ingest(input, false)
    }

    // Local readers establish their baseline before emitting terminal events. The public
    // HTTP snapshot may also contain old history and needs an observed active state.
    pub(crate) fn ingest(&self, input: &Value, local: bool) -> Result<Value, String> {
        let now = now_ms();
        let source = input["source"]
            .as_str()
            .filter(|s| ["edge", "chrome", "quark", "steam", "firefox", "idm", "browser",
                "copy", "move", "delete", "files"].contains(s))
            .ok_or("未知下载来源")?;
        let tasks_arr = input["tasks"].as_array().ok_or("缺少下载列表")?;
        let provider = if !local && input["provider"] == "extension" && matches!(source, "edge" | "chrome") {
            "extension"
        } else {
            "reader"
        };

        let mut st = self.inner.lock().unwrap();
        // 只读采集器绝不覆盖活跃的实时浏览器扩展状态
        if provider == "reader"
            && st
                .feeds
                .get(source)
                .is_some_and(|f| f.provider == "extension" && now.saturating_sub(f.at) < LIVE_MS)
        {
            return Ok(json!({ "ok": true, "commands": [] }));
        }

        let mut clean = Vec::new();
        for task in tasks_arr.iter().take(128) {
            let Some(id) = task["id"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| task["id"].as_u64().map(|n| n.to_string()))
            else {
                continue;
            };
            let Some(phase) = task["state"]
                .as_str()
                .filter(|s| ["running", "paused", "complete", "error", "cancelled", "stopped"].contains(s))
            else {
                continue;
            };
            let capabilities: Vec<String> = if provider == "extension" {
                task["capabilities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|a| match *a {
                        "pause" => phase == "running",
                        "resume" => phase == "paused" || phase == "error",
                        "cancel" => phase == "running" || phase == "paused",
                        _ => false,
                    })
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            };

            let received = task["received"].as_u64().unwrap_or(0);
            let total = task["total"].as_u64().unwrap_or(0);
            let started_at = task["startedAt"].as_str().unwrap_or("").to_string();
            let rate_key = (source.to_string(), id.clone(), started_at.clone());
            let bps = if phase == "running" && !matches!(source, "copy" | "move" | "delete" | "files") {
                let sample = st.rates.entry(rate_key).or_insert(RateSample {
                    at: now,
                    received,
                    value: None,
                });
                let elapsed = now.saturating_sub(sample.at);
                if received < sample.received {
                    sample.at = now;
                    sample.received = received;
                    sample.value = None;
                } else if elapsed >= 500 {
                    sample.value =
                        Some((received - sample.received) as f64 * 1000.0 / elapsed as f64);
                    sample.at = now;
                    sample.received = received;
                }
                sample.value
            } else {
                st.rates.remove(&rate_key);
                Some(0.0)
            };

            clean.push(DownloadTask {
                source: source.to_string(),
                extension: provider == "extension",
                fresh: provider == "extension" && task["fresh"] == true,
                id,
                name: task["name"].as_str().unwrap_or("下载文件").to_string(),
                state: phase.to_string(),
                received,
                total,
                bytes_per_second: bps,
                path: task["path"].as_str().map(str::to_owned),
                error: task["error"].as_str().map(str::to_owned),
                detail: task["detail"].as_str().unwrap_or_default().into(),
                started_at,
                capabilities,
                unavailable: false,
            });
        }

        // The .crdownload watcher may discover the file before the extension reports it.
        // Only match the same destination. Other browsers remain independent.
        let same_path = |a: &DownloadTask, b: &DownloadTask| {
            a.path.as_ref().zip(b.path.as_ref()).is_some_and(|(a,b)| !a.is_empty() && a.eq_ignore_ascii_case(b))
        };
        if provider == "extension" {
            if let Some(fallback) = st.feeds.get_mut("browser") {
                fallback.tasks.retain(|t| !clean.iter().any(|row| same_path(t, row)));
            }
        } else if source == "browser" {
            clean.retain(|t| !st.feeds.values().any(|feed| feed.provider == "extension"
                && now.saturating_sub(feed.at) < LIVE_MS && feed.tasks.iter().any(|row| same_path(t, row))));
        }
        st.rates.retain(|(owner, id, epoch), _| {
            owner != source
                || clean
                    .iter()
                    .any(|t| &t.id == id && &t.started_at == epoch)
        });
        st.recent.retain(|(at, _)| now.saturating_sub(*at) < 30_000);
        for row in &clean {
            let same = |t: &DownloadTask| t.source == row.source && t.id == row.id && t.started_at == row.started_at;
            if row.active() {
                st.recent.retain(|(_, t)| !same(t));
                continue;
            }
            let tracked = st.feeds.get(source).is_some_and(|f| now.saturating_sub(f.at) < LIVE_MS
                && f.tasks.iter().any(|t| same(t) && t.active()));
            let stopped = local && row.file_op() && row.state == "stopped" && tracked && row.received > 0;
            if !stopped && !matches!(row.state.as_str(), "complete" | "error") { continue; }
            if !(local || tracked || row.fresh) || st.recent.iter().any(|(at, t)| {
                t.state == row.state && (same(t) || (t.extension != row.extension &&
                    now.saturating_sub(*at) < LIVE_MS && same_path(t, row)))
            }) { continue; }
            st.events.push_back(row.clone());
            st.recent.push_front((now, row.clone()));
        }
        st.events.truncate(256);
        st.recent.truncate(48);
        clean.retain(|t| (!local && !t.fresh) || t.active());
        st.feeds.insert(
            source.to_string(),
            Feed {
                at: now,
                provider: provider.to_string(),
                tasks: clean,
            },
        );

        if provider == "extension" {
            for res in input["results"].as_array().into_iter().flatten() {
                if let Some(tok) = res["token"].as_str() {
                    if let Some(cmd) = st.commands.get_mut(tok) {
                        if cmd.source == source
                            && cmd.delivered
                            && now.saturating_sub(cmd.at) < ACTION_MS
                        {
                            cmd.result = Some(if res["ok"] == true {
                                Ok(())
                            } else {
                                Err(res["error"]
                                    .as_str()
                                    .unwrap_or("浏览器未能执行操作")
                                    .to_string())
                            });
                        }
                    }
                }
            }
        }

        // 清理超时命令并派发待执行命令给扩展
        st.commands
            .retain(|_, c| now.saturating_sub(c.at) < ACTION_MS * 2);
        let commands: Vec<Value> = st
            .commands
            .iter_mut()
            .filter_map(|(token, cmd)| {
                if provider != "extension"
                    || cmd.source != source
                    || cmd.delivered
                    || cmd.result.is_some()
                    || now.saturating_sub(cmd.at) >= ACTION_MS
                {
                    return None;
                }
                cmd.delivered = true;
                Some(json!({ "token": token, "id": cmd.id, "action": cmd.action }))
            })
            .collect();

        Ok(json!({ "ok": true, "commands": commands }))
    }

    pub fn take_events(&self) -> VecDeque<DownloadTask> {
        std::mem::take(&mut self.inner.lock().unwrap().events)
    }

    pub fn clear_reader(&self, shell: bool) {
        let mut st = self.inner.lock().unwrap();
        let keep = |source: &str| matches!(source, "copy" | "move" | "delete" | "files") != shell;
        st.feeds.retain(|s, f| f.provider == "extension" || keep(s));
        st.events.retain(|t| keep(&t.source));
        st.recent.retain(|(_,t)| keep(&t.source));
        st.rates.retain(|(source,_,_),_| keep(source));
    }

    pub fn snapshot(&self) -> DownloadSnapshot {
        let now = now_ms();
        let st = self.inner.lock().unwrap();
        let mut tasks = Vec::new();
        let mut sources = Vec::new();
        for (source, feed) in &st.feeds {
            let available = now.saturating_sub(feed.at) < LIVE_MS;
            sources.push(DownloadSourceStatus {
                source: source.clone(),
                available,
                realtime: available && feed.provider == "extension",
            });
            for t in &feed.tasks {
                let mut item = t.clone();
                if !available {
                    item.unavailable = true;
                    item.capabilities.clear();
                }
                tasks.push(item);
            }
        }
        for (at, task) in &st.recent {
            if now.saturating_sub(*at) < 30_000 && !tasks.iter().any(|t| t.id == task.id && t.source == task.source) {
                tasks.push(task.clone());
            }
        }
        tasks.sort_by_key(|t| !t.active());
        DownloadSnapshot { tasks, sources }
    }

    /// 排入真实浏览器控制命令（仅限 extension 来源声明的能力）
    pub fn enqueue_action(&self, source: &str, id: &str, action: &str) -> Result<(), String> {
        let now = now_ms();
        let mut st = self.inner.lock().unwrap();
        let feed = st
            .feeds
            .get(source)
            .filter(|f| now.saturating_sub(f.at) < LIVE_MS)
            .ok_or("下载来源暂不可用")?;
        let task = feed
            .tasks
            .iter()
            .find(|t| t.id == id)
            .ok_or("该下载记录已结束")?;
        if feed.provider != "extension" || !task.capabilities.iter().any(|c| c == action) {
            return Err("当前下载不支持该操作".into());
        }
        st.seq += 1;
        let token = format!("{}:{}", now, st.seq);
        st.commands.insert(
            token,
            PendingCommand {
                source: source.to_string(),
                id: id.to_string(),
                action: action.to_string(),
                at: now,
                delivered: false,
                result: None,
            },
        );
        Ok(())
    }

    /// 在资源管理器定位下载文件
    pub fn reveal_task(&self, source: &str, id: &str) -> bool {
        let path = {
            let st = self.inner.lock().unwrap();
            st.feeds
                .get(source)
                .and_then(|f| f.tasks.iter().find(|t| t.id == id))
                .or_else(|| st.recent.iter().map(|(_, t)| t).find(|t| t.id == id && t.source == source))
                .and_then(|t| t.path.clone())
        };
        let Some(p) = path else {
            return false;
        };
        let fp = Path::new(&p);
        if fp.exists() {
            shell_open("explorer.exe", Some(&format!("/select,\"{}\"", p)))
        } else if let Some(parent) = fp.parent().filter(|d| d.is_dir()) {
            shell_open(&parent.to_string_lossy(), None)
        } else {
            false
        }
    }

    /// 打开下载来源管理器
    pub fn open_source_manager(source: &str) -> bool {
        match source {
            "edge" => shell_open("msedge.exe", Some("edge://downloads/")),
            "chrome" => shell_open("chrome.exe", Some("chrome://downloads/")),
            "quark" => shell_open("qkclouddrive://", None),
            "steam" => shell_open("steam://open/downloads", None),
            "firefox" => shell_open("firefox.exe", Some("about:downloads")),
            "idm" => shell_open("IDMan.exe", None),
            "browser" => shell_open("explorer.exe", Some("shell:Downloads")),
            _ => false,
        }
    }

    pub fn format_bytes(b: u64) -> String {
        if b >= 1024 * 1024 * 1024 {
            format!("{:.2} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
        } else if b >= 1024 * 1024 {
            format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
        } else if b >= 1024 {
            format!("{:.0} KB", b as f64 / 1024.0)
        } else {
            format!("{b} B")
        }
    }

    pub fn format_speed(bps: f64) -> String {
        if bps <= 1.0 {
            return String::new();
        }
        format!("{}/s", Self::format_bytes(bps as u64))
    }

    /// 供 `--preview` 展示用真实结构样例（正常启动从不调用）
    pub fn seed_preview_sample(&self) {
        let _ = self.accept_feed(&json!({
            "source": "edge",
            "provider": "extension",
            "tasks": [
                {
                    "id": "dl-1",
                    "name": "Wakuwaku-Native-0.4.0-x64.zip",
                    "state": "running",
                    "received": 42_500_000u64,
                    "total": 68_000_000u64,
                    "startedAt": "2026-11-27T12:50:00Z",
                    "capabilities": ["pause", "cancel"]
                },
                {
                    "id": "dl-2",
                    "name": "skia-prebuilt-win64.tar.gz",
                    "state": "complete",
                    "received": 18_400_000u64,
                    "total": 18_400_000u64,
                    "startedAt": "2026-11-27T12:48:00Z",
                    "capabilities": []
                }
            ]
        }));
        let _ = self.accept_feed(&json!({
            "source": "steam",
            "provider": "reader",
            "tasks": [
                {
                    "id": "st-1",
                    "name": "Cyberpunk 2077 补丁更新",
                    "state": "running",
                    "received": 1_850_000_000u64,
                    "total": 3_200_000_000u64,
                    "startedAt": "2026-11-27T12:45:00Z"
                }
            ]
        }));
        // 写入一个逼真的实时速率
        let mut st = self.inner.lock().unwrap();
        if let Some(f) = st.feeds.get_mut("edge") {
            if let Some(t) = f.tasks.first_mut() {
                t.bytes_per_second = Some(14.6 * 1024.0 * 1024.0);
            }
        }
        if let Some(f) = st.feeds.get_mut("steam") {
            if let Some(t) = f.tasks.first_mut() {
                t.bytes_per_second = Some(48.2 * 1024.0 * 1024.0);
            }
        }
    }
}
