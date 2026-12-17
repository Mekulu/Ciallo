use serde_json::Value;
pub mod api;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ENDPOINT: &str = "https://api.mymemory.translated.net/get";
const MAX_CHARS: usize = 5_000;
const SEGMENT_BYTES: usize = 500;
const MAX_REQUESTS: usize = 64;

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Done(String),
    Error(String),
}

#[derive(Default)]
pub struct Translation {
    pub source: String,
    pub from: String,
    pub target: String,
    pub phase: Phase,
    service: api::Service,
    queue: Arc<Mutex<Queue>>,
}

struct Job {
    text: String,
    target: Option<String>,
    service: api::Service,
}

struct Reply {
    from: String,
    target: String,
    phase: Phase,
}

// A second drop replaces the pending job even if a network call is still in flight.
// Only the current generation can publish a reply. The worker exits once idle.
#[derive(Default)]
struct Queue {
    generation: u64,
    running: bool,
    next: Option<Job>,
    reply: Option<Reply>,
}

impl Translation {
    pub fn configure(&mut self, cfg: &crate::config::AppConfig) {
        self.service = api::Service::configured(cfg);
    }

    pub fn start(&mut self, text: String, target: Option<&str>) {
        self.clear();
        if text.trim().is_empty() {
            return;
        }
        self.source = text;
        if self.source.chars().nth(MAX_CHARS).is_some() {
            self.phase = Phase::Error("每次最多翻译 5,000 个字符，请分段拖入。".into());
            return;
        }
        if !matches!(target, None | Some("zh" | "ja" | "en")) {
            self.phase = Phase::Error("请选择中文、英语或日语作为目标语言。".into());
            return;
        }
        self.from = script_language(&self.source).unwrap_or("en").into();
        self.target = target.unwrap_or_else(|| default_target(&self.from)).into();
        self.phase = Phase::Loading;
        let mut queue = self.queue.lock().unwrap();
        queue.next = Some(Job {
            text: self.source.clone(),
            target: target.map(str::to_owned),
            service: self.service.clone(),
        });
        if !queue.running {
            queue.running = true;
            let shared = self.queue.clone();
            if std::thread::Builder::new().name("island-translation".into())
                .spawn(move || work(shared)).is_err()
            {
                queue.running = false;
                queue.next = None;
                self.phase = Phase::Error("翻译任务未能启动，请重试。".into());
            }
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.phase != Phase::Loading {
            return false;
        }
        let Some(reply) = self.queue.lock().unwrap().reply.take() else { return false };
        self.from = reply.from;
        self.target = reply.target;
        self.phase = reply.phase;
        true
    }

    pub fn clear(&mut self) {
        let mut queue = self.queue.lock().unwrap();
        queue.generation = queue.generation.wrapping_add(1);
        queue.next = None;
        queue.reply = None;
        self.source.clear();
        self.from.clear();
        self.target.clear();
        self.phase = Phase::Idle;
    }
}

impl Drop for Translation {
    fn drop(&mut self) { self.clear(); }
}

fn work(shared: Arc<Mutex<Queue>>) {
    loop {
        let (generation, job) = {
            let mut queue = shared.lock().unwrap();
            let Some(job) = queue.next.take() else {
                queue.running = false;
                return;
            };
            (queue.generation, job)
        };
        let from = detect(&job.text);
        let target = job.target.as_deref().unwrap_or_else(|| default_target(&from));
        let canceled = || shared.lock().unwrap().generation != generation;
        let result = if from == target {
            Ok(job.text.clone())
        } else {
            job.service.translate(&from, target, &job.text, canceled)
        };
        let mut queue = shared.lock().unwrap();
        if queue.generation == generation {
            queue.reply = Some(Reply {
                target: target.to_owned(), from,
                phase: match result { Ok(text) => Phase::Done(text), Err(error) => Phase::Error(error) },
            });
        }
    }
}

fn default_target(from: &str) -> &'static str { if from == "zh" { "en" } else { "zh" } }

fn script_language(text: &str) -> Option<&'static str> {
    let mut han = 0;
    let mut latin = 0;
    for c in text.chars() {
        match c {
            '\u{3041}'..='\u{309f}' | '\u{30a1}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' => return Some("ja"),
            '\u{ac00}'..='\u{d7a3}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' => return Some("ko"),
            '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}' => han += 1,
            c if c.is_ascii_alphabetic() => latin += 1,
            _ => (),
        }
    }
    (han > 0 && han * 3 >= latin).then_some("zh")
}

fn detect(text: &str) -> String {
    script_language(text).map(str::to_owned)
        .or_else(|| windows_language(text)).unwrap_or_else(|| "en".into())
}

fn windows_language(text: &str) -> Option<String> {
    use windows::Win32::Globalization::*;
    let utf16: Vec<_> = text.encode_utf16().collect();
    let mut guid = ELS_GUID_LANGUAGE_DETECTION;
    let options = MAPPING_ENUM_OPTIONS {
        Size: std::mem::size_of::<MAPPING_ENUM_OPTIONS>(), pGuid: &mut guid, ..Default::default()
    };
    let mut services = std::ptr::null_mut();
    let mut count = 0;
    let mut bag = MAPPING_PROPERTY_BAG { Size: std::mem::size_of::<MAPPING_PROPERTY_BAG>(), ..Default::default() };
    // ELS returns one UTF-16 multi-string ordered by confidence. Copy the first
    // name while the property bag is live, then release both ELS allocations.
    unsafe {
        MappingGetServices(Some(&options), &mut services, &mut count).ok()?;
        if services.is_null() { return None; }
        let mut language = None;
        if count != 0 && MappingRecognizeText(services, &utf16, 0, None, &mut bag).is_ok() {
            if bag.dwRangesCount > 0 && !bag.prgResultRanges.is_null() {
                let range = &*bag.prgResultRanges;
                if !range.pData.is_null() {
                    let units = std::slice::from_raw_parts(range.pData.cast::<u16>(), range.dwDataSize as usize / 2);
                    if let Some(end) = units.iter().position(|&c| c == 0) {
                        let tag = String::from_utf16_lossy(&units[..end]);
                        let code = tag.split('-').next().unwrap_or("");
                        if (2..=3).contains(&code.len()) && code != "und" && code.chars().all(|c| c.is_ascii_alphabetic()) {
                            language = Some(code.to_ascii_lowercase());
                        }
                    }
                }
            }
            let _ = MappingFreePropertyBag(&bag);
        }
        let _ = MappingFreeServices(services);
        language
    }
}

// GET accepts at most 500 UTF-8 bytes and one paragraph. Leave margins and
// line endings outside the request so CRLF, empty lines and indentation survive.
fn translate_parts(text: &str, mut translate: impl FnMut(&str) -> Result<String, String>) -> Result<String, String> {
    let mut parts = Vec::new();
    for mut line in text.split_inclusive(['\r', '\n', '\u{2028}', '\u{2029}']) {
        while !line.is_empty() {
            let mut end = line.len().min(SEGMENT_BYTES);
            if end < line.len() {
                while !line.is_char_boundary(end) { end -= 1; }
                if let Some((idx, c)) = line[..end].char_indices().rev().find(|(i,c)|
                    *i >= end / 2 && (c.is_whitespace() || matches!(c, '.' | '!' | '?' | '。' | '！' | '？'))) {
                    end = idx + c.len_utf8();
                }
            }
            parts.push(&line[..end]);
            line = &line[end..];
        }
    }
    if parts.iter().filter(|s| !s.trim().is_empty()).count() > MAX_REQUESTS {
        return Err("段落过多，请分批拖入后再试。".into());
    }
    let mut output = String::new();
    for part in parts {
        let body = part.trim();
        if body.is_empty() {
            output.push_str(part);
            continue;
        }
        output.push_str(&part[..part.len() - part.trim_start().len()]);
        output.push_str(translate(body)?.trim());
        output.push_str(&part[part.trim_end().len()..]);
    }
    Ok(output)
}

fn request(agent: &ureq::Agent, from: &str, target: &str, text: &str, email: Option<&str>) -> Result<String, String> {
    let api_code = |s: &str| if s == "zh" { "zh-CN".to_owned() } else { s.to_owned() };
    let mut url = url::Url::parse(ENDPOINT).unwrap();
    url.query_pairs_mut().append_pair("langpair", &format!("{}|{}", api_code(from), api_code(target)))
        .append_pair("q", text);
    if let Some(email) = email { url.query_pairs_mut().append_pair("de", email); }
    let mut response = agent.get(url.as_str()).header("User-Agent", "Ciallo").call().map_err(network_error)?;
    let json: Value = response.body_mut().with_config().limit(256 * 1024).read_json().map_err(network_error)?;
    parse(&json)
}

const QUOTA: &str = "MyMemory 翻译额度已用完。可在「设置 → 插件 → 拖入翻译」查看额度说明，或等额度恢复后重试。";

fn network_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(429) => QUOTA.into(),
        ureq::Error::Timeout(_) => "翻译超时，请检查网络后重试。".into(),
        ureq::Error::StatusCode(code) => format!("翻译服务返回 HTTP {code}，请稍后重试。"),
        ureq::Error::Json(_) => "翻译服务返回了无效的译文。".into(),
        _ => "无法连接翻译服务，请检查地址、网络或代理。".into(),
    }
}

fn parse(json: &Value) -> Result<String, String> {
    let status = &json["responseStatus"];
    let status = status.as_u64().or_else(|| status.as_str()?.parse().ok());
    if status == Some(429) || json["quotaFinished"] == true { return Err(QUOTA.into()); }
    if status != Some(200) {
        return Err(match status {
            Some(403) => "MyMemory 拒绝了请求，请检查联系邮箱或稍后重试。".into(),
            Some(400) => "MyMemory 无法翻译这段文字或语言组合。".into(),
            _ => "MyMemory 暂时无法完成翻译，请稍后重试。".into(),
        });
    }
    json["responseData"]["translatedText"].as_str()
        .filter(|s| !s.trim().is_empty()).map(str::to_owned)
        .ok_or_else(|| "翻译服务返回了空译文。".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn language_direction_and_manual_target() {
        assert_eq!(detect("请打开 Rust 文档。"), "zh");
        assert_eq!(detect("日本語で検索する"), "ja");
        assert_eq!(detect("한국어"), "ko");
        assert_eq!(default_target("zh"), "en");
        assert_eq!(default_target("fr"), "zh");
        let mut t = Translation::default();
        t.queue.lock().unwrap().running = true;
        t.start("你好".into(), Some("ja"));
        assert_eq!(t.target, "ja");
    }

    #[test]
    fn segment_boundaries_preserve_format_and_every_character() {
        let text = format!("  heading\r\n\r\n  {}\n{}", "汉🦊。".repeat(200), "a".repeat(1100));
        let out = translate_parts(&text, |s| {
            assert!(s.len() <= SEGMENT_BYTES && !s.contains(['\r', '\n']));
            Ok(s.to_owned())
        }).unwrap();
        assert_eq!(out, text);
        assert!(translate_parts(&"line\n".repeat(MAX_REQUESTS + 1), |_| panic!()).is_err());
    }

    #[test]
    fn errors_and_replacement_do_not_publish_stale_content() {
        let mut t = Translation::default();
        t.queue.lock().unwrap().running = true;
        t.start("first".into(), None);
        let old = t.queue.lock().unwrap().generation;
        t.queue.lock().unwrap().reply = Some(Reply { from: "en".into(), target: "zh".into(), phase: Phase::Done("旧".into()) });
        t.start("second".into(), None);
        assert_ne!(t.queue.lock().unwrap().generation, old);
        assert!(!t.poll());
        assert_eq!(t.queue.lock().unwrap().next.as_ref().unwrap().text, "second");
        t.start("字".repeat(MAX_CHARS + 1), None);
        assert!(matches!(t.phase, Phase::Error(_)));
        assert!(t.queue.lock().unwrap().next.is_none());
        t.clear();
        assert!(t.source.is_empty() && t.phase == Phase::Idle);
    }

    #[test]
    fn parses_translation_and_keeps_quota_message_out_of_results() {
        assert_eq!(parse(&json!({"responseStatus":"200","responseData":{"translatedText":"早上好"}})).unwrap(), "早上好");
        assert_eq!(parse(&json!({"responseStatus":429,"responseData":{"translatedText":"WARNING"}})), Err(QUOTA.into()));
        assert!(parse(&json!({"responseStatus":200,"responseData":{}})).is_err());
    }

    #[test]
    #[ignore = "requires network and consumes a few characters of MyMemory quota"]
    fn live_mymemory_through_app_proxy() {
        let route = crate::general_services::network_route(ENDPOINT);
        let agent = crate::mail::proxy::agent(route.as_ref(), Duration::from_secs(12));
        let translated = request(&agent, "en", "zh", "Good morning", None).unwrap();
        assert!(translated.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}')));
    }
}
