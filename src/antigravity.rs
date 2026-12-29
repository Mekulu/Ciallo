use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const DATABASE: &str = "conversation_summaries.db";

// Match the same exact names as the PreToolUse matcher in agent_install.
pub(crate) fn question_tool(name: &str) -> bool {
    matches!(name, "ask_question" | "ask" | "question")
}

pub(crate) fn question_hook(event: &Value) -> bool {
    event["hook_event_name"].as_str().or_else(|| event["hookEventName"].as_str()) == Some("PreToolUse")
        && event["toolCall"]["name"].as_str().or_else(|| event["tool_name"].as_str()).is_some_and(question_tool)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandStep {
    pub index: u64,
    pub at: u64,
    pub text: String,
}

impl CommandStep {
    pub fn from_response(row: &Value, at: u64) -> Option<Self> {
        let calls = row["tool_calls"].as_array()?;
        let text = calls.iter().find_map(|call| {
            crate::agent_progress::command_step(call["name"].as_str()?, &call["args"])
        })?;
        Some(Self { index: row["step_index"].as_u64()?, at, text })
    }
}

pub(crate) fn transcript_session(path: &Path) -> Option<&str> {
    path.ancestors().nth(3)?.file_name()?.to_str()
}

pub(crate) fn complete_hook_from_transcript(event: &mut Value) {
    let start = event["hook_event_name"] == "PreInvocation" && event["invocationNum"].as_u64().unwrap_or(0) == 0;
    let stop = event["hook_event_name"] == "Stop" && event["fullyIdle"] != false;
    if !start && !stop { return; }
    let Some(path) = event["transcriptPath"].as_str() else { return; };
    let Ok(mut file) = std::fs::File::open(path) else { return; };
    const TAIL_BYTES: u64 = 256 * 1024;
    let Ok(metadata) = file.metadata() else { return; };
    let offset = metadata.len().saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(offset)).is_err() { return; }
    let mut buffer = Vec::new();
    if file.take(TAIL_BYTES).read_to_end(&mut buffer).is_err() { return; }
    let lines = String::from_utf8_lossy(&buffer);
    let mut steps = lines.lines().rev().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    if start {
        if let Some(step) = steps.find(|step| step["type"] == "USER_INPUT") {
            if let Some(index) = step["step_index"].as_u64() {
                event["turn"] = Value::String(index.to_string());
            }
        }
    } else if event["last_assistant_message"].as_str().is_none_or(str::is_empty) {
        if let Some(reply) = steps.take_while(|step| step["type"] != "USER_INPUT")
            .filter(|step| step["type"] == "PLANNER_RESPONSE")
            .find_map(|step| step["content"].as_str().map(str::trim).filter(|reply| !reply.is_empty()).map(str::to_owned))
        {
            event["last_assistant_message"] = Value::String(reply);
        }
    }
}

#[link(name = "winsqlite3")]
extern "C" {
    fn sqlite3_open_v2(name: *const c_char, database: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_exec(
        database: *mut c_void, sql: *const c_char,
        callback: Option<unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>,
        state: *mut c_void, error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_close(database: *mut c_void) -> c_int;
}

pub(crate) fn workspace_path(value: &Value) -> Option<PathBuf> {
    value.as_array()?.iter().filter_map(Value::as_str).find_map(|path| {
        let path = path.trim();
        if path.starts_with("file:") {
            return url::Url::parse(path).ok()?.to_file_path().ok();
        }
        let path = PathBuf::from(path);
        path.is_absolute().then_some(path)
    })
}

pub(crate) fn opaque_project_id(folder: &str) -> bool {
    folder.len() >= 20 && folder.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

type DatabaseStamp = (Option<(SystemTime, u64)>, Option<(SystemTime, u64)>);

#[derive(Default)]
pub(crate) struct WorkspaceIndex {
    files: HashMap<PathBuf, (DatabaseStamp, HashMap<String, String>)>,
}

impl WorkspaceIndex {
    pub fn refresh(&mut self, root: &Path) {
        let path = root.join(DATABASE);
        if !path.is_file() {
            self.files.remove(root);
            return;
        }
        let fingerprint = |path: &Path| std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        let stamp = (fingerprint(&path), fingerprint(&root.join(format!("{DATABASE}-wal"))));
        if self.files.get(root).is_some_and(|(previous, _)| *previous == stamp) { return; }
        if let Some(workspaces) = read_workspaces(&path) {
            self.files.insert(root.to_owned(), (stamp, workspaces));
        }
    }

    pub fn names(&self) -> HashMap<String, String> {
        self.files.values().flat_map(|(_, names)| names.iter().map(|(id, name)| (id.clone(), name.clone()))).collect()
    }
}

fn read_workspaces(path: &Path) -> Option<HashMap<String, String>> {
    unsafe extern "C" fn add_row(
        state: *mut c_void, columns: c_int, row: *mut *mut c_char, _: *mut *mut c_char,
    ) -> c_int {
        if columns != 2 || row.is_null() { return 0; }
        let values = unsafe { std::slice::from_raw_parts(row, 2) };
        let read = |i: usize| (!values[i].is_null()).then(|| unsafe { CStr::from_ptr(values[i]) })
            .and_then(|s| s.to_str().ok());
        if let Some((id, name)) = read(0).zip(read(1)).and_then(|(id, uris)| {
            let paths: Value = serde_json::from_str(uris).ok()?;
            let workspace = workspace_path(&paths)?;
            let name = workspace.file_name()?.to_str()?.to_owned();
            (!opaque_project_id(&name)).then_some((id.to_owned(), name))
        }) {
            let workspaces = unsafe { &mut *state.cast::<HashMap<String, String>>() };
            workspaces.insert(id, name);
        }
        0
    }

    let filename = CString::new(path.to_str()?).ok()?;
    let mut database = std::ptr::null_mut();
    let mut names = HashMap::new();
    // SQLITE_OPEN_READONLY. The summary query reads no conversation bodies.
    let opened = unsafe { sqlite3_open_v2(filename.as_ptr(), &mut database, 1, std::ptr::null()) };
    if database.is_null() { return None; }
    let success = opened == 0 && unsafe {
        sqlite3_exec(database, c"SELECT conversation_id, workspace_uris FROM conversation_summaries WHERE workspace_uris NOT IN ('', '[]', 'null')".as_ptr(),
            Some(add_row), (&mut names as *mut HashMap<String, String>).cast(), std::ptr::null_mut()) == 0
    };
    unsafe { sqlite3_close(database); }
    success.then_some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_windows_workspace_name_from_both_hook_and_summary_formats() {
        let hook = serde_json::json!([r"C:\Projects\Wakuwaku Native"]);
        let uri = serde_json::json!(["file:///C:/Projects/Wakuwaku%20Native"]);
        for value in [hook, uri] {
            assert_eq!(workspace_path(&value).unwrap().file_name().unwrap(), "Wakuwaku Native");
        }
        assert!(opaque_project_id("5064aa2e-9501-44ba-920a-50cdb3287314"));
        assert!(!opaque_project_id("Wakuwaku Native"));
    }
}
