// The Mail page's inbox, from the mail kept on this computer (store.rs),
// with no wait for the server: conversations (threads.rs), one account's or
// every account's as one; all, the unread or the starred. A letter read
// whole: as kept, else from the server (then kept). Opening one on the page
// marks it read, as any mail program does (here at once, on the server just
// after); listing does not, nor does handing one to an agent. A star the
// same way, back as it was when the server says no.
use std::borrow::Cow;
use std::sync::Arc;

use io_imap::types::flag::Flag;
use mail_parser::{Address, Message, MessageParser, MimeHeaders};
use serde_json::{json, Value};

use super::imap::{self, session, Fail};
use super::store::{self, Folder, MailboxVersion, Store};
use super::{account, accounts, agent, password_of, status_of, threads, Account, CONNECT};
use super::Shared;

// The most conversations at once, and the most of a letter's text/html sent to
// the page.
const MOST: u32 = 2000;
const MOST_TEXT: usize = 100_000;
const MOST_HTML: usize = 200_000;
const MAX_INLINE_IMAGES: usize = 8;
const MAX_INLINE_IMAGE_BYTES: usize = 1_500_000;
const MAX_INLINE_TOTAL_BYTES: usize = 3_500_000;

pub fn parse(raw: &[u8]) -> Option<Message<'_>> {
    MessageParser::default().parse(raw)
}

// The people in a header, as { name, address }.
pub fn people(list: Option<&Address>) -> Vec<Value> {
    list.map(|a| a.iter().map(|p| json!({ "name": p.name().unwrap_or("").trim(), "address": p.address().unwrap_or("").trim() })).collect()).unwrap_or_default()
}

// When it was sent (ms).
fn when(m: &Message) -> Option<i64> {
    m.date().map(|d| d.to_timestamp() * 1000)
}

// A letter's text: its plain part, else its HTML made plain; lines ending
// in \n and no more than one blank line in a row.
pub fn text(m: &Message) -> String {
    let body = m.body_text(0).unwrap_or(Cow::Borrowed(""));
    let mut out = String::with_capacity(body.len());
    let mut blank = 0;
    for line in body.replace("\r\n", "\n").split('\n') {
        let line = line.trim_end();
        blank = if line.is_empty() { blank + 1 } else { 0 };
        if blank < 2 {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

// A letter's attachments: name, size, type.
pub fn attachments(m: &Message) -> Vec<Value> {
    m.attachments()
        .map(|a| {
            let kind = a.content_type().map(|t| format!("{}/{}", t.ctype(), t.subtype().unwrap_or(""))).unwrap_or_default();
            json!({ "name": a.attachment_name().unwrap_or(""), "size": a.contents().len(), "type": kind })
        })
        .collect()
}

// Which conversations the inbox shows: all, those with a letter unread, or
// with one starred.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Filter {
    All,
    Unseen,
    Flagged,
}

impl Filter {
    fn parse(s: &str) -> Filter {
        match s {
            "unseen" | "unread" => Filter::Unseen,
            "flagged" | "starred" => Filter::Flagged,
            _ => Filter::All,
        }
    }
}

// The accounts' conversations as kept, newest first (by their newest
// letter): the first `count`, how many there are, how many letters the
// inbox holds; the accounts that cannot be reached, with why; whether a
// first sync is still under way.
fn list(sh: &Shared, all: Vec<Account>, count: u32, filter: Filter) -> Value {
    let limit = count.clamp(1, MOST) as usize;
    let statuses: Vec<(Account, Value)> = all
        .into_iter()
        .map(|a| {
            let status = status_of(sh, &a.id);
            (a, status)
        })
        .collect();
    let (mut threads, mut total, mut letters, mut errors, mut syncing) = (Vec::new(), 0, 0, Vec::new(), false);
    for (a, status) in &statuses {
        let st = store::of(sh, a);
        let (entries, synced) = {
            let s = st.lock();
            (s.entries(), s.synced[0])
        };
        let (page, count) = threads::page(a, &entries, filter, limit);
        threads.extend(page);
        total += count;
        letters += entries[0].len();
        if status["state"] == "error" {
            errors.push(json!({ "account": a.id, "error": status["error"] }));
        } else if a.on && !synced {
            syncing = true;
        }
    }
    threads.sort_by_key(|t| std::cmp::Reverse(t["latest"].as_i64().unwrap_or(0)));
    threads.truncate(limit);
    json!({ "ok": true, "total": total, "letters": letters, "threads": threads, "errors": errors, "syncing": syncing })
}

// A letter whole: as kept, else from the server (then kept).
pub fn raw(sh: &Shared, account: &Account, folder: Folder, uid: u32) -> Result<Option<Arc<Vec<u8>>>, Fail> {
    let st = store::of(sh, account);
    let version = st.lock().get(folder).version();
    read_raw(sh, account, &st, folder, &version, uid, false)
}

fn read_raw(sh: &Shared, account: &Account, st: &Arc<Store>, folder: Folder, version: &MailboxVersion, uid: u32, opened: bool) -> Result<Option<Arc<Vec<u8>>>, Fail> {
    if let Some(kept) = st.body(folder, version, uid, opened) {
        return Ok(Some(Arc::new(kept)));
    }
    if !st.current(folder, version) {
        return Ok(None);
    }
    let mailbox = imap::mailbox(&version.name).ok_or_else(|| Fail::Other("no such folder".into()))?;
    let mut s = session(&account.server, &password_of(sh, account)?, CONNECT)?;
    let opened_folder = s.folder(mailbox, false)?;
    if version.validity != 0 && opened_folder.validity != version.validity {
        return Ok(None);
    }
    let got = s.letter(uid)?;
    s.logout();
    if !st.current(folder, version) {
        return Ok(None);
    }
    let Some((raw, _)) = got else { return Ok(None) };
    let raw = Arc::new(raw);
    let (st, version, body) = (st.clone(), version.clone(), raw.clone());
    // A network fetch can be displayed before the account's disk queue
    // writes the same bytes into the offline cache.
    std::thread::spawn(move || {
        st.keep_body(folder, &version, uid, &body, true);
        st.save();
    });
    Ok(Some(raw))
}

// A flag put on a letter or taken off: here at once, then on the server;
// back as it was when the server says no.
pub fn set_flag(sh: &Shared, account: &Account, folder: Folder, uid: u32, flag: Flag<'static>, what: &str, on: bool) -> Result<(), Fail> {
    let st = store::of(sh, account);
    let version = st.lock().get(folder).version();
    set_flag_in(sh, account, &st, folder, &version, uid, flag, what, on)
}

fn set_flag_in(sh: &Shared, account: &Account, st: &Store, folder: Folder, version: &MailboxVersion, uid: u32, flag: Flag<'static>, what: &str, on: bool) -> Result<(), Fail> {
    let _writing = st.flag_write.lock().unwrap();
    if !st.current(folder, version) { return Ok(()); }
    let before = st.set_flag(folder, version, uid, what, on);
    let told = (|| -> Result<(), Fail> {
        let mailbox = imap::mailbox(&version.name).ok_or_else(|| Fail::Other("no such folder".into()))?;
        let mut s = session(&account.server, &password_of(sh, account)?, CONNECT)?;
        let opened = s.folder(mailbox, true)?;
        if version.validity != 0 && opened.validity != version.validity {
            return Err(Fail::Other("mailbox changed".into()));
        }
        s.set_flag(uid, flag, on)?;
        s.logout();
        Ok(())
    })();
    if let (Err(_), Some(before)) = (&told, before) {
        st.set_flag(folder, version, uid, what, before);
    }
    st.save();
    told
}

// Extract offline cid: inline images referenced by the letter's HTML (capped for low memory).
fn inline_images(m: &Message, html: &str) -> serde_json::Map<String, Value> {
    use base64::Engine;
    let mut map = serde_json::Map::new();
    if html.is_empty() || !html.to_ascii_lowercase().contains("cid:") {
        return map;
    }
    let html_lower = html.to_ascii_lowercase();
    let mut total_bytes = 0usize;
    for part in &m.parts {
        if map.len() >= MAX_INLINE_IMAGES {
            break;
        }
        let Some(cid) = part.content_id() else { continue; };
        let clean_cid = cid.trim().trim_matches(|c| c == '<' || c == '>').to_ascii_lowercase();
        if clean_cid.is_empty() || !html_lower.contains(&clean_cid) {
            continue;
        }
        let is_img = part.content_type().is_some_and(|t| t.ctype().eq_ignore_ascii_case("image"));
        if !is_img {
            continue;
        }
        let bytes = part.contents();
        if bytes.len() < 64 || bytes.len() > MAX_INLINE_IMAGE_BYTES || total_bytes + bytes.len() > MAX_INLINE_TOTAL_BYTES {
            continue;
        }
        total_bytes += bytes.len();
        map.insert(
            clean_cid,
            Value::String(base64::engine::general_purpose::STANDARD.encode(bytes)),
        );
    }
    map
}

// A letter for the page.
fn view(m: &Message) -> Value {
    let text = text(m);
    let cut = text.char_indices().nth(MOST_TEXT).map_or(text.as_str(), |(at, _)| &text[..at]);
    let html_raw = m.body_html(0).unwrap_or(Cow::Borrowed(""));
    let html_cut = html_raw.char_indices().nth(MOST_HTML).map_or(html_raw.as_ref(), |(at, _)| &html_raw[..at]);
    let inline = inline_images(m, html_cut);
    json!({
        "from": people(m.from()),
        "to": people(m.to()),
        "cc": people(m.cc()),
        "replyTo": people(m.reply_to()),
        "references": m.references().as_text_list().map(|l| l.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect::<Vec<_>>()).unwrap_or_default(),
        "subject": m.subject().unwrap_or("").trim(),
        "date": when(m),
        "messageId": m.message_id().unwrap_or(""),
        "text": cut,
        "html": html_cut,
        "inlineImages": inline,
        "verificationCode": super::otp::extract(m.subject().unwrap_or(""), &text),
        "cut": cut.len() < text.len(),
        "attachments": attachments(m),
    })
}

fn failed(fail: Fail) -> Value {
    json!({ "ok": false, "error": fail.json() })
}

fn gone() -> Value {
    json!({ "ok": false, "error": { "kind": "gone", "text": "" } })
}

// The inbox's conversations: one account's, or ("*") every account's as one.
pub(super) fn mail_letters(sh: &Shared, id: String, count: u32, filter: String) -> Value {
    let filter = Filter::parse(&filter);
    let all: Vec<Account> = accounts(&sh).into_iter().filter(|a| id == "*" || a.id == id).collect();
    if all.is_empty() && id != "*" {
        return gone();
    }
    list(sh, all, count, filter)
}

// A letter starred, or not any more.
pub(super) fn mail_flag(sh: &Shared, id: String, uid: u32, on: bool, folder: Folder) -> Value {
    let Some(account) = account(&sh, &id) else { return gone() };
    let got = set_flag(sh, &account, folder, uid, Flag::Flagged, "flagged", on);
    match got {
        Ok(()) => json!({ "ok": true }),
        Err(fail) => failed(fail),
    }
}

// A letter opened on the page: read whole (as kept, or from the server) and
// marked read (here at once, on the server just after); with its talk with
// an agent, if there is one.
pub(super) fn mail_letter(sh: &Arc<Shared>, id: String, uid: u32, folder: Folder, validity: Option<u32>) -> Value {
    let Some(account) = account(&sh, &id) else { return gone() };
    read_letter(sh, &account, folder, uid, validity)
}

fn read_letter(sh: &Arc<Shared>, account: &Account, folder: Folder, uid: u32, validity: Option<u32>) -> Value {
    let st = store::of(sh, account);
    let version = st.lock().get(folder).version();
    if validity.is_some_and(|expected| expected != version.validity) { return gone(); }
    let raw = match read_raw(sh, account, &st, folder, &version, uid, true) {
        Ok(Some(raw)) => raw,
        Ok(None) => return json!({ "ok": false, "error": { "kind": "noLetter", "text": "" } }),
        Err(fail) => return failed(fail),
    };
    let Some(m) = parse(&raw) else { return json!({ "ok": false, "error": { "kind": "other", "text": "unreadable" } }) };
    let (seen, flagged) = {
        let mut s = st.lock();
        if !s.matches(folder, &version) {
            return gone();
        }
        // Opened: kept, whatever is kept offline.
        s.opened(folder, uid);
        s.get(folder).letters.get(&uid).map_or((false, false), |e| (e.seen, e.flagged))
    };
    st.save();
    if !seen {
        let (sh2, a) = (Arc::clone(sh), account.clone());
        std::thread::spawn(move || {
            if let Err(fail) = set_flag_in(&sh2, &a, &st, folder, &version, uid, Flag::Seen, "seen", true) {
                sh2.log(&format!("mail {}: letter {uid} not marked read: {fail:?}", a.id));
            }
        });
    }
    let mut letter = view(&m);
    letter["uid"] = json!(uid);
    let key = agent::key(&account.id, uid, m.message_id());
    letter["key"] = json!(key);
    letter["account"] = json!(account.id);
    letter["folder"] = json!(folder.name());
    letter["flagged"] = json!(flagged);
    json!({ "ok": true, "letter": letter, "talk": agent::talk_view(sh, &key) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_code_is_read_from_decoded_html_not_attachment_text() {
        let raw = b"From: service@example.test\r\nSubject: Sign in\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<p>Your verification code is <strong>0A12b3</strong>.</p>\r\n--b\r\nContent-Type: text/plain; name=notes.txt\r\nContent-Disposition: attachment; filename=notes.txt\r\n\r\nYour verification code is 999999\r\n--b--\r\n";
        let m = parse(raw).unwrap();
        assert_eq!(view(&m)["verificationCode"], "0A12b3");
        assert_eq!(view(&m)["attachments"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_letter_reads_as_text_and_attachments() {
        let raw = b"From: \"Zhang San\" <zs@vendor.example>\r\nTo: me@example.test, Li <li@example.test>\r\nSubject: =?UTF-8?B?5ZCI5ZCM?=\r\nDate: Fri, 09 Oct 2026 10:15:00 +0800\r\nMessage-ID: <c4@vendor.example>\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nline one\r\n\r\n\r\n\r\nline two   \r\n--b\r\nContent-Type: text/plain; name=notes.txt\r\nContent-Disposition: attachment; filename=notes.txt\r\n\r\nabc\r\n--b--\r\n";
        let m = parse(raw).unwrap();
        assert_eq!(text(&m), "line one\n\nline two");
        let v = view(&m);
        assert_eq!(v["subject"], "合同");
        assert_eq!(v["to"][1], json!({ "name": "Li", "address": "li@example.test" }));
        assert_eq!(v["attachments"][0]["name"], "notes.txt");
        assert_eq!((v["replyTo"].as_array().map(Vec::len), v["references"].as_array().map(Vec::len)), (Some(0), Some(0)));
        let replied = parse(b"From: a@b.test\r\nReply-To: List <list@b.test>\r\nReferences: <r1@x> <r2@x>\r\nSubject: s\r\n\r\nhi\r\n").unwrap();
        assert_eq!((view(&replied)["replyTo"][0]["address"].as_str(), view(&replied)["references"].clone()), (Some("list@b.test"), json!(["r1@x", "r2@x"])));
        assert_eq!(v["date"], 1_791_512_100_000i64);
    }
}
