//! Independent background readers. No browser DB or accessibility work runs on the paint thread.
mod shell;
mod shell_state;

use crate::{config::AppConfig, download_store::DownloadStore};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap, io::{BufRead, BufReader}, os::windows::process::CommandExt,
    path::Path, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicU8, Ordering}},
    thread, time::Duration,
};

const STOP: u8 = 4;
const DOWNLOADS: u8 = 1;
const FILES: u8 = 2;

pub struct Monitor(Arc<AtomicU8>);

fn flags(cfg: &AppConfig) -> u8 {
    (if cfg.track_downloads { DOWNLOADS } else { 0 }) |
    (if cfg.track_file_operations { FILES } else { 0 })
}

impl Monitor {
    pub fn start(dir: &Path, cfg: &AppConfig, store: &DownloadStore) -> Self {
        let this = Self(Arc::new(AtomicU8::new(flags(cfg))));
        let run = this.0.clone();
        let copies = store.clone();
        let _ = thread::Builder::new().name("file-operations".into()).spawn(move || shell::monitor(run, copies));
        let run = this.0.clone();
        let downloads = store.clone();
        let dir = dir.to_path_buf();
        let _ = thread::Builder::new().name("download-activity".into())
            .spawn(move || watch_browser(&dir, run, downloads));
        this
    }
    pub fn configure(&self, cfg: &AppConfig) {
        self.0.store(flags(cfg), Ordering::Relaxed);
    }
}

impl Drop for Monitor {
    fn drop(&mut self) { self.0.store(STOP, Ordering::Relaxed); }
}

fn publish(store: &DownloadStore, rows: Vec<Value>, sources: &[&str]) {
    let mut grouped = BTreeMap::new();
    for row in rows {
        if let Some(&source) = sources.iter().find(|&&s| Some(s) == row["source"].as_str()) {
            grouped.entry(source).or_insert_with(Vec::new).push(row);
        }
    }
    for &source in sources {
        let _ = store.ingest(&json!({"source":source,"tasks":grouped.remove(source).unwrap_or_default()}), true);
    }
}

fn watch_browser(dir: &Path, run: Arc<AtomicU8>, store: DownloadStore) {
    const SOURCES: &[&str] = &["edge", "chrome", "browser", "firefox", "idm"];
    let python = dir.join("runtime/python.exe");
    let reader = dir.join("builtin-plugins/download-activity/transfer_reader.py");
    if !python.is_file() || !reader.is_file() { return; }
    while run.load(Ordering::Relaxed) != STOP {
        if run.load(Ordering::Relaxed) & DOWNLOADS == 0 {
            thread::sleep(Duration::from_millis(400));
            continue;
        }
        let child = Command::new(&python).current_dir(dir).creation_flags(0x08000000)
            .args(["-B","-u","-X","utf8"]).arg(&reader).arg(std::process::id().to_string())
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        if let Ok(mut child) = child {
            let stdout = child.stdout.take().unwrap();
            let reader_store = store.clone();
            let listener = thread::Builder::new().name("download-snapshots".into()).spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(rows) = serde_json::from_str::<Vec<Value>>(&line) {
                        publish(&reader_store, rows, SOURCES);
                    }
                }
            });
            while run.load(Ordering::Relaxed) & DOWNLOADS != 0 && matches!(child.try_wait(), Ok(None)) {
                thread::sleep(Duration::from_millis(250));
            }
            let _ = child.kill();
            let _ = child.wait();
            if let Ok(listener) = listener { let _ = listener.join(); }
            store.clear_reader(false);
        }
        if run.load(Ordering::Relaxed) & DOWNLOADS != 0 { thread::sleep(Duration::from_secs(5)); }
    }
}
