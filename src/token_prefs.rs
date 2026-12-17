use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use skia_safe::Color;
use std::{fs, path::Path};
use crate::config::AppConfig;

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
    display_data(cfg, Value::Null, Value::Null)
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
    display_data(cfg, exchange, environment)
}

fn display_data(cfg: &AppConfig, exchange: Value, environment: Value) -> Value {
    let currency = if matches!(cfg.token_currency.as_str(), "CNY" | "JPY") { &cfg.token_currency } else { "USD" };
    let mut rates = exchange["rates"].as_object().cloned().unwrap_or_default();
    for (code, rate) in &cfg.token_rates {
        if matches!(code.as_str(), "CNY" | "JPY") && rate.is_finite() && *rate > 0.0 {
            rates.insert(code.clone(), json!(rate));
        }
    }
    rates.insert("USD".into(), json!(1.0));
    json!({"currency":currency, "rate":rates.get(currency), "rates":rates,
        "subscriptions":cfg.token_subscriptions, "services":environment["services"]})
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
    use std::{collections::BTreeMap, os::windows::process::CommandExt, process::Command};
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
