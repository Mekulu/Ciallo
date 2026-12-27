use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use skia_safe::Color;
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, time::Duration};
use crate::config::AppConfig;

pub const PRICE_CACHE_FILE: &str = "token-prices.json";
const PRICE_TTL_SECS: u64 = 86_400;

pub(crate) fn token_parts() -> [Color; 4] {
    use crate::graphics::theme::{self, AccentRole};
    [AccentRole::Blue, AccentRole::Mint, AccentRole::Purple, AccentRole::Orange].map(theme::accent)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TokenSubscription {
    pub usd: f64,
    pub renew_day: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_key: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TokenPrice {
    pub alias: String,
    pub input: f64,
    pub cached: f64,
    pub write: f64,
    pub output: f64,
}

fn read_json(path: &Path) -> Value {
    fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn display(cfg: &AppConfig) -> Value {
    display_data(cfg, Value::Null, Value::Null, Value::Null)
}

// The companion can replace a rates, environment or price file between polls.
// Include both roots so a newly created native file supersedes the legacy fallback.
#[derive(Default, PartialEq)]
pub(crate) struct DisplayFiles([Option<(std::time::SystemTime, u64)>; 6]);

impl DisplayFiles {
    pub(crate) fn inspect(native: &Path, original: Option<&Path>) -> Self {
        let names = ["token-rates.json", "usage-environment.json", PRICE_CACHE_FILE];
        Self(std::array::from_fn(|i| {
            let root = if i < 3 { native } else { original? };
            let meta = fs::metadata(root.join(names[i % 3])).ok()?;
            Some((meta.modified().ok()?, meta.len()))
        }))
    }
}

pub fn read_display(cfg: &AppConfig, native: &Path, original: Option<&Path>) -> Value {
    let exchange = read_json(&native.join("token-rates.json"));
    let exchange = if exchange["rates"].is_object() { exchange } else {
        original.map(|path| read_json(&path.join("token-rates.json"))).unwrap_or_default()
    };
    let environment = read_json(&native.join("usage-environment.json"));
    let environment = if environment["services"].is_object() { environment } else {
        original.map(|path| read_json(&path.join("usage-environment.json"))).unwrap_or_default()
    };
    let price_catalog = read_price_meta(native);
    let price_catalog = if price_catalog.is_object() { price_catalog } else {
        original.map(read_price_meta).unwrap_or_default()
    };
    display_data(cfg, exchange, environment, price_catalog)
}

fn display_data(cfg: &AppConfig, exchange: Value, environment: Value, price_catalog: Value) -> Value {
    let currency = if matches!(cfg.token_currency.as_str(), "CNY" | "JPY") { &cfg.token_currency } else { "USD" };
    let mut rates = exchange["rates"].as_object().cloned().unwrap_or_default();
    for (code, rate) in &cfg.token_rates {
        if matches!(code.as_str(), "CNY" | "JPY") && rate.is_finite() && *rate > 0.0 {
            rates.insert(code.clone(), json!(rate));
        }
    }
    rates.insert("USD".into(), json!(1.0));
    json!({"currency":currency, "rate":rates.get(currency), "rates":rates,
        "subscriptions":cfg.token_subscriptions, "services":environment["services"],
        "priceCatalog":price_catalog})
}

pub fn money(usd: f64, tokens: u64, unpriced: u64, display: &Value) -> String {
    if !usd.is_finite() || (tokens > 0 && unpriced >= tokens) { return "—".into(); }
    let currency = display["currency"].as_str().unwrap_or("USD");
    let rate = display["rate"].as_f64().or_else(|| (currency == "USD").then_some(1.0));
    let Some(rate) = rate.filter(|v| v.is_finite() && *v > 0.0) else { return "—".into(); };
    let prefix = if unpriced > 0 { "≥ " } else { "≈ " };
    let amount = usd * rate;
    match currency {
        "CNY" => format!("{prefix}¥{amount:.2}"),
        "JPY" => format!("{prefix}¥{amount:.0}"),
        _ => format!("{prefix}${amount:.2}"),
    }
}

pub fn value_money(sum: &Value, display: &Value) -> String {
    sum["costUsd"].as_f64().map(|usd| money(usd, sum["tokens"].as_u64().unwrap_or(0),
        sum["unpricedTokens"].as_u64().unwrap_or(0), display)).unwrap_or_else(|| "—".into())
}

pub fn speed(sum: &Value) -> String {
    format_speed(sum["avgTps"].as_f64())
}

pub fn format_speed(rate: Option<f64>) -> String {
    match rate.filter(|v| v.is_finite() && *v > 0.0) {
        Some(v) if v >= 1_000_000.0 => format!("{:.1}M t/s", v / 1_000_000.0),
        Some(v) if v >= 1_000.0 => format!("{:.1}k t/s", v / 1_000.0),
        Some(v) if v >= 100.0 => format!("{v:.0} t/s"),
        Some(v) if v < 0.1 => "<0.1 t/s".into(),
        Some(v) => format!("{v:.1} t/s"),
        None => "—".into(),
    }
}

pub fn percent_hit(sum: &Value) -> String {
    sum["cacheHit"].as_f64().map(|v| format!("{:.0}%", v * 100.0)).unwrap_or_else(|| "—".into())
}

pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn currency_follows_configured_rate_and_preserves_unpriced_usage() {
        assert_eq!(money(2.0, 100, 50, &json!({"currency":"CNY","rate":7.0})), "≥ ¥14.00");
        assert_eq!(money(2.0, 100, 0, &json!({"currency":"JPY","rate":148.69})), "≈ ¥297");
        assert_eq!(money(0.0, 100, 100, &Value::Null), "—");
        assert_eq!(money(2.0, 100, 0, &json!({"currency":"CNY"})), "—");
    }

    #[test]
    fn parses_models_dev_and_openrouter_pricing_catalogs() {
        let md = json!({
            "openai": {"models": {
                "gpt-6.3-astra": {"cost": {"input": 8, "output": 40, "cache_read": 0.4, "cache_write": 10}},
                "free-only": {"cost": {"input": 0, "output": 0}}
            }},
            "thirdparty": {"models": {
                "openai/gpt-6.3-astra": {"cost": {"input": 99, "output": 99}},
                "brand-new-model": {"cost": {"input": 1.5, "output": 6.0}}
            }}
        });
        let parsed = parse_models_dev_prices(&md);
        // 官方 provider 优先，不被第三方高价覆盖
        assert_eq!(parsed.get("gpt-6.3-astra"), Some(&[8.0, 0.4, 10.0, 40.0]));
        assert_eq!(parsed.get("brand-new-model"), Some(&[1.5, 1.5, 1.875, 6.0]));
        assert!(!parsed.contains_key("free-only"));

        let or = json!({"data": [
            {"id": "openai/gpt-6.3-astra", "pricing": {"prompt": "0.000008", "completion": "0.00004", "input_cache_read": "0.0000004", "input_cache_write": "0.00001"}},
            {"id": "openai/gpt-6.3-astra:batch", "pricing": {"prompt": "0.000004", "completion": "0.00002"}},
            {"id": "anthropic/claude-opus-5.5", "pricing": {"prompt": "0.000004", "completion": "0.00002", "input_cache_read": "0.0000002"}}
        ]});
        let parsed_or = parse_openrouter_prices(&or);
        assert_eq!(parsed_or.get("gpt-6.3-astra"), Some(&[8.0, 0.4, 10.0, 40.0]));
        assert_eq!(parsed_or.get("claude-opus-5.5"), Some(&[4.0, 0.2, 5.0, 20.0]));
        assert_eq!(parsed_or.len(), 2);
    }
}

pub fn time_label(ms: u64) -> String {
    use windows::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
    if ms == 0 { return "—".into(); }
    let ticks = ms.saturating_mul(10_000).saturating_add(116_444_736_000_000_000);
    let input = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    if unsafe { FileTimeToSystemTime(&input, &mut utc) }.is_err() ||
        unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.is_err() { return "—".into(); }
    format!("{} / {}  {:02}:{:02}", local.wMonth, local.wDay, local.wHour, local.wMinute)
}

pub fn refresh_exchange(native: &Path) {
    use std::{os::windows::process::CommandExt, process::Command};
    let path = native.join("token-rates.json");
    let at = crate::agent_hub::now_ms() / 1000;
    let cached = read_json(&path);
    if cached["at"].as_u64().is_some_and(|time| at.saturating_sub(time) < 86_400) { return; }
    let Ok(result) = Command::new("curl.exe").args(["-fsS", "--max-time", "6",
        "https://api.frankfurter.dev/v2/rates?base=USD&quotes=CNY,JPY"])
        .creation_flags(0x0800_0000).output() else { return; };
    if !result.status.success() { return; }
    let Ok(payload) = serde_json::from_slice::<Vec<Value>>(&result.stdout) else { return; };
    let values: BTreeMap<_, _> = payload.iter().filter_map(|row| {
        let code = row["quote"].as_str().filter(|code| matches!(*code,"CNY"|"JPY"))?;
        let rate = row["rate"].as_f64().filter(|amount| amount.is_finite() && *amount > 0.0)?;
        Some((code, rate))
    }).collect();
    if values.len() != 2 { return; }
    let temporary = path.with_extension("tmp");
    let _ = fs::create_dir_all(native).and_then(|()|fs::write(&temporary, json!({"at":at,"rates":values}).to_string()))
        .and_then(|()|fs::rename(temporary, path));
}

pub(crate) fn price_cache_path(native: &Path) -> PathBuf {
    native.join(PRICE_CACHE_FILE)
}

pub(crate) fn read_price_meta(native: &Path) -> Value {
    let cached = read_json(&price_cache_path(native));
    let Some(prices) = cached["prices"].as_object().filter(|m| !m.is_empty()) else {
        return Value::Null;
    };
    json!({
        "at": cached["at"].as_u64().unwrap_or(0),
        "updated": cached["updated"].as_str().unwrap_or(""),
        "source": cached["source"].as_str().unwrap_or(""),
        "count": prices.len(),
    })
}

pub(crate) fn read_price_cache(native: &Path) -> Option<(String, BTreeMap<String, [f64; 4]>)> {
    let cached = read_json(&price_cache_path(native));
    let obj = cached["prices"].as_object()?;
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        let Some(arr) = v.as_array().filter(|a| a.len() == 4) else { continue };
        let (Some(i), Some(c), Some(w), Some(o)) = (arr[0].as_f64(), arr[1].as_f64(), arr[2].as_f64(), arr[3].as_f64()) else { continue };
        if [i, c, w, o].iter().all(|x| x.is_finite() && *x >= 0.0) {
            out.insert(k.to_ascii_lowercase(), [i, c, w, o]);
        }
    }
    if out.is_empty() {
        return None;
    }
    let updated = cached["updated"].as_str().unwrap_or("").to_owned();
    Some((updated, out))
}

fn normalize_price_key(raw: &str) -> Option<String> {
    let tail = raw.trim().rsplit('/').next()?.trim();
    if tail.is_empty() || tail.len() > 128 || tail.contains(':') {
        return None;
    }
    Some(tail.to_ascii_lowercase())
}

fn round_rate(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

pub(crate) fn parse_models_dev_prices(root: &Value) -> BTreeMap<String, [f64; 4]> {
    let mut out = BTreeMap::new();
    let Some(providers) = root.as_object() else { return out };
    const OFFICIAL: &[&str] = &[
        "openai", "anthropic", "google", "deepseek", "xai",
        "moonshotai", "zhipuai", "zai", "minimax", "alibaba", "qwen", "mistral", "cohere",
    ];
    let mut insert_provider = |provider: &Value| {
        let Some(models) = provider["models"].as_object() else { return };
        for (raw_id, info) in models {
            let Some(key) = normalize_price_key(raw_id) else { continue };
            if out.contains_key(&key) { continue; }
            let cost = &info["cost"];
            let (Some(input), Some(output)) = (
                cost["input"].as_f64().filter(|v| v.is_finite() && *v >= 0.0),
                cost["output"].as_f64().filter(|v| v.is_finite() && *v >= 0.0),
            ) else { continue };
            if input == 0.0 && output == 0.0 { continue; }
            let cached = cost["cache_read"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(input);
            let write = cost["cache_write"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or_else(|| round_rate(input * 1.25));
            out.insert(key, [round_rate(input), round_rate(cached), round_rate(write), round_rate(output)]);
        }
    };
    for &id in OFFICIAL {
        if let Some(provider) = providers.get(id) {
            insert_provider(provider);
        }
    }
    for (id, provider) in providers {
        if !OFFICIAL.contains(&id.as_str()) {
            insert_provider(provider);
        }
    }
    out
}

pub(crate) fn parse_openrouter_prices(root: &Value) -> BTreeMap<String, [f64; 4]> {
    let mut out = BTreeMap::new();
    let Some(rows) = root["data"].as_array() else { return out };
    const OFFICIAL_PREFIXES: &[&str] = &[
        "openai/", "anthropic/", "google/", "deepseek/", "x-ai/",
        "moonshotai/", "z-ai/", "minimax/", "qwen/", "mistralai/", "cohere/",
    ];
    let parse_per_million = |val: &Value| -> Option<f64> {
        let n = val.as_f64().or_else(|| val.as_str()?.trim().parse::<f64>().ok())?;
        (n.is_finite() && n >= 0.0).then(|| round_rate(n * 1_000_000.0))
    };
    for official_pass in [true, false] {
        for row in rows {
            let Some(full_id) = row["id"].as_str() else { continue };
            let is_official = OFFICIAL_PREFIXES.iter().any(|p| full_id.starts_with(p));
            if is_official != official_pass { continue; }
            let Some(key) = normalize_price_key(full_id) else { continue };
            if out.contains_key(&key) { continue; }
            let pricing = &row["pricing"];
            let (Some(input), Some(output)) = (
                parse_per_million(&pricing["prompt"]),
                parse_per_million(&pricing["completion"]),
            ) else { continue };
            if input == 0.0 && output == 0.0 { continue; }
            let cached = parse_per_million(&pricing["input_cache_read"]).unwrap_or(input);
            let write = parse_per_million(&pricing["input_cache_write"])
                .unwrap_or_else(|| round_rate(input * 1.25));
            out.insert(key, [input, cached, write, output]);
        }
    }
    out
}

fn fetch_json_url(url: &str, max_bytes: u64) -> Option<Value> {
    let route = crate::general_services::network_route(url);
    let agent = crate::mail::proxy::agent(route.as_ref(), Duration::from_secs(15));
    if let Ok(mut resp) = agent.get(url).header("User-Agent", "Ciallo").call() {
        if let Ok(json) = resp.body_mut().with_config().limit(max_bytes).read_json::<Value>() {
            return Some(json);
        }
    }
    use std::{os::windows::process::CommandExt, process::Command};
    let output = Command::new("curl.exe")
        .args(["-fsS", "--max-time", "15", "-A", "Ciallo", url])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.len() as u64 > max_bytes {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

/// 定期在线同步最新模型单价并缓存至 `<data>/token-prices.json`（每 24 小时自动刷新，可强制触发）
pub fn refresh_model_prices(native: &Path, force: bool) -> bool {
    let path = price_cache_path(native);
    let at = crate::agent_hub::now_ms() / 1000;
    if !force {
        let cached = read_json(&path);
        let fresh = cached["at"].as_u64().is_some_and(|t| at.saturating_sub(t) < PRICE_TTL_SECS);
        let has_rows = cached["prices"].as_object().is_some_and(|m| !m.is_empty());
        if fresh && has_rows {
            return false;
        }
    }

    let fetched = fetch_json_url("https://models.dev/api.json", 24 * 1024 * 1024)
        .map(|root| ("models.dev", parse_models_dev_prices(&root)))
        .filter(|(_, map)| map.len() >= 20)
        .or_else(|| {
            fetch_json_url("https://openrouter.ai/api/v1/models", 8 * 1024 * 1024)
                .map(|root| ("openrouter", parse_openrouter_prices(&root)))
                .filter(|(_, map)| map.len() >= 20)
        });

    let Some((source, prices)) = fetched else { return false };
    let (_, updated) = crate::token_usage::local_midnight();
    let payload = json!({
        "at": at,
        "updated": updated,
        "source": source,
        "prices": prices,
    });
    let temporary = path.with_extension("tmp");
    fs::create_dir_all(native)
        .and_then(|()| fs::write(&temporary, payload.to_string()))
        .and_then(|()| fs::rename(&temporary, &path))
        .is_ok()
}
