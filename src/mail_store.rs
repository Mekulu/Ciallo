//! In-memory mail façade for the existing island UI.
use std::sync::Arc;

use serde_json::Value;

use crate::clipboard_store::write_private_text_to_clipboard;
use crate::mail::{MailEngine, MailTask};
pub(crate) use crate::mail::MailEntry;

#[derive(Debug, Clone)]
pub struct MailOtpNotice {
    pub key: String,
    pub code: String,
    pub sender: String,
    pub subject: String,
    pub remaining_s: f32,
}

pub struct MailStore {
    engine: Option<MailEngine>,
    pub entries: Arc<Vec<MailEntry>>,
    pub unread_count: usize,
    pub revision: u64,
    pub active_otp: Option<MailOtpNotice>,
    pub copy_feedback: String,
    copy_feedback_ttl: f32,
    otp_candidates: Vec<(MailEntry, f32)>,
    pub arrivals: Vec<MailEntry>,
    pub agent_notices: Vec<crate::mail::AgentNotice>,
}

impl MailStore {
    pub(crate) fn new(engine: Option<MailEngine>) -> Self {
        Self {
            engine, entries: Arc::default(), unread_count: 0, revision: 0,
            active_otp: None, copy_feedback: String::new(), copy_feedback_ttl: 0.0,
            otp_candidates: Vec::new(), arrivals: Vec::new(), agent_notices: Vec::new(),
        }
    }

    pub(crate) fn engine(&self) -> Option<&MailEngine> {
        self.engine.as_ref()
    }

    pub(crate) fn read(&self, entry: &MailEntry) -> Option<MailTask<Value>> {
        Some(self.engine()?.open_inbox_entry(entry))
    }

    pub fn tick(&mut self, dt: f32) {
        if self.copy_feedback_ttl > 0.0 {
            self.copy_feedback_ttl -= dt;
            if self.copy_feedback_ttl <= 0.0 { self.copy_feedback.clear(); }
        }
        if let Some(otp) = &mut self.active_otp {
            otp.remaining_s -= dt;
            if otp.remaining_s <= 0.0 { self.active_otp = None; }
        }
        self.otp_candidates.retain_mut(|(_, remaining)| {
            *remaining -= dt;
            *remaining > 0.0
        });

        let Some(engine) = &self.engine else { return };
        self.agent_notices.extend(engine.take_agent_notices());
        let (inbox, arrivals) = engine.poll_inbox();
        let updated = !Arc::ptr_eq(&inbox.entries, &self.entries);
        if updated {
            self.entries = inbox.entries.clone();
            self.revision = self.revision.wrapping_add(1);
        }
        self.unread_count = inbox.unread;
        if !updated && arrivals.is_empty() { return; }
        self.otp_candidates.extend(arrivals.iter().cloned().map(|row| (row, 12.0)));
        self.arrivals.extend(arrivals);
        let mut next = None;
        self.otp_candidates.retain(|(candidate, remaining)| {
            let Some(row) = self.entries.iter().find(|row| row.same_letter(candidate) && !row.seen) else { return false; };
            let Some(code) = &row.otp else { return true; };
            if next.as_ref().is_none_or(|(date, _)| row.date_ms > *date) {
                next = Some((row.date_ms, MailOtpNotice {
                    key: format!("{}:{}:{}", row.account_id, row.validity, row.uid),
                    code: code.clone(), sender: row.from_name.clone(), subject: row.subject.clone(),
                    remaining_s: *remaining,
                }));
            }
            false
        });
        if let Some((_, notice)) = next {
            self.active_otp = Some(notice);
        }
    }

    pub fn copy_code(&mut self, code: &str) -> bool {
        let ok = write_private_text_to_clipboard(code);
        if ok {
            self.copy_feedback = format!("已复制验证码 {code}");
            self.copy_feedback_ttl = 2.2;
            if self.active_otp.as_ref().is_some_and(|o| o.code == code) {
                self.active_otp = None;
            }
        }
        ok
    }

    pub fn seed_preview_otp(&mut self) {
        self.active_otp = Some(MailOtpNotice {
            key: "preview:otp".into(),
            code: "482916".into(),
            sender: "GitHub".into(),
            subject: "[GitHub] Sudo verification code".into(),
            remaining_s: 12.0,
        });
    }
}

impl Drop for MailStore {
    fn drop(&mut self) {
        if let Some(engine) = &self.engine { engine.stop(); }
    }
}
