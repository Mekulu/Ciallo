// One mail widget for all enabled accounts, using the existing local stores.
use serde_json::{json, Value};
use super::{accounts, store, Shared};
use std::sync::Arc;

const LISTED: usize = 6;

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct MailEntry {
    pub account_id: String,
    pub account_email: String,
    pub uid: u64,
    pub validity: u32,
    pub seen: bool,
    pub date_ms: u64,
    pub date_label: String,
    pub from_name: String,
    pub from_addr: String,
    pub subject: String,
    pub snippet: String,
    pub otp: Option<String>,
}

impl MailEntry {
    pub(crate) fn same_letter(&self, other: &Self) -> bool {
        self.account_id == other.account_id && self.validity == other.validity && self.uid == other.uid
    }
}

#[derive(Default, PartialEq)]
pub(crate) struct InboxSnapshot {
    pub entries: Arc<Vec<MailEntry>>,
    pub unread: usize,
    pub enabled_accounts: usize,
    pub known: bool,
    /// The six newest unread rows, with account/folder/UID for opening them.
    pub preview: Vec<Value>,
}

fn sort_by_date(entries: &mut [MailEntry]) {
    entries.sort_by(|a, b| b.date_ms.cmp(&a.date_ms)
        .then_with(|| a.account_id.cmp(&b.account_id))
        .then_with(|| b.uid.cmp(&a.uid)));
}

fn preview(entries: &[MailEntry]) -> Vec<Value> {
    entries.iter().filter(|entry| !entry.seen).take(LISTED).map(|e| json!({
        "account": e.account_id, "mailbox": e.account_email, "folder": "inbox",
        "uid": e.uid, "from": e.from_name, "subject": e.subject, "at": e.date_ms,
    })).collect()
}

pub(super) fn snapshot(sh: &Shared) -> InboxSnapshot {
    let mut result = InboxSnapshot::default();
    let mut entries = Vec::new();
    for account in accounts(sh).into_iter().filter(|a| a.on) {
        result.enabled_accounts += 1;
        let kept = store::of(sh, &account);
        let (validity, headers) = {
            let state = kept.lock();
            result.known |= state.synced[0] || !state.inbox.letters.is_empty();
            (state.inbox.validity, state.inbox.letters.values().cloned().collect::<Vec<_>>())
        };
        entries.extend(headers.into_iter().map(|e| {
            result.unread += usize::from(!e.seen);
            let date_ms = e.date.or_else(|| e.received.map(|s| s.saturating_mul(1000)))
                .and_then(|ms| u64::try_from(ms).ok()).unwrap_or(0);
            MailEntry {
                account_id: account.id.clone(),
                account_email: account.address.clone(),
                uid: u64::from(e.uid),
                validity,
                seen: e.seen,
                date_ms,
                date_label: format_mail_date(date_ms),
                from_name: if e.from.name.is_empty() { e.from.address.clone() } else { e.from.name.clone() },
                from_addr: e.from.address.clone(),
                subject: e.subject.clone(),
                snippet: e.snippet.clone(),
                otp: e.verification_code.clone().or_else(|| super::otp::extract(&e.subject, &e.snippet)),
            }
        }));
    }
    sort_by_date(&mut entries);
    result.preview = preview(&entries);
    result.entries = Arc::new(entries);
    result
}

pub(crate) fn format_mail_date(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let secs = (ms / 1000) as i64 + 8 * 3600; // 北京时间 UTC+8
    let days = secs.div_euclid(86400);
    let tod = secs.rem_euclid(86400);
    let hh = tod / 3600;
    let mm = (tod % 3600) / 60;
    let (_, m, d) = civil_from_days(days);
    format!("{m:02}/{d:02} {hh:02}:{mm:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_mail_is_sorted_across_accounts_and_keeps_the_actual_letter_target() {
        let plan = |account: &str, uid, date_ms, seen| MailEntry {
            account_id: account.into(), uid, date_ms, seen, ..MailEntry::default()
        };
        let mut entries: Vec<_> = (1..=7).map(|uid| plan("first", uid, uid * 100, false)).collect();
        entries.push(plan("second", 1, 750, false));
        entries.push(plan("first", 8, 800, true));
        entries.push(plan("second", 2, 150, false));
        sort_by_date(&mut entries);
        let rows = preview(&entries);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0]["account"], "second");
        assert_eq!(rows[0]["uid"], 1);
        assert_eq!(rows[1]["uid"], 7);
        assert_eq!(rows[5]["uid"], 3);
        assert!(rows.iter().all(|r| r["account"].is_string() && r["folder"] == "inbox" && r["uid"].is_number()));
    }
}
