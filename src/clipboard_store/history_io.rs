use super::{decode_dib_to_png, make_image_signature, ClipboardFileModel, ClipboardItem};
use skia_safe::{Data, Image};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

enum Work {
    Save,
    Image { bytes: Vec<u8>, dib: bool, at: u64, ignore: Option<String>, reply: mpsc::Sender<Option<PreparedImage>> },
    Stop,
}

pub(super) struct HistoryIo {
    tx: mpsc::Sender<Work>,
    latest: Arc<Mutex<Option<ClipboardFileModel>>>,
    errors: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<()>>,
}

impl HistoryIo {
    pub(super) fn start(path: PathBuf, images: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let (failed, errors) = mpsc::channel();
        let latest = Arc::new(Mutex::new(None));
        let pending = Arc::clone(&latest);
        let thread = thread::Builder::new().name("clipboard-history".into()).spawn(move || {
            while let Ok(work) = rx.recv() {
                match work {
                    Work::Save => {
                        let model = pending.lock().unwrap().take();
                        if let Some(model) = model {
                            if save_history(&path, &model).is_err() { let _ = failed.send(()); }
                        }
                    }
                    Work::Image { bytes, dib, at, ignore, reply } => {
                        let _ = reply.send(PreparedImage::prepare(&images, bytes, dib, at, ignore));
                    }
                    Work::Stop => break,
                }
            }
        }).expect("clipboard history worker");
        Self { tx, latest, errors, thread: Some(thread) }
    }

    // Coalesce pending snapshots. An older write cannot finish after a clear.
    pub(super) fn save(&self, model: ClipboardFileModel) {
        if self.latest.lock().unwrap().replace(model).is_none() {
            let _ = self.tx.send(Work::Save);
        }
    }

    pub(super) fn write_failed(&self) -> bool { self.errors.try_recv().is_ok() }

    pub(super) fn image(&self, bytes: Vec<u8>, dib: bool, at: u64, ignore: Option<String>)
        -> mpsc::Receiver<Option<PreparedImage>>
    {
        let (reply, result) = mpsc::channel();
        let _ = self.tx.send(Work::Image { bytes, dib, at, ignore, reply });
        result
    }
}

impl Drop for HistoryIo {
    fn drop(&mut self) {
        let _ = self.tx.send(Work::Stop);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

fn save_history(path: &Path, model: &ClipboardFileModel) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec(model)?)?;
    fs::rename(temp, path)
}

// Only publish an image after the UI has accepted it. Dropping the receiver
// on clear discards the staged file, including a conversion still in flight.
pub(super) struct PreparedImage {
    temp: PathBuf,
    item: ClipboardItem,
    pub(super) ignored: bool,
}

impl PreparedImage {
    fn prepare(dir: &Path, bytes: Vec<u8>, dib: bool, at: u64, ignore: Option<String>) -> Option<Self> {
        let (png, width, height) = if dib {
            decode_dib_to_png(&bytes)?
        } else {
            let img = Image::from_encoded(Data::new_copy(&bytes))?;
            (bytes, img.width().max(1) as u32, img.height().max(1) as u32)
        };
        let id = make_image_signature(&png);
        let ignored = ignore.as_ref() == Some(&id);
        let temp = dir.join(format!("{id}-{at}.tmp"));
        let item = ClipboardItem {
            image_path: dir.join(format!("{id}.png")).to_string_lossy().into_owned(),
            id, kind: "image".into(), text: format!("图片 · {width} × {height}"), files: Vec::new(),
            image_width: width, image_height: height, bytes: png.len(), created_at: at, last_copied_at: at,
        };
        let prepared = Self { temp, item, ignored };
        if !ignored {
            fs::create_dir_all(dir).ok()?;
            fs::write(&prepared.temp, png).ok()?;
        }
        Some(prepared)
    }

    pub(super) fn publish(self) -> Option<ClipboardItem> {
        fs::rename(&self.temp, &self.item.image_path).ok()?;
        Some(self.item.clone())
    }
}

impl Drop for PreparedImage {
    fn drop(&mut self) {
        if !self.ignored { let _ = fs::remove_file(&self.temp); }
    }
}
