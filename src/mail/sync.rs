// Keeping an account's store as its server has it (store.rs), the way
// Thunderbird keeps an IMAP account offline: a thread for each account
// that is on, over a connection of its own.
// - Each folder, the inbox then the Sent folder, opened read-only (EXAMINE):
//   another UIDVALIDITY, and it is begun again. Then every letter's UID and
//   flags (UID FETCH 1:* FLAGS): the flags taken (not over ones just changed
//   here), letters no longer there gone, letters not kept yet asked for by
//   their header fields, newest first, a hundred at a time (the page shows
//   them as they come).
// - Then every letter to be kept offline (store.rs Offline, the setting
//   mailOffline: the last year by default) not yet kept whole comes down
//   (BODY.PEEK[]), newest first, five seconds at a time, with a look for
//   new mail in between (and every two minutes the inbox's flags again);
//   ones that came down ahead and are no longer to be kept, let go.
// - IDLE pushes wake the inbox at once. A lightweight new-UID check also
//   runs after ten seconds of waiting. Flags are reconciled on
//   push, manual refresh, and every two minutes. Sent is checked every ten
//   minutes or when a letter was sent (kick).
// - A connection that breaks (a proxy restarted with it) is made again after
//   15 s, 30 s… up to 5 minutes; at once when the way there changed
//   meanwhile (Windows' proxy switched on or off).
// Nothing is marked read here: folders are EXAMINEd and letters PEEKed.
// The account's widget (unread, the newest unread letter, new mail opening
// the island) comes from the store, at once from what was kept.
use std::collections::HashSet;
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use io_imap::types::mailbox::Mailbox;
use serde_json::json;

use super::imap::{self, session, Fail, Session};
use super::proxy;
use super::store::{self, Entry, Folder, MailboxVersion, Offline, Store};
use super::{password_of, show, Account, Watch, CONNECT, POLL};
use super::{now_ms, Shared};

// The header fields a letter is kept by.
pub const FIELDS: [&str; 9] = ["FROM", "TO", "CC", "SUBJECT", "DATE", "MESSAGE-ID", "IN-REPLY-TO", "REFERENCES", "CONTENT-TYPE"];
const HEADS_AT_ONCE: usize = 100;
const BODIES_FOR: Duration = Duration::from_secs(5);
const SENT_EVERY: Duration = Duration::from_secs(600);
// While a big mailbox comes down, its flags taken again this often (read,
// starred, deleted elsewhere meanwhile).
const FLAGS_EVERY: Duration = Duration::from_secs(120);

pub(super) struct Arrival {
    pub(super) validity: u32,
    pub(super) uids: Vec<u32>,
}

struct Arrivals {
    validity: u32,
    last_uid: u32,
    started: Option<i64>,
}

impl Arrivals {
    fn new(inbox: &store::Kept, started: i64) -> Self {
        Self { validity: inbox.validity, last_uid: inbox.letters.keys().next_back().copied().unwrap_or(0), started: Some(started) }
    }

    fn take(&mut self, inbox: &store::Kept) -> Option<Arrival> {
        let started = self.started.take();
        let newest = inbox.letters.keys().next_back().copied().unwrap_or(0);
        let after = if self.validity == inbox.validity {
            let after = self.last_uid;
            self.last_uid = newest.max(after);
            after
        } else {
            self.validity = inbox.validity;
            self.last_uid = newest;
            // A server that renumbered its mailbox does not make history new.
            started?;
            0
        };
        // Initial synchronization stays quiet for history from before startup.
        let uids: Vec<_> = inbox.letters.range((Excluded(after), Unbounded)).rev()
            .filter(|(_, entry)| !entry.seen && started.is_none_or(|time| entry.received.is_some_and(|received| received >= time)))
            .map(|(&uid, _)| uid).collect();
        (!uids.is_empty()).then_some(Arrival { validity: inbox.validity, uids })

    }
}

pub fn run(sh: &Arc<Shared>, account: &Account, watch: &Watch) {
    let st = store::of(sh, account);
    let mut arrivals = Arrivals::new(&st.lock().inbox, now() / 1000);
    tell_status(sh, watch, &st, "connecting", offline(sh));
    let mut failures = 0u32;
    while !watch.stopped() {
        // Letters that would not come down (the server said no): not asked again this time.
        let mut skip: HashSet<(Folder, u32)> = HashSet::new();
        let result = (|| -> Result<(), Fail> {
            let mut conn = session(&account.server, &password_of(sh, account)?, CONNECT)?;
            *watch.socket.lock().unwrap() = conn.socket.try_clone().ok();
            *watch.via.lock().unwrap() = conn.proxy.as_ref().map(|p| p.at());
            failures = 0;
            let mut sent_at: Option<Instant> = None;
            let mut flags_at: Option<Instant> = None;
            let mut pushed = false;
            loop {
                if watch.stopped() {
                    return Ok(());
                }
                let kicked = watch.kick.swap(false, Ordering::SeqCst);
                // Surface newly arrived headers before walking existing flags,
                // Sent, or offline bodies on accounts with large mailboxes.
                if flags_at.is_some() && look_new(sh, &mut conn, &st)? {
                    tell(sh, account, watch, &st, &mut conn, &mut arrivals)?;
                }
                if pushed || kicked || flags_at.is_none_or(|at| at.elapsed() >= FLAGS_EVERY) {
                    sync_folder(sh, &mut conn, &st, Folder::Inbox, Mailbox::Inbox)?;
                    flags_at = Some(Instant::now());
                    let gone = st.prune(offline(sh), now());
                    if gone > 0 {
                        sh.log(&format!("mail {}: {gone} letters no longer kept offline", account.id));
                    }
                    tell(sh, account, watch, &st, &mut conn, &mut arrivals)?;
                }
                pushed = false;
                let check_sent = kicked || sent_at.is_none_or(|t| t.elapsed() >= SENT_EVERY);
                if check_sent {
                    sync_sent(sh, &mut conn, &st)?;
                    sent_at = Some(Instant::now());
                }
                // Recheck the inbox between batches of offline bodies.
                let fetched = download(sh, &mut conn, &st, watch, &mut skip)?;
                st.save();
                if fetched > 0 {
                    tell(sh, account, watch, &st, &mut conn, &mut arrivals)?;
                }
                if watch.stopped() {
                    return Ok(());
                }
                if fetched > 0 || watch.kick.load(Ordering::SeqCst) {
                    continue;
                }
                if conn.has("IDLE") {
                    if check_sent { conn.inbox(false)?; }
                    pushed = conn.idle(POLL, &watch.kick)?;
                } else {
                    watch.rest(POLL);
                }
            }
        })();
        watch.socket.lock().unwrap().take();
        st.save();
        let Err(fail) = result else { break };
        if watch.stopped() {
            break;
        }
        failures += 1;
        sh.log(&format!("mail {}: {:?} ({} in a row)", account.id, fail, failures));
        watch.set(json!({ "state": "error", "error": fail.json() }));
        sh.push_settings();
        if failures >= 2 {
            show(sh, account, None);
        }
        // A password said no: not again soon, or the account may be locked.
        let wait = if matches!(fail, Fail::Login(_)) { 300 } else { [15, 30, 60, 120, 300][(failures as usize - 1).min(4)] };
        // A kick from before (a letter sent, Refresh pressed) is no reason
        // to try again at once: cleared, so the wait is waited; one during
        // it (Refresh pressed now) tries once more, then it waits again.
        watch.kick.store(false, Ordering::SeqCst);
        rest_or_new_way(account, watch, Duration::from_secs(wait));
    }
}

// The wait after a failure, ended early when the way to the server is not
// the one that failed: Windows' proxy turned on, off or changed meanwhile
// (Clash's "system proxy" switched), looked at every two seconds.
fn rest_or_new_way(account: &Account, watch: &Watch, wait: Duration) {
    let host = &account.server.host;
    let tried = proxy::route(&account.server.via, host);
    let until = Instant::now() + wait;
    while !watch.stopped() && !watch.kick.load(Ordering::SeqCst) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || proxy::route(&account.server.via, host) != tried {
            return;
        }
        watch.rest(left.min(Duration::from_secs(2)));
    }
}

// How much is kept whole ahead (the setting mailOffline), and now (ms).
fn offline(sh: &Shared) -> Offline {
    Offline::of(&sh.setting("mailOffline"))
}

fn now() -> i64 {
    now_ms() as i64
}

// Publish arrivals before calculating offline progress for the settings page.
fn tell(sh: &Shared, account: &Account, watch: &Watch, st: &Store, conn: &mut Session, arrivals: &mut Arrivals) -> Result<(), Fail> {
    let (arrival, version) = {
        let state = st.lock();
        (arrivals.take(&state.inbox), state.inbox.version())
    };
    let inspect = arrival.as_ref().filter(|_| sh.setting("widgetNudge") != false).map(|event| {
        let state = st.lock();
        event.uids.iter().copied().filter(|uid| state.inbox.letters.get(uid)
            .is_some_and(|entry| !entry.body && entry.verification_code.is_none()))
            .collect::<Vec<_>>()
    }).unwrap_or_default();
    show(sh, account, arrival);
    let offline = offline(sh);
    if !inspect.is_empty() && !watch.stopped() && conn.folder(Mailbox::Inbox, false)?.validity == version.validity {
        let until = Instant::now() + BODIES_FOR;
        for uid in inspect {
            if watch.stopped() || watch.kick.load(Ordering::Acquire) || Instant::now() >= until { break; }
            match conn.letter(uid) {
                Ok(Some((raw, _))) => {
                    let keep = st.lock().inbox.letters.get(&uid).is_some_and(|entry| offline.wants(entry, now()));
                    if keep { st.keep_body(Folder::Inbox, &version, uid, &raw, false); }
                    else { st.keep_metadata(Folder::Inbox, &version, uid, &raw); }
                }
                Ok(None) | Err(Fail::Refused(_)) => {}
                Err(fail) => return Err(fail),
            }
        }
        st.save();
    }
    tell_status(sh, watch, st, "ok", offline);
    Ok(())
}

fn tell_status(sh: &Shared, watch: &Watch, st: &Store, state: &str, offline: Offline) {
    let (unread, (have, total, bytes)) = {
        let s = st.lock();
        (s.inbox.letters.values().filter(|e| !e.seen).count(), s.offline(offline, now()))
    };
    let via = watch.via.lock().unwrap().clone();
    watch.set(json!({ "state": state, "unread": unread, "offline": { "have": have, "total": total, "bytes": bytes }, "via": via }));
    sh.push_settings();
}

// A folder made as the server has it (see the top).
fn sync_folder(sh: &Shared, conn: &mut Session, st: &Store, folder: Folder, mailbox: Mailbox<'static>) -> Result<(), Fail> {
    let name = imap::name_of(&mailbox);
    let opened = conn.folder(mailbox, false)?;
    sync_open_folder(sh, conn, st, folder, &name, opened)
}

fn sync_open_folder(sh: &Shared, conn: &mut Session, st: &Store, folder: Folder, name: &str, opened: imap::Opened) -> Result<(), Fail> {
    let Some(version) = st.prepare_folder(folder, name, opened.validity) else { return Ok(()) };
    let flags = if opened.exists == 0 { Vec::new() } else { conn.flags_all()? };
    let new = st.take_flags(folder, &version, &flags);
    heads(sh, conn, st, folder, &version, &new)?;
    let mut s = st.lock();
    let index = if folder == Folder::Inbox { 0 } else { 1 };
    if s.matches(folder, &version) && !s.synced[index] {
        s.synced[index] = true;
        store::bump();
    }
    Ok(())
}

// Letters not kept yet, by their header fields, a hundred at a time.
fn heads(sh: &Shared, conn: &mut Session, st: &Store, folder: Folder, version: &MailboxVersion, uids: &[u32]) -> Result<(), Fail> {
    for chunk in uids.chunks(HEADS_AT_ONCE) {
        let set = chunk.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let entries: Vec<_> = conn.heads(&set, true, &FIELDS)?.into_iter()
            .map(|h| Entry::from_head(h.uid, (h.seen, h.flagged, h.answered), h.size, h.received, &h.header)).collect();
        {
            let mut s = st.lock();
            if !s.matches(folder, version) {
                break;
            }
            for entry in entries {
                s.add(folder, entry);
            }
        }
        sh.push_settings();
    }
    Ok(())
}

// The Sent folder, found (SPECIAL-USE, else by its name) and made as the
// server has it; none, and none is kept.
fn sync_sent(sh: &Shared, conn: &mut Session, st: &Store) -> Result<(), Fail> {
    match conn.sent_box()? {
        Some(mailbox) => sync_folder(sh, conn, st, Folder::Sent, mailbox),
        None => {
            if let Some(version) = st.prepare_folder(Folder::Sent, "", 0) {
                let mut s = st.lock();
                if s.matches(Folder::Sent, &version) {
                    s.synced[1] = true;
                }
            }
            Ok(())
        }
    }
}

// Letters kept whole, newest first, for a while (or until stopped or kicked).
fn download(sh: &Shared, conn: &mut Session, st: &Store, watch: &Watch, skip: &mut HashSet<(Folder, u32)>) -> Result<usize, Fail> {
    let offline = offline(sh);
    let (todo, inbox, sent) = {
        let s = st.lock();
        (s.missing(offline, now()), s.inbox.version(), s.sent.version())
    };
    let started = Instant::now();
    let mut open: Option<Folder> = None;
    let mut done = 0;
    for (folder, uid) in todo {
        if skip.contains(&(folder, uid)) {
            continue;
        }
        if watch.stopped() || watch.kick.load(Ordering::SeqCst) || started.elapsed() > BODIES_FOR {
            break;
        }
        let version = if folder == Folder::Inbox { &inbox } else { &sent };
        if open != Some(folder) {
            let Some(mailbox) = imap::mailbox(&version.name) else { break };
            if conn.folder(mailbox, false)?.validity != version.validity {
                break;
            }
            open = Some(folder);
        }
        match conn.letter(uid) {
            Ok(Some((raw, _))) => st.keep_body(folder, version, uid, &raw, false),
            Ok(None) | Err(Fail::Refused(_)) => {
                skip.insert((folder, uid));
            }
            Err(fail) => return Err(fail),
        }
        done += 1;
    }
    Ok(done)
}

// New mail in the inbox since the newest kept (UID SEARCH UID n:*), by its
// header fields; whether there was any.
fn look_new(sh: &Shared, conn: &mut Session, st: &Store) -> Result<bool, Fail> {
    let opened = conn.folder(Mailbox::Inbox, false)?;
    let (version, newest) = {
        let s = st.lock();
        (s.inbox.version(), s.inbox.letters.keys().next_back().copied().unwrap_or(0))
    };
    if opened.validity != version.validity {
        sync_open_folder(sh, conn, st, Folder::Inbox, "INBOX", opened)?;
        return Ok(true);
    }
    let mut new = conn.newer(newest)?;
    new.sort_unstable_by(|a, b| b.cmp(a));
    heads(sh, conn, st, Folder::Inbox, &version, &new)?;
    Ok(!new.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(inbox: &mut store::Kept, uid: u32, received: i64, seen: bool) {
        inbox.letters.insert(uid, Arc::new(Entry { uid, received: Some(received), seen, ..Entry::default() }));
    }

    #[test]
    fn arrival_notifications_only_include_new_unread_and_do_not_replay_cached_mail() {
        let mut inbox = store::Kept::default();
        inbox.validity = 7;
        add(&mut inbox, 40, 100, false);
        let mut arrivals = Arrivals::new(&inbox, 101);
        add(&mut inbox, 41, 99, false);
        add(&mut inbox, 42, 101, true);
        assert!(arrivals.take(&inbox).is_none());
        assert!(arrivals.take(&inbox).is_none());

        add(&mut inbox, 43, 102, true);
        add(&mut inbox, 44, 103, false);
        let notice = arrivals.take(&inbox).unwrap();
        assert_eq!((notice.validity, notice.uids), (7, vec![44]));
        inbox.letters.remove(&44);
        assert!(arrivals.take(&inbox).is_none());
        Arc::make_mut(inbox.letters.get_mut(&43).unwrap()).seen = false;
        assert!(arrivals.take(&inbox).is_none());
    }

    #[test]
    fn a_renumbered_mailbox_starts_a_fresh_baseline_without_replaying_messages() {
        let mut inbox = store::Kept::default();
        inbox.validity = 3;
        add(&mut inbox, 40, 100, false);
        let mut arrivals = Arrivals::new(&inbox, 120);
        assert!(arrivals.take(&inbox).is_none());
        inbox.validity = 4;
        inbox.letters.clear();
        add(&mut inbox, 1, 100, false);
        assert!(arrivals.take(&inbox).is_none());
        add(&mut inbox, 2, 121, false);
        assert_eq!(arrivals.take(&inbox).unwrap().uids, vec![2]);
    }
}
