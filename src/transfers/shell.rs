//! Observe only Explorer's own transfer windows. No mouse/keyboard hooks or file mutations.
use super::{shell_state::Reading, *};
use std::{cell::RefCell, collections::HashMap, sync::mpsc, time::Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::{Foundation::HWND, System::Com::*, UI::{Accessibility::*, WindowsAndMessaging::*}};

// design-allow: implicit WinEvent callbacks deliver on the registering thread and have no context pointer.
thread_local! {
    static CHANGES: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
}

fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn is_operation(hwnd: HWND) -> bool {
    let mut name = [0u16; 48];
    let n = unsafe { GetClassNameW(hwnd, &mut name) }.max(0) as usize;
    name[..n].iter().copied().eq("OperationStatusWindow".encode_utf16())
}

// Explorer sometimes reaches 100% and closes between polls. Read the final title on change.
unsafe extern "system" fn changed(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.0.is_null() || !is_operation(hwnd) { return; }
    let text = title(hwnd);
    if !text.is_empty() {
        CHANGES.with(|pending| { pending.borrow_mut().insert(hwnd.0 as usize, text); });
    }
}

// Walk only the shell dialog, never file manager contents or unrelated application windows.
unsafe fn labels(uia: &IUIAutomation, hwnd: HWND) -> Option<Vec<String>> {
    let window = uia.ElementFromHandle(hwnd).ok()?;
    let nodes = window.FindAll(TreeScope_Descendants, &uia.CreateTrueCondition().ok()?).ok()?;
    let mut rows = Vec::new();
    for i in 0..nodes.Length().ok()?.min(90) {
        let Ok(node) = nodes.GetElement(i) else { continue };
        let kind = node.CurrentControlType().ok();
        if kind == Some(UIA_ButtonControlTypeId) { continue; }
        if let Ok(text) = node.CurrentName() {
            if !text.is_empty() { rows.push(text.to_string()); }
        }
        if kind == Some(UIA_ProgressBarControlTypeId) {
            if let Ok(range) = node.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
                if let (Ok(v), Ok(max)) = (range.CurrentValue(), range.CurrentMaximum()) {
                    if max > 0.0 && v >= 0.0 && v <= max { rows.push(format!("{}%", (100.0 * v / max).floor())); }
                }
            }
        }
    }
    Some(rows)
}

struct Session {
    id: String,
    last: Reading,
    last_visible: Instant,
    sampled: Option<Instant>,
    fields: Vec<String>,
    last_title: String,
}

impl Session {
    fn sample(&mut self, text: String) {
        if !text.is_empty() { self.last_title = text; }
        let fields: Vec<_> = self.fields.iter().map(String::as_str).collect();
        let mut row = Reading::parse(&self.last_title, &fields);
        if row.source == "files" { row.source = self.last.source; }
        if row.name.is_empty() { row.name.clone_from(&self.last.name); }
        if row.pct.is_none() { row.pct = self.last.pct; }
        row.cancelled |= self.last.cancelled;
        self.last = row;
    }

    fn row(&self, closed: bool) -> Value {
        let r = &self.last;
        let state = if r.cancelled { "cancelled" } else if r.error { "error" }
            else if closed && r.confirmed() { "complete" }
            else if closed && r.paused { "cancelled" } else if closed { "stopped" }
            else if r.paused { "paused" } else { "running" };
        let name = if r.name.is_empty() { "资源管理器" } else { &r.name };
        json!({"source":r.source, "id":self.id, "startedAt":self.id, "name":name, "state":state,
               "received":r.pct.unwrap_or(0), "total":if r.pct.is_some() {100} else {0}, "detail":r.detail})
    }
}

// UI Automation calls can block during Explorer shutdown. Keep the event loop independent
// and discard any result whose window handle has been recycled since it was requested.
fn read_fields(requests: mpsc::Receiver<(usize, String)>, replies: mpsc::Sender<(usize, String, Vec<String>)>) {
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() { return; }
        let mut client: Option<IUIAutomation2> = None;
        for (h, id) in requests {
            let hwnd = HWND(h as _);
            if !is_operation(hwnd) { continue; }
            if client.is_none() {
                client = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok();
                if let Some(uia) = &client {
                    let _ = uia.SetConnectionTimeout(800);
                    let _ = uia.SetTransactionTimeout(800);
                }
            }
            if let Some(fields) = client.as_ref().and_then(|uia| labels(uia, hwnd)) {
                if replies.send((h, id, fields)).is_err() { break; }
            }
        }
        drop(client);
        CoUninitialize();
    }
}

// Explorer can keep a hidden OperationStatusWindow alive after the work ends.
// Allow a brief hide during a view change. A visible or minimized transfer may
// legitimately stay at exactly the same percentage for an arbitrary time.
fn dialog_live(visible: bool, minimized: bool, hidden_for: Option<Duration>) -> bool {
    visible || minimized || hidden_for.is_some_and(|age| age < Duration::from_secs(1))
}

pub(super) fn monitor(run: Arc<AtomicU8>, store: DownloadStore) {
    let (request, pending) = mpsc::sync_channel(4);
    let (reply, results) = mpsc::channel();
    let _ = thread::Builder::new().name("explorer-details".into()).spawn(move || read_fields(pending, reply));
    while run.load(Ordering::Relaxed) != STOP {
        if run.load(Ordering::Relaxed) & FILES == 0 {
            thread::sleep(Duration::from_millis(350));
            continue;
        }
        let hook = unsafe { SetWinEventHook(EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE, None,
            Some(changed), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        let mut sessions: HashMap<usize, Session> = HashMap::new();
        let mut sent = Vec::new();
        let mut last = Instant::now();
        while run.load(Ordering::Relaxed) & FILES != 0 {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = DispatchMessageW(&msg);
                }
            }
            let mut changed = CHANGES.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
            let now = Instant::now();
            let mut live = HashMap::new();
            let mut after = None;
            for _ in 0..32 {
                let Ok(hwnd) = (unsafe { FindWindowExW(None, after, w!("OperationStatusWindow"), PCWSTR::null()) }) else { break };
                after = Some(hwnd);
                let h = hwnd.0 as usize;
                let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
                let minimized = unsafe { IsIconic(hwnd) }.as_bool();
                let hidden_for = sessions.get(&h).map(|s| now.duration_since(s.last_visible));
                if dialog_live(visible, minimized, hidden_for) {
                    let text = if visible || minimized {
                        if let Some(session) = sessions.get_mut(&h) { session.last_visible = now; }
                        title(hwnd)
                    } else {
                        changed.remove(&h).unwrap_or_else(|| title(hwnd))
                    };
                    live.insert(h, text);
                }
            }
            let mut rows = Vec::new();
            for (h, id, fields) in results.try_iter() {
                if let Some(s) = sessions.get_mut(&h).filter(|s| s.id == id) {
                    s.fields = fields;
                    s.sample(String::new());
                }
            }
            for (h, text) in changed {
                if live.contains_key(&h) { continue; }
                if let Some(s) = sessions.get_mut(&h) {
                    s.sample(text);
                } else {
                    let reading = Reading::parse(&text, &[]);
                    if reading.confirmed() {
                        rows.push(Session { id:format!("{h}-{}", crate::todo::now_ms()), last:reading,
                            last_visible:now, sampled:None, fields:Vec::new(), last_title:text }.row(true));
                    }
                }
            }
            sessions.retain(|h, s| {
                if live.contains_key(h) { return true; }
                rows.push(s.row(true));
                false
            });
            for (h, text) in live {
                let session = sessions.entry(h).or_insert_with(|| Session {
                    id:format!("{h}-{}", crate::todo::now_ms()), last:Reading { source:"files", ..Reading::default() },
                    last_visible:now, sampled:None, fields:Vec::new(), last_title:String::new(),
                });
                if session.sampled.is_none_or(|t| t.elapsed() >= Duration::from_millis(550))
                    && request.try_send((h, session.id.clone())).is_ok() {
                    session.sampled = Some(Instant::now());
                }
                session.sample(text);
                rows.push(session.row(false));
            }
            rows.sort_by(|a,b| a["id"].as_str().cmp(&b["id"].as_str()));
            if rows != sent || (!rows.is_empty() && last.elapsed().as_secs() >= 3) {
                publish(&store, rows.clone(), &["copy", "move", "delete", "files"]);
                sent = rows;
                last = Instant::now();
            }
            let timeout = if sessions.is_empty() { 340 } else { 100 };
            unsafe { MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE); }
        }
        if !hook.0.is_null() { unsafe { let _ = UnhookWinEvent(hook); } }
        CHANGES.with(|pending| pending.borrow_mut().clear());
        store.clear_reader(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};

    unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(hwnd, message, w, l)
    }

    #[test]
    fn hidden_explorer_dialog_retires_without_claiming_unconfirmed_success() {
        assert!(!dialog_live(false, false, None));
        assert!(dialog_live(false, false, Some(Duration::from_millis(200))));
        assert!(dialog_live(false, true, Some(Duration::from_secs(60))));
        assert!(dialog_live(true, false, Some(Duration::from_secs(60))));
        for (source, percent) in [("copy", 93), ("move", 97)] {
            let session = Session {
                id: source.into(), last: Reading { source, pct: Some(percent), ..Default::default() },
                last_visible: Instant::now(), sampled: None, fields: Vec::new(), last_title: String::new(),
            };
            let store = DownloadStore::new();
            publish(&store, vec![session.row(false)], &[source]);
            assert!(store.snapshot().tasks[0].active());
            let live = dialog_live(false, false, Some(Duration::from_secs(2)));
            publish(&store, vec![session.row(!live)], &[source]);
            assert!(!store.snapshot().tasks[0].active());
            assert_eq!(store.take_events().pop_front().unwrap().state, "stopped");
        }
    }

    #[test]
    fn win32_dialog_title_drives_progress_pause_and_terminal_state() {
        // Exercise the Windows API without showing a dialog or modifying any files.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = w!("OperationStatusWindow");
            let wc = WNDCLASSW { hInstance:instance, lpszClassName:class,
                lpfnWndProc:Some(window_proc), ..Default::default() };
            assert_ne!(RegisterClassW(&wc), 0);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("已完成 17%"), WS_POPUP,
                0,0,2,2,None,None,Some(instance),None).unwrap();
            assert!(is_operation(hwnd));
            for (src, description) in [("copy","正在复制 3 个项目"),("move","正在移动 3 个项目"),("delete","正在删除 3 个项目")] {
                let mut s = Session {id:src.into(), last:Reading::default(), last_visible:Instant::now(), sampled:None,
                    fields:vec![description.into(), "名称: 旅行照片".into()], last_title:String::new()};
                for (caption, phase, value) in [(w!("已完成 17%"),"running",17),
                    (w!("已暂停 44%"),"paused",44),(w!("已完成 98%"),"running",98)] {
                    SetWindowTextW(hwnd, caption).unwrap();
                    s.sample(title(hwnd));
                    let row = s.row(false);
                    assert_eq!(row["source"], src);
                    assert_eq!(row["state"], phase);
                    assert_eq!(row["received"], value);
                    assert_eq!(s.row(true)["state"], if phase == "paused" { "cancelled" } else { "stopped" });
                }
                SetWindowTextW(hwnd, w!("已完成 100%")).unwrap();
                s.sample(title(hwnd));
                assert_eq!(s.row(true)["state"], "complete");
                SetWindowTextW(hwnd, w!("正在取消")).unwrap();
                s.sample(title(hwnd));
                assert_eq!(s.row(true)["state"], "cancelled");
            }
            DestroyWindow(hwnd).unwrap();
            UnregisterClassW(class, Some(instance)).unwrap();
        }
    }

    #[test]
    #[ignore = "Manual Windows integration test, only in conjunction with tests/explorer_transfer_smoke.py"]
    fn observe_shell_fixture() {
        let store = DownloadStore::new();
        let running = Arc::new(AtomicU8::new(FILES));
        let control = running.clone();
        let tracker = store.clone();
        let worker = thread::spawn(move || monitor(control, tracker));
        let stop = Instant::now() + Duration::from_secs(360);
        let mut seen = Vec::new();
        println!("tracking-ready");
        while Instant::now() < stop && !Path::new("fixture-done").exists() {
            for row in store.snapshot().tasks {
                let point = (row.source, row.state, row.received, row.total);
                if !seen.contains(&point) {
                    println!("shell-observation {point:?}");
                    seen.push(point);
                }
            }
            thread::sleep(Duration::from_millis(40));
        }
        running.store(STOP, Ordering::Relaxed);
        worker.join().unwrap();
        assert!(seen.iter().any(|(op, state, n, total)|
            op == "copy" && state == "running" && *n > 0 && *n < *total));
        assert!(seen.iter().any(|(op, state, _, _)| op == "copy" && state == "complete"));
        for action in ["move", "delete"] {
            if seen.iter().any(|(op, state, n, _)| op == action && state == "running" && *n > 0) {
                assert!(seen.iter().any(|(op, state, _, _)| op == action &&
                    matches!(state.as_str(), "complete" | "stopped")), "{action} missing final event");
            }
        }
    }
}
