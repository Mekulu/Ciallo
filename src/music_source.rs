use crate::music_controls::{background, is_kazumi_app, playback_samples, Player};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct MusicPrefs {
    pub enabled: [bool; 2],
    pub offset: [i32; 2],
    pub translation: [bool; 2],
    pub show_title: bool,
    pub pause_hide_ms: Option<u64>,
}

impl MusicPrefs {
    pub fn from_config(config: &crate::config::ConfigStore) -> Self {
        let ids = ["netease-lyrics", "local-lyrics"];
        let entries = ids.map(|id| config.cfg.plugins.get(id));
        Self {
            show_title: entries[1].and_then(|e| e.show_title).unwrap_or(false),
            pause_hide_ms: entries[1].and_then(|e| e.pause_hide_ms),
            enabled: ids.map(|id| config.plugin_on(id)),
            offset: entries.map(|entry| entry.and_then(|e| e.offset).unwrap_or(0).clamp(-5000, 5000)),
            translation: entries.map(|entry| entry.and_then(|e| e.translation).unwrap_or(true)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LyricWord {
    pub at: f64,
    pub end: f64,
    pub text: String,
}

impl LyricWord {
    pub fn progress_at(&self, position: f64) -> f32 {
        if self.end == self.at {
            return if position >= self.at { 1.0 } else { 0.0 };
        }
        ((position - self.at) / (self.end - self.at).max(1.0)).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub at: f64,
    pub end: Option<f64>,
    pub text: String,
    pub words: Vec<LyricWord>,
    pub translation: String,
}

#[derive(Debug, Clone, Default)]
pub struct LyricContext {
    pub lines: Arc<Vec<Line>>,
    pub current_index: Option<usize>,
    pub next_index: usize,
    pub show_translation: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MusicState {
    pub active: bool,
    pub playing: bool,
    pub compact_hidden: bool,
    pub lyric_status: &'static str,
    pub player: Player,
    pub title: String,
    pub artist: String,
    pub position_ms: f64,
    pub duration_ms: f64,
    pub current_lyric: String,
    pub next_lyric: String,
    pub translation: String,
    pub cue_start: f64,
    pub cue_end: Option<f64>,
    pub lyric_offset: f64,
    pub words: Vec<LyricWord>,
    pub active_line_index: Option<usize>,
    pub next_line_at: Option<f64>,
    pub lyric_context: LyricContext,
    rate: f64,
    sampled_at: u64,
}

impl MusicState {
    pub fn compact_available(&self) -> bool { self.active && !self.compact_hidden }

    pub fn compact_text(&self) -> &str {
        if !self.current_lyric.trim().is_empty() { &self.current_lyric }
        else if self.player == Player::Local && !self.title.is_empty() { &self.title }
        else if self.lyric_status.is_empty() { "暂无同步歌词" }
        else { self.lyric_status }
    }

    pub fn lyric_position(&self) -> f64 { self.position_ms + self.lyric_offset }

    pub fn word_progress(&self, word: &LyricWord) -> f32 {
        word.progress_at(self.lyric_position())
    }

    pub fn marquee_elapsed(&self) -> f64 { (self.lyric_position() - self.cue_start).max(0.0) / self.rate.max(0.1) }

    pub fn marquee_budget(&self) -> Option<f64> {
        self.cue_end.map(|end| ((end - self.cue_start) / self.rate.max(0.1)).max(1.0))
    }
}

#[derive(Default)]
struct TrackLyrics {
    lines: Arc<Vec<Line>>,
    title: String,
    artist: String,
    duration: f64,
    timing_checked: bool,
    provider_id: Option<String>,
}

impl TrackLyrics {
    fn fill_metadata(&self, state: &mut MusicState) {
        if state.title == state.player.label() && !self.title.is_empty() {
            state.title.clone_from(&self.title);
        }
        if state.artist.is_empty() && !self.artist.is_empty() { state.artist.clone_from(&self.artist); }
        if state.duration_ms <= 0.0 { state.duration_ms = self.duration; }
    }

    fn absorb(&mut self, other: Self) {
        if !other.lines.is_empty() {
            let old_timing = self.lines.iter().filter(|line| !line.words.is_empty()).cloned().collect();
            let lines = attach_timing(Arc::unwrap_or_clone(other.lines), old_timing, &[]);
            if *self.lines != lines {
                self.lines = Arc::new(lines);
            }
        }
        self.timing_checked |= other.timing_checked;
        if other.provider_id.is_some() { self.provider_id = other.provider_id; }
        if !other.title.is_empty() { self.title = other.title; }
        if !other.artist.is_empty() { self.artist = other.artist; }
        if other.duration > 0.0 { self.duration = other.duration; }
    }
}

struct Playback {
    music: MusicState,
    key: String,
    local_track: Option<String>,
    song_id: Option<String>,
    paused_at: Option<u64>,
}

impl Playback {
    fn track_key(&self) -> String {
        format!("{}:{}", self.music.player.plugin(), self.local_track.as_deref().unwrap_or(&self.key))
    }
}

#[derive(Clone, Copy)]
struct PlaybackReport {
    at: u64,
    position_ms: f64,
    playing: bool,
    paused_at: Option<u64>,
}

#[derive(Clone, Copy)]
struct PlaybackChange {
    playing: bool,
    accepted_at: Option<u64>,
}

pub struct MusicReader {
    program_dir: PathBuf,
    native_dir: Option<PathBuf>,
    prefs: MusicPrefs,
    probe: Option<Receiver<Vec<(Player, Value)>>>,
    probe_at: Option<Instant>,
    samples: Vec<(Player, Value)>,
    readers: [Option<Child>; 3],
    retry_reader: [Option<Instant>; 3],
    track: String,
    lyrics: TrackLyrics,
    request: Option<Receiver<TrackLyrics>>,
    retry_lyrics: Option<Instant>,
    last_tick: Instant,
    paused_at: Option<u64>,
    playback_report: Option<PlaybackReport>,
    playback_change: Option<PlaybackChange>,
    resume_adjustment: Option<f64>,
}

impl MusicReader {
    pub fn new(program_dir: PathBuf, native_dir: Option<PathBuf>) -> Self {
        Self { program_dir, native_dir, prefs: Default::default(), probe: None, probe_at: None, samples: Vec::new(),
            readers: Default::default(), retry_reader: [None; 3], track: String::new(),
            lyrics: Default::default(), request: None, retry_lyrics: None, last_tick: Instant::now(), paused_at: None,
            playback_report: None, playback_change: None, resume_adjustment: None }
    }

    pub fn configure(&mut self, prefs: MusicPrefs) -> bool {
        let changed = prefs != self.prefs;
        self.prefs = prefs;
        changed
    }

    pub fn toggle_playback(&mut self, state: &mut MusicState) {
        let playing = !state.playing;
        self.playback_change = Some(PlaybackChange { playing, accepted_at: None });
        self.resume_adjustment = None;
        self.last_tick = Instant::now();
        self.show_playing(state, playing, if playing { None } else { Some(now_ms()) });
    }

    pub fn playback_finished(&mut self, state: &mut MusicState, playing: bool, applied: bool) -> bool {
        let Some(change) = self.playback_change.as_mut().filter(|change| change.playing == playing)
        else { return false; };
        if applied {
            change.accepted_at = Some(now_ms());
            return false;
        }
        self.playback_change = None;
        let playing = self.playback_report.map_or(!playing, |report| report.playing);
        let paused_at = self.playback_report.and_then(|report| report.paused_at);
        self.last_tick = Instant::now();
        self.show_playing(state, playing, paused_at);
        true
    }

    pub fn explicit_seek(&mut self) {
        self.resume_adjustment = None;
    }

    fn show_playing(&mut self, state: &mut MusicState, playing: bool, paused_at: Option<u64>) {
        let now = now_ms();
        state.playing = playing;
        self.paused_at = if playing { None } else { paused_at.or(Some(now)) };
        self.update_visibility(state, now);
    }

    fn apply_report(&mut self, current: &MusicState, incoming: &mut Playback, now: u64, track_changed: bool) {
        let reported = PlaybackReport {
            at: incoming.music.sampled_at,
            position_ms: incoming.music.position_ms,
            playing: incoming.music.playing,
            paused_at: incoming.paused_at,
        };
        if track_changed {
            self.playback_change = None;
            self.resume_adjustment = None;
            self.paused_at = None;
            self.playback_report = Some(reported);
            return;
        }
        let previous = self.playback_report;
        if previous.is_some_and(|sample| sample.at > reported.at) {
            incoming.music.sampled_at = current.sampled_at;
            incoming.music.playing = current.playing;
            incoming.music.position_ms = current.position_ms;
            return;
        }
        self.playback_report = Some(reported);

        if let Some(change) = self.playback_change {
            let confirmed = change.accepted_at.is_some_and(|at| reported.at >= at && reported.playing == change.playing);
            let expired = change.accepted_at.is_some_and(|at| now.saturating_sub(at) >= 4000);
            if confirmed || expired {
                self.playback_change = None;
            }
            if confirmed && change.playing {
                self.resume_adjustment = Some(0.0);
            } else if !expired || confirmed {
                incoming.music.playing = change.playing;
                incoming.music.position_ms = current.position_ms;
                return;
            }
        }

        if self.resume_adjustment.is_some() {
            // Catch up to the real clock gradually. A real seek still changes positions immediately.
            let delta = reported.position_ms - current.position_ms;
            if reported.playing && delta.abs() <= 1200.0 {
                let max_adjustment = incoming.music.rate * 0.15;
                self.resume_adjustment = (delta.abs() > 12.0)
                    .then(|| (delta / 800.0).clamp(-max_adjustment, max_adjustment));
                incoming.music.position_ms = current.position_ms;
                return;
            }
            self.resume_adjustment = None;
        }
        if !reported.playing && !current.playing && previous.is_some_and(|last|
            !last.playing && (last.position_ms - reported.position_ms).abs() < 1.0)
        {
            incoming.music.position_ms = current.position_ms;
        }
    }

    pub fn poll(&mut self, root: Option<&Path>, state: &mut MusicState) {
        let now = now_ms();
        let mut playable = Vec::new();
        let mut stopped = None;
        for (i, player) in Player::ALL.into_iter().enumerate() {
            if !self.prefs.enabled[usize::from(player == Player::Local)] {
                self.stop(i);
                continue;
            }
            let mut resource = root.map(|path| path.join("builtin-plugins").join(player.plugin()));
            let mut playback = resource.as_ref().and_then(|path| read_payload(&path.join("playback.js")))
                .filter(|data| fresh(data, now));
            if playback.is_some() {
                self.stop(i);
            } else if let Some(native_dir) = self.native_dir.clone() {
                let output = native_dir.join("builtin-plugins").join(player.plugin());
                self.ensure_reader(i, root, &native_dir, &output);
                playback = read_payload(&output.join("playback.js")).filter(|data| fresh(data, now));
                resource = Some(output);
            }
            if let Some(data) = playback.as_ref().filter(|data| data["state"] != "ready") {
                if player == state.player { stopped = data["at"].as_u64(); }
            }
            if let Some(playback) = playback.as_ref().and_then(|data| decode(data, player, now)) {
                playable.push((resource, playback));
            }
        }

        if let Some(receiver) = &self.probe {
            match receiver.try_recv() {
                Ok(result) => { self.samples = result; self.probe = None; }
                Err(mpsc::TryRecvError::Disconnected) => { self.samples.clear(); self.probe = None; }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // The plugin snapshots carry track and lyric IDs. Use the Windows session
        // when a reader hasn't published the currently playing source yet.
        if !playable.iter().any(|(_, playback)| playback.music.playing) {
            for (player, sample) in &self.samples {
                if !self.prefs.enabled[usize::from(*player == Player::Local)] { continue; }
                if playable.iter().any(|(_, source)| source.music.player == *player) || (*player == state.player && stopped.is_some_and(|at| sample["at"].as_u64().unwrap_or(0) <= at)) {
                    continue;
                }
                if let Some(playback) = decode(sample, *player, now) { playable.push((None, playback)); }
            }
            if self.prefs.enabled.into_iter().any(|v| v) && self.probe.is_none()
                && self.probe_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(2))
            {
                let enabled = self.prefs.enabled;
                self.probe_at = Some(Instant::now());
                self.probe = Some(background(move || playback_samples(enabled)));
            }
        }
        let commanded = self.playback_change.and_then(|_| playable.iter().position(|(_, playback)|
            playback.music.player == state.player && playback.track_key() == self.track));
        let active = commanded
            .or_else(|| playable.iter().position(|(_, p)| p.music.playing && p.music.player == state.player))
            .or_else(|| playable.iter().position(|(_, p)| p.music.playing))
            .or_else(|| playable.iter().position(|(_, p)| p.music.player == state.player)).unwrap_or(0);
        let Some((dir, mut playback)) = playable.into_iter().nth(active) else {
            if state.active && stopped.is_none() && now.saturating_sub(state.sampled_at) <= 5000
                && self.prefs.enabled[usize::from(state.player == Player::Local)] {
                self.tick(state);
                return;
            }
            *state = MusicState::default();
            self.track.clear();
            self.lyrics = TrackLyrics::default();
            self.request = None;
            self.paused_at = None;
            self.playback_report = None;
            self.playback_change = None;
            self.resume_adjustment = None;
            return;
        };
        let player = playback.music.player;
        let track = playback.track_key();
        let track_changed = self.track != track;
        if track_changed {
            self.track = track;
            self.lyrics = TrackLyrics::default();
            self.request = None;
            self.retry_lyrics = None;
        }
        self.advance_clock(state, Instant::now());
        self.apply_report(state, &mut playback, now, track_changed);
        self.paused_at = if playback.music.playing { None }
            else { self.paused_at.or(playback.paused_at).or(Some(now)) };
        *state = playback.music;

        if let Some(request) = &self.request {
            match request.try_recv() {
                Ok(lyrics) => { self.lyrics.absorb(lyrics); self.request = None; }
                Err(mpsc::TryRecvError::Disconnected) => { self.request = None; }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if player == Player::Local {
            if self.lyrics.lines.is_empty() {
                if let Some(track) = dir.as_ref().and_then(|dir| read_payload(&dir.join("track.js")))
                    .filter(|track| playback.local_track.is_some() && track["id"].as_str() == playback.local_track.as_deref())
                {
                    self.lyrics.lines = Arc::new(parse_local(track["text"].as_str().unwrap_or(""), track["format"].as_str().unwrap_or(".lrc")));
                }
            }
        } else if !self.lyrics.timing_checked {
            if let Some(root) = root {
                self.lyrics.absorb(cached_lyrics(root, player, &playback.key));
            }
            if !self.lyrics.timing_checked && self.request.is_none()
                && self.retry_lyrics.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
                let id = playback.song_id.or_else(|| self.lyrics.provider_id.clone());
                self.lyrics.fill_metadata(state);
                let title = state.title.clone();
                let needs_title = title == player.label();
                let artist = state.artist.clone();
                let duration = state.duration_ms;
                self.retry_lyrics = Some(Instant::now());
                self.request = Some(background(move || {
                    if player == Player::Qq {
                        fetch_qq(&title, &artist, duration)
                    } else {
                        id.or_else(|| match_netease_song(&title, &artist, duration))
                            .map(|id| fetch_netease(&id, needs_title)).unwrap_or_default()
                    }
                }));
            }
        }
        self.lyrics.fill_metadata(state);
        self.update_line(state);
        self.update_visibility(state, now);
    }

    pub fn tick(&mut self, state: &mut MusicState) {
        self.advance_clock(state, Instant::now());
        if state.active && state.playing { self.update_line(state); }
        self.update_visibility(state, now_ms());
    }

    fn advance_clock(&mut self, state: &mut MusicState, now: Instant) {
        let elapsed = now.duration_since(self.last_tick).as_secs_f64() * 1000.0;
        self.last_tick = now;
        if state.active && state.playing {
            let rate = state.rate + self.resume_adjustment.unwrap_or_default();
            state.position_ms = bounded_position(state.position_ms + elapsed * rate, state.duration_ms);
        }
    }

    fn update_visibility(&self, state: &mut MusicState, now: u64) {
        let local = state.player == Player::Local;
        let delay = if local { self.prefs.pause_hide_ms.unwrap_or(3000) } else { 3000 };
        let no_text = state.current_lyric.trim().is_empty()
            && (!self.prefs.show_title || state.title.trim().is_empty());
        state.compact_hidden = self.paused_at.is_some_and(|at| now.saturating_sub(at) >= delay)
            || local && no_text;
    }

    fn update_line(&self, state: &mut MusicState) {
        let settings = usize::from(state.player == Player::Local);
        state.lyric_offset = f64::from(self.prefs.offset[settings]);
        let position = state.lyric_position();
        let lines = &self.lyrics.lines;
        let at = lines.partition_point(|line| line.at <= position);
        let current_index = at.checked_sub(1).map(|index| {
            if lines[index].text.is_empty() {
                lines[..at].iter().enumerate().rev().take_while(|(_, line)| position - line.at <= 30000.0)
                    .find(|(_, line)| line.words.last().is_some_and(|word| word.end > position))
                    .map_or(index, |(i, _)| i)
            } else { index }
        }).filter(|&i| !lines[i].words.is_empty() || lines[i].end.is_none_or(|end| position < end));
        let current = current_index.map(|i| &lines[i]);
        let next = lines.get(at);
        let lyrics_changed = !Arc::ptr_eq(&state.lyric_context.lines, lines);
        let next_current = current_index.filter(|&i| !lines[i].text.trim().is_empty());
        if lyrics_changed || state.active_line_index != next_current {
            state.words = current.map(|line| line.words.clone()).unwrap_or_default();
        }
        if lyrics_changed {
            state.lyric_context.lines = Arc::clone(lines);
        }
        state.active_line_index = next_current;
        state.lyric_context.current_index = next_current;
        state.lyric_context.next_index = at;
        state.lyric_context.show_translation = self.prefs.translation[settings];
        let cue_start = current.map_or(0.0, |line| line.at);
        // An untimed outro can last much longer than the last sung line.
        let cue_end = current.and_then(|line| line.end).into_iter()
            .chain(next.map(|line| line.at)).min_by(f64::total_cmp);
        let text = current.map_or("", |line| line.text.as_str());
        state.lyric_status = if !text.is_empty() { "" }
            else if self.lyrics.lines.is_empty() && self.request.is_some() { "正在获取歌词" }
            else if self.lyrics.lines.is_empty() { "暂无同步歌词" }
            else if at == 0 { "前奏" } else { "间奏" };
        if state.current_lyric != text { state.current_lyric = text.into(); }
        state.cue_start = cue_start;
        state.cue_end = cue_end;
        let translated = current.filter(|_| self.prefs.translation[settings]).map_or("", |line| line.translation.as_str());
        if state.translation != translated { state.translation = translated.into(); }
        let upcoming = lines[at..].iter().find(|line| !line.text.trim().is_empty());
        state.next_line_at = upcoming.map(|line| line.at);
        let upcoming = upcoming.map_or("", |line| line.text.as_str());
        if state.next_lyric != upcoming { state.next_lyric = upcoming.into(); }
    }

    fn ensure_reader(&mut self, index: usize, legacy: Option<&Path>, native: &Path, output: &Path) {
        if let Some(reader) = &mut self.readers[index] {
            if reader.try_wait().is_ok_and(|status| status.is_none()) { return; }
            self.readers[index] = None;
        }
        if self.retry_reader[index].is_some_and(|at| at.elapsed() < Duration::from_secs(15)) { return; }
        self.retry_reader[index] = Some(Instant::now());
        let roots = std::iter::once(self.program_dir.as_path()).chain(legacy.and_then(Path::parent));
        let mut command;
        if index == 0 {
            let Some(exe) = roots.map(|root| root.join("builtin-plugins/netease-lyrics/netease-lyrics-reader.exe"))
                .find(|file| file.is_file()) else { return; };
            command = Command::new(exe);
            command.arg("--plugin-dir").arg(output).arg("--parent").arg(std::process::id().to_string());
        } else {
            let Some((python, script)) = roots.map(|root| (
                root.join("runtime/pythonw.exe"), root.join("builtin-plugins/qqmusic-lyrics/reader.py")
            )).find(|(python, script)| python.is_file() && script.is_file()) else { return; };
            command = Command::new(python);
            command.arg("-B").arg(script).arg("--plugin-dir").arg(output);
            if index == 2 { command.arg("--local-config").arg(native.join("config.json")); }
        }
        self.readers[index] = command.current_dir(native).creation_flags(0x08000000)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
    }

    fn stop(&mut self, index: usize) {
        if let Some(mut child) = self.readers[index].take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for MusicReader {
    fn drop(&mut self) {
        for index in 0..Player::ALL.len() { self.stop(index); }
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn fresh(value: &Value, now: u64) -> bool {
    value["at"].as_u64().is_some_and(|at| now.saturating_sub(at) <= 5000)
}

fn read_payload(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw[raw.find('{')?..=raw.rfind('}')?]).ok()
}

fn bounded_position(position: f64, duration: f64) -> f64 {
    if duration > 0.0 { position.clamp(0.0, duration) } else { position.max(0.0) }
}

fn decode(value: &Value, player: Player, now: u64) -> Option<Playback> {
    if value["state"] != "ready" || !fresh(value, now) { return None; }
    let artist = value["artist"].as_str().unwrap_or("");
    let local_track = value["track"].as_str();
    // The subtitle reader puts the executable name in `artist` when it has a track.
    if player == Player::Local && local_track.is_some() && is_kazumi_app(artist) { return None; }
    let song_id = value["songId"].as_str().map(str::to_owned).or_else(|| value["songId"].as_u64().map(|id| id.to_string()))
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
    let title = value["title"].as_str().filter(|title| !title.is_empty())
        .or_else(|| song_id.as_ref().map(|_| player.label()))?;
    let album = value["album"].as_str().unwrap_or("");
    let key = if let Some(id) = &song_id { json!(["id", id]) } else { json!(["meta",title,artist,album]) }.to_string();
    let playing = value["playing"] == true;
    let rate = value["rate"].as_f64().filter(|rate| *rate > 0.0).unwrap_or(1.0);
    let duration_ms = value["duration"].as_f64().unwrap_or(0.0);
    let elapsed = if playing { now.saturating_sub(value["at"].as_u64()?) as f64 * rate } else { 0.0 };
    let position_ms = bounded_position(value["position"].as_f64().unwrap_or(0.0) + elapsed, duration_ms);
    Some(Playback { music: MusicState {
        active: true, playing, player, title: title.into(), artist: artist.into(),
        position_ms, duration_ms, rate, sampled_at: value["at"].as_u64()?, ..Default::default()
    }, key, local_track: local_track.map(str::to_owned), song_id,
        paused_at: value["pausedAt"].as_u64() })
}

fn cached_lyrics(root: &Path, player: Player, key: &str) -> TrackLyrics {
    let load = |id: &str, field: &str| {
        let value = read_payload(&root.join("plugin-data").join(format!("{id}.json")))?;
        value[field].as_array()?.iter().find(|entry| entry["key"] == key).cloned()
    };
    let entry = if player == Player::Qq {
        load("netease-lyrics", "qqmusic:lyrics").or_else(|| load("qqmusic-lyrics", "lyrics"))
    } else { load(player.plugin(), "lyrics") };
    let Some(entry) = entry else { return TrackLyrics::default(); };
    let read_lines = |array: &Value| -> Vec<Line> {
        array.as_array().into_iter().flatten().filter_map(|line| Some(Line {
            at: line["at"].as_f64()?, end: line["end"].as_f64(), text: line["text"].as_str()?.into(),
            translation: line["translation"].as_str().unwrap_or("").into(),
            words: line["words"].as_array().into_iter().flatten().filter_map(|word| {
                let at = word["at"].as_f64()?;
                let end = word["end"].as_f64()?;
                let text = word["text"].as_str().filter(|text| !text.is_empty())?;
                (end >= at).then(|| LyricWord { at, end, text: text.into() })
            }).collect(),
        })).collect()
    };
    let lines = read_lines(&entry["lines"]);
    let timed = read_lines(&entry["wordLines"]);
    TrackLyrics {
        lines: Arc::new(attach_timing(lines, timed, &read_lines(&entry["translation"]))),
        title: entry["title"].as_str().unwrap_or("").into(),
        artist: entry["artist"].as_str().unwrap_or("").into(),
        duration: entry["duration"].as_f64().unwrap_or(0.0),
        timing_checked: entry["wordTimingChecked"] == true,
        provider_id: entry["id"].as_str().map(str::to_owned).or_else(|| entry["id"].as_u64().map(|id| id.to_string())),
    }
}

fn attach_translation(lines: &mut [Line], translation: &[Line]) {
    for line in lines {
        let index = translation.partition_point(|cue| cue.at <= line.at);
        let next = translation.get(index);
        let previous = index.checked_sub(1).and_then(|i| translation.get(i));
        if let Some(cue) = previous.into_iter().chain(next)
            .min_by(|a,b| (a.at - line.at).abs().total_cmp(&(b.at - line.at).abs()))
            .filter(|cue| (cue.at - line.at).abs() <= 600.0 && !cue.text.is_empty())
        {
            line.translation.clone_from(&cue.text);
        }
    }
}

fn attach_timing(mut lines: Vec<Line>, mut timed: Vec<Line>, translation: &[Line]) -> Vec<Line> {
    // Timed lines can be shifted relative to ordinary LRC or absent from it.
    // Match corresponding lines to avoid double transitions, then keep all other cues.
    timed.retain(|cue| cue.words.iter().any(|word| word.end > word.at));
    for line in &mut lines {
        if !line.words.iter().any(|word| word.end > word.at) {
            line.words.clear();
        }
    }
    attach_translation(&mut lines, translation);
    attach_translation(&mut timed, translation);
    timed.retain_mut(|cue| {
        let word_end = cue.words.iter().map(|word| word.end).fold(cue.at, f64::max);
        // 网易云的两个版本可能使用不同的标点和空格，普通歌词的时间也可能落在逐字行的中间。
        let spoken_text = |text: &str| text.chars().filter(|ch| ch.is_alphanumeric())
            .flat_map(char::to_lowercase).collect::<String>();
        let spoken = spoken_text(&cue.text);
        let candidate = lines.iter_mut().filter(|line| line.words.is_empty())
            .filter_map(|line| {
                let distance = (cue.at - line.at).abs();
                let same_window = distance <= 1200.0 || (cue.at..word_end).contains(&line.at);
                let priority = if same_window && cue.text.trim() == line.text.trim() { 0 }
                    else if same_window && !spoken.is_empty() && spoken_text(&line.text) == spoken { 1 }
                    else if distance <= 80.0 { 2 }
                    else { return None; };
                Some((priority, distance, line))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        if let Some((_, _, line)) = candidate {
            line.at = cue.at;
            line.end = cue.end.or(line.end);
            line.text.clone_from(&cue.text);
            line.words = std::mem::take(&mut cue.words);
            if line.translation.is_empty() {
                line.translation = std::mem::take(&mut cue.translation);
            }
            false
        } else {
            !lines.iter().any(|line| !line.words.is_empty() && (line.at - cue.at).abs() < 80.0)
        }
    });
    lines.extend(timed);
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines
}

fn request(url: &str, query: &[&str]) -> Option<Value> {
    let referer = if url.contains(".qq.com/") { "https://y.qq.com/" } else { "https://music.163.com/" };
    let out = Command::new("curl.exe").args(["-fsS", "--max-time", "5", "-e", referer, url])
        .args(query).creation_flags(0x08000000).output().ok().filter(|out| out.status.success())?;
    serde_json::from_slice(&out.stdout).ok()
}

fn match_netease_song(title: &str, artist: &str, duration: f64) -> Option<String> {
    if title.is_empty() || artist.is_empty() { return None; }
    let query = format!("s={title} {artist}");
    let value = request("https://music.163.com/api/search/get/web",
        &["-G", "--data-urlencode", &query, "--data", "type=1&limit=20"])?;
    let normalize = |s: &str| s.chars().filter(|ch| ch.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let title = normalize(title);
    let artist = normalize(artist);
    let rows = value["result"]["songs"].as_array()?;
    rows.iter().filter_map(|song| {
        let name = normalize(song["name"].as_str()?);
        if name != title || !song["artists"].as_array()?.iter().any(|row| {
            let name = normalize(row["name"].as_str().unwrap_or(""));
            !name.is_empty() && artist.contains(&name)
        }) { return None; }
        let song_ms = song["duration"].as_f64().unwrap_or(0.0);
        let distance = if duration > 0.0 && song_ms > 0.0 { (duration - song_ms).abs() } else { 0.0 };
        (distance <= 8000.0).then_some((distance, song["id"].as_u64()?))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, song)| song.to_string())
}

fn fetch_qq(title: &str, artist: &str, duration: f64) -> TrackLyrics {
    let search = format!("w={title} {artist}");
    let result = (|| {
        let search = request("https://c.y.qq.com/soso/fcgi-bin/search_for_qq_cp",
            &["-G", "--data-urlencode", &search, "--data", "format=json&n=20&p=1"])?;
        let norm = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let title = norm(title);
        let artist = norm(artist);
        let song = search["data"]["song"]["list"].as_array()?.iter().filter_map(|song| {
            let name = norm(song["songname"].as_str()?);
            if title.is_empty() || name.is_empty() || !name.contains(&title) && !title.contains(&name) { return None; }
            if !artist.is_empty() && !song["singer"].as_array()?.iter().any(|row| {
                let name = norm(row["name"].as_str().unwrap_or(""));
                !name.is_empty() && (artist.contains(&name) || name.contains(&artist))
            }) { return None; }
            let ms = song["interval"].as_f64().unwrap_or(0.0) * 1000.0;
            let delta = if ms > 0.0 && duration > 0.0 { (ms - duration).abs() } else { 0.0 };
            (delta <= 8000.0).then_some((song, if name == title { delta } else { delta + 48000.0 }))
        }).min_by(|a, b| a.1.total_cmp(&b.1))?.0;
        let payload = json!({"comm":{"ct":24,"cv":0}, "req":{"module":"music.musichallSong.PlayLyricInfo",
            "method":"GetPlayLyricInfo","param":{"songMID":song["songmid"].as_str()?, "songID":song["songid"].as_u64().unwrap_or(0)}}});
        let query = format!("data={payload}");
        let reply = request("https://u.y.qq.com/cgi-bin/musicu.fcg",
            &["-G", "--data-urlencode", &query, "--data", "format=json"])?;
        let data = reply["req"]["data"].as_object()?;
        let decode = |key| data.get(key).and_then(Value::as_str)
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default();
        let text = decode("lyric");
        let lines = attach_timing(parse_lrc(&text), parse_yrc(&text), &parse_lrc(&decode("trans")));
        Some(TrackLyrics { lines: Arc::new(lines), timing_checked: true, ..Default::default() })
    })();
    result.unwrap_or_default()
}

fn fetch_netease(id: &str, needs_title: bool) -> TrackLyrics {
    let mut lyrics = TrackLyrics::default();
    if needs_title {
        let url = format!("https://music.163.com/api/song/detail/?id={id}&ids=%5B{id}%5D");
        if let Some(value) = request(&url, &[]) {
            let song = &value["songs"][0];
            lyrics.title = song["name"].as_str().unwrap_or("").into();
            lyrics.artist = song["artists"].as_array().or_else(|| song["ar"].as_array()).into_iter()
                .flatten().filter_map(|artist| artist["name"].as_str()).collect::<Vec<_>>().join("/");
            lyrics.duration = song["duration"].as_f64().or_else(|| song["dt"].as_f64()).unwrap_or(0.0);
        }
    }
    let url = format!("https://music.163.com/api/song/lyric?id={id}&lv=-1&kv=-1&tv=-1");
    let regular = request(&url, &[]).unwrap_or_default();
    let timed = format!("https://interface.music.163.com/api/song/lyric/v1?id={id}&cp=false&lv=-1&tv=-1&rv=-1&kv=-1&yv=-1&ytv=-1&yrv=-1");
    let timing = request(&timed, &[]);
    lyrics.timing_checked = timing.is_some();
    lyrics.lines = Arc::new(netease_lines(&regular, &timing.unwrap_or_default()));
    lyrics
}

fn netease_lines(regular: &Value, timing: &Value) -> Vec<Line> {
    let lrc = regular["lrc"]["lyric"].as_str().or_else(|| timing["lrc"]["lyric"].as_str()).unwrap_or("");
    let word_source = ["yrc", "klyric", "lrc"].into_iter()
        .find_map(|key| timing[key]["lyric"].as_str().filter(|s| !s.is_empty())).unwrap_or("");
    let mut words = parse_yrc(word_source);
    if words.is_empty() { words = parse_lrc(word_source).into_iter().filter(|line| !line.words.is_empty()).collect(); }
    let translation = parse_lrc(regular["tlyric"]["lyric"].as_str()
        .or_else(|| timing["tlyric"]["lyric"].as_str()).unwrap_or(""));
    attach_timing(parse_lrc(lrc), words, &translation)
}

fn parse_yrc(text: &str) -> Vec<Line> {
    let mut lines: Vec<_> = text.lines().filter_map(|line| {
        let (head, content) = line.trim().strip_prefix('[')?.split_once(']')?;
        let (at, duration) = head.split_once(',')?;
        let at: f64 = at.parse::<u64>().ok()? as f64;
        let end = at + duration.parse::<u64>().ok()? as f64;
        let tags: Vec<_> = content.match_indices('(').filter_map(|(i, _)| {
            let (fields, _) = content[i + 1..].split_once(')')?;
            let mut fields_list = fields.split(',');
            let start: u64 = fields_list.next()?.parse().ok()?;
            let span: u64 = fields_list.next()?.parse().ok()?;
            let _: u64 = fields_list.next()?.parse().ok()?;
            if fields_list.next().is_some() { return None; }
            Some((i, i + fields.len() + 2, start as f64, start.saturating_add(span) as f64))
        }).collect();
        let words: Vec<_> = tags.iter().enumerate().filter_map(|(i, &(_, text_start, at, end))| {
            let boundary = tags.get(i + 1).map_or(content.len(), |tag| tag.0);
            let text = content.get(text_start..boundary)?;
            // 零时长标点仍属于本句，保留它的文字和原始时间点。
            (!text.is_empty()).then(|| LyricWord { at, end, text: text.into() })
        }).collect();
        if !words.iter().any(|word| word.end > word.at) { return None; }
        let text = words.iter().map(|word| word.text.as_str()).collect::<String>();
        Some(Line { at, end: Some(end), text, words, translation: String::new() })
    }).collect();
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines
}

fn stamp(value: &str) -> Option<f64> {
    let time = value.trim().replace(',', ".");
    let fields = time.split(':').collect::<Vec<_>>();
    let seconds: f64 = fields.last()?.parse().ok()?;
    let minutes: u64 = fields.get(fields.len().checked_sub(2)?)?.parse().ok()?;
    let hours: u64 = if fields.len() == 3 { fields[0].parse().ok()? } else { 0 };
    (seconds.is_finite() && seconds >= 0.0 && seconds < 60.0)
        .then_some((hours as f64 * 3600.0 + minutes as f64 * 60.0 + seconds) * 1000.0)
}

fn parse_lrc(source: &str) -> Vec<Line> {
    let source = source.trim_start_matches('\u{feff}');
    let offset: i64 = source.lines().filter_map(|line| line.trim().strip_prefix("[offset:")?.strip_suffix(']')?.parse().ok())
        .next().unwrap_or_default();
    let mut cues = BTreeMap::<i64, Line>::new();
    let mut markers = BTreeMap::<i64, Vec<(i64, String)>>::new();
    for source in source.lines() {
        let mut rest = source.trim();
        let mut times = Vec::new();
        while let Some((tag, text)) = rest.strip_prefix('[').and_then(|line| line.split_once(']')) {
            if let Some(at) = stamp(tag) { times.push((at.round() as i64 - offset).max(0)); }
            rest = text;
        }
        if times.is_empty() { continue; }
        let tags: Vec<_> = rest.match_indices('<').filter_map(|(i, _)| {
            let (tag, _) = rest[i + 1..].split_once('>')?;
            Some((i, i + tag.len() + 2, (stamp(tag)?.round() as i64 - offset).max(0)))
        }).collect();
        let text: String = if tags.is_empty() { rest.trim().into() } else {
            let mut text = rest[..tags[0].0].to_owned();
            for (i, &(_, from, _)) in tags.iter().enumerate() {
                text.push_str(&rest[from..tags.get(i + 1).map_or(rest.len(), |tag| tag.0)]);
            }
            text
        };
        let (main, translation) = text.split_once('\t').unwrap_or((&text, ""));
        for (i, at) in times.into_iter().enumerate() {
            if let Some(line) = cues.get_mut(&at) {
                if line.text.is_empty() { line.text = main.into(); }
                else if !main.is_empty() && main != line.text && line.translation.is_empty() { line.translation = main.into(); }
            } else {
                cues.insert(at, Line { at: at as f64, end: None, text: main.into(),
                    words: Vec::new(), translation: translation.into() });
            }
            if i == 0 && tags.len() >= 2 && rest[..tags[0].0].trim().is_empty() {
                markers.insert(at, tags.iter().enumerate().map(|(i, &(_, from, time))| {
                    let to = tags.get(i + 1).map_or(rest.len(), |tag| tag.0);
                    (time, rest[from..to].to_owned())
                }).collect());
            }
        }
    }
    let mut lines: Vec<_> = cues.into_values().collect();
    for index in 0..lines.len() {
        let Some(tags) = markers.remove(&(lines[index].at as i64)) else { continue; };
        let next_line = lines.get(index + 1).map(|line| line.at);
        let words: Vec<_> = tags.iter().enumerate().filter_map(|(i, (at, text))| {
            let end = tags.get(i + 1).map(|tag| tag.0 as f64).or(next_line)?;
            (end > *at as f64 && !text.is_empty()).then(|| LyricWord { at: *at as f64, end, text: text.clone() })
        }).collect();
        let sung: String = words.iter().map(|word| word.text.as_str()).collect();
        if sung.trim() == lines[index].text.trim() {
            lines[index].text = sung;
            lines[index].words = words;
        }
    }
    lines
}

fn script(text: &str) -> u8 {
    if text.chars().any(|ch| matches!(ch, '\u{3040}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}')) { 1 }
    else if text.chars().any(|ch| matches!(ch, '\u{3400}'..='\u{9fff}')) { 2 }
    else if text.chars().any(|ch| matches!(ch, '\u{ac00}'..='\u{d7af}')) { 3 }
    else { 0 }
}

fn subtitle(at: f64, end: f64, text: &[&str]) -> Option<Line> {
    let (&first, rest) = text.split_first()?;
    let (text, translation) = if rest.first().is_some_and(|next| script(first) != script(next)) {
        (first.to_owned(), rest.join(" "))
    } else { (text.join(" "), String::new()) };
    (end > at).then(|| Line { at, end: Some(end), text, words: Vec::new(), translation })
}

fn parse_local(text: &str, format: &str) -> Vec<Line> {
    if format.eq_ignore_ascii_case(".lrc") {
        let timed = parse_yrc(text);
        return if timed.is_empty() { parse_lrc(text) } else { timed };
    }
    let mut lines = Vec::new();
    if matches!(format, ".ass" | ".ssa") {
        let mut events = false;
        let mut fields = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.starts_with('[') { events = line.eq_ignore_ascii_case("[events]"); }
            if !events { continue; }
            if let Some(header) = line.strip_prefix("Format:") {
                fields = header.split(',').map(|name| name.trim().to_ascii_lowercase()).collect();
            } else if let Some(data) = line.strip_prefix("Dialogue:") {
                if fields.last().is_none_or(|f| f != "text") { continue; }
                let parts: Vec<_> = data.splitn(fields.len(), ',').collect();
                let field = |name: &str| fields.iter().position(|f| f == name).and_then(|i| parts.get(i)).copied();
                let Some(at) = field("start").and_then(stamp) else { continue; };
                let Some(end) = field("end").and_then(stamp) else { continue; };
                let Some(raw) = field("text") else { continue; };
                let mut tag = false;
                let text: String = raw.chars().filter(|ch| match *ch {
                    '{' => { tag = true; false }
                    '}' => { tag = false; false }
                    _ => !tag,
                }).collect();
                let parts: Vec<_> = text.split("\\N").map(str::trim).filter(|line| !line.is_empty()).collect();
                if let Some(cue) = subtitle(at, end, &parts) { lines.push(cue); }
            }
        }
    } else {
        let mut text = text.lines().peekable();
        while let Some(timing) = text.next() {
            if let Some((at, end)) = timing.split_once("-->") {
                let Some(at) = stamp(at) else { continue; };
                let Some(end) = end.split_whitespace().next().and_then(stamp) else { continue; };
                let mut words = Vec::new();
                while text.peek().is_some_and(|line| !line.trim().is_empty() && !line.contains("-->")) {
                    words.push(text.next().unwrap().trim());
                }
                if let Some(cue) = subtitle(at, end, &words) { lines.push(cue); }
            }
        }
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_subtitles_skip_kazumi_by_player_name() {
        let mut sample = json!({"state":"ready", "at":1000, "playing":true,
            "title":"episode", "artist":"Kazumi", "track":"subtitle-id"});
        assert!(decode(&sample, Player::Local, 1000).is_none());
        sample["artist"] = json!("PotPlayerMini64");
        assert!(decode(&sample, Player::Local, 1000).is_some());
        let song = json!({"state":"ready", "at":1000, "playing":true,
            "title":"song", "artist":"Kazumi"});
        assert!(decode(&song, Player::Netease, 1000).is_some());
        assert!(decode(&song, Player::Local, 1000).is_some());
    }

    #[test]
    fn line_only_budget_uses_the_next_cue_and_excludes_the_outro() {
        let mut reader = MusicReader::new(PathBuf::new(), None);
        reader.lyrics.lines = Arc::new(parse_lrc("[00:01.000]第一句\n[00:11.000]最后一句"));
        let mut music = MusicState { position_ms: 6000.0, duration_ms: 80_000.0, rate: 1.0, ..Default::default() };
        reader.update_line(&mut music);
        assert_eq!((music.marquee_elapsed(), music.marquee_budget()), (5000.0, Some(10_000.0)));
        music.position_ms = 11_000.0;
        reader.update_line(&mut music);
        assert_eq!((music.marquee_elapsed(), music.marquee_budget()), (0.0, None));
    }

    #[test]
    fn playback_uses_real_playing_flag_freshness_and_fractional_position() {
        let data = json!({"state": "ready", "title": "track", "songId": 42, "playing": true,
            "at": 1000, "duration": 10000, "position": 1200.5, "rate": 1.25});
        let playing = decode(&data, Player::Netease, 1200).unwrap();
        assert_eq!(playing.music.position_ms, 1450.5);
        assert!(decode(&data, Player::Netease, 6001).is_none());
        let lines = parse_lrc("[offset:100]\n[00:01.20][00:04.950]one\n[00:06.220]two");
        assert_eq!(lines[0].at, 1100.0);
        assert_eq!(lines[1].at, 4850.0);
        let timed = parse_yrc("[4000,950](4000,250,0)词(4250,500,0)句");
        assert_eq!(timed[0].text, "词句");
        assert_eq!(timed[0].words[1].at, 4250.0);
    }

    #[test]
    fn timed_lines_keep_their_highlight_even_when_plain_lines_are_missing_or_blank() {
        let mut reader = MusicReader::new(PathBuf::new(), None);
        reader.lyrics.lines = Arc::new(attach_timing(parse_lrc("[00:01]one\n[00:04]\n[00:10]next"),
            parse_yrc("[3000,4300](3100,2000,0)「歌(5100,2200,0)です」"), &[]));
        let mut state = MusicState { active: true, playing: true, position_ms: 4200.0, ..Default::default() };
        reader.update_line(&mut state);
        assert_eq!(state.current_lyric, "「歌です」");
        assert_eq!(state.words.len(), 2);
        assert!(state.word_progress(&state.words[0]) > 0.0);
        state.position_ms = 8000.0;
        reader.update_line(&mut state);
        assert_eq!(state.compact_text(), "间奏");
    }

    #[test]
    fn a_delayed_plain_duplicate_keeps_word_highlighting_and_translation() {
        let regular = json!({"lrc":{"lyric":"[02:37.998]歌声\n[02:45.000]歌声"},
            "tlyric":{"lyric":"[02:37.998]singing voice"}});
        let timing = json!({"yrc":{"lyric":"[156730,4400](156730,1200,0)歌(157930,3200,0)声"}});
        let mut reader = MusicReader::new(PathBuf::new(), None);
        reader.lyrics.lines = Arc::new(netease_lines(&regular, &timing));
        reader.prefs.translation[0] = true;
        let mut state = MusicState { player: Player::Netease, position_ms: 158728.0, ..Default::default() };
        reader.update_line(&mut state);
        assert_eq!(state.cue_start, 156730.0);
        assert_eq!(state.current_lyric, "歌声");
        assert_eq!(state.translation, "singing voice");
        assert_eq!(state.words.len(), 2);
        assert!((0.0..1.0).contains(&state.word_progress(&state.words[1])));

        state.position_ms = 165000.0;
        reader.update_line(&mut state);
        assert_eq!(state.cue_start, 165000.0);
        assert_eq!(state.current_lyric, "歌声");
        assert!(state.words.is_empty());
    }

    #[test]
    fn netease_zero_duration_punctuation_does_not_let_plain_lyrics_interrupt_the_sweep() {
        let regular = json!({"lrc":{"lyric":"[00:03.100]\n[00:03.380]甲(乙)?\n[00:07.000]普通歌词"},
            "tlyric":{"lyric":"[00:03.380]Translation"}});
        let timing = json!({"yrc":{"lyric":"[2720,3730](2720,660,0)甲(3380,0,0)（(3380,3070,0)乙(6450,0,0)）(6450,0,0)?"}});
        let mut reader = MusicReader::new(PathBuf::new(), None);
        reader.lyrics.lines = Arc::new(netease_lines(&regular, &timing));
        reader.prefs.translation[0] = true;
        let mut music = MusicState { active: true, player: Player::Netease, ..Default::default() };
        music.position_ms = 3050.0;
        reader.update_line(&mut music);
        let line = music.active_line_index;
        for position in [3050.0, 3300.0, 4200.0] {
            music.position_ms = position;
            reader.update_line(&mut music);
            assert_eq!(music.active_line_index, line);
            assert_eq!(music.current_lyric, "甲（乙）?");
            assert_eq!(music.translation, "Translation");
            assert_eq!(music.next_line_at, Some(7000.0));
            assert_eq!(music.next_lyric, "普通歌词");
            assert!(music.words.iter().any(|word| (0.0..1.0).contains(&music.word_progress(word))
                && word.end > word.at && music.word_progress(word) > 0.0));
        }
        music.position_ms = 7000.0;
        reader.update_line(&mut music);
        assert_eq!(music.current_lyric, "普通歌词");
        assert!(music.words.is_empty());
    }

    #[test]
    fn qq_uses_the_timed_lyrics_from_the_combined_music_plugin() {
        let root = std::env::temp_dir().join(format!("waku-music-cache-test-{}", std::process::id()));
        let data = root.join("plugin-data");
        std::fs::create_dir_all(&data).unwrap();
        let file = data.join("netease-lyrics.json");
        let key = "[\"meta\",\"title\",\"artist\",\"album\"]";
        let entry = json!({"key":key, "wordTimingChecked":true, "lines":[{"at":1000,"text":"歌词"}],
            "wordLines":[{"at":1000,"end":1900,"text":"歌词","words":[
                {"at":1000,"end":1400,"text":"歌"},{"at":1400,"end":1900,"text":"词"}]}]});
        std::fs::write(&file, json!({"qqmusic:lyrics":[entry]}).to_string()).unwrap();
        let hit = cached_lyrics(&root, Player::Qq, key);
        assert!(hit.timing_checked);
        assert_eq!(hit.lines[0].words[1].at, 1400.0);
        assert!(cached_lyrics(&root, Player::Netease, key).lines.is_empty());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(data).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn transport_click_freezes_lyrics_and_stale_reports_cannot_roll_back_the_clock() {
        let mut reader = MusicReader::new(PathBuf::new(), None);
        let read = |playing, at, position| {
            decode(&json!({
                "state":"ready", "at":at, "position":position, "duration":12000,
                "title":"track", "playing":playing, "rate":1,
            }), Player::Netease, at).unwrap()
        };
        let mut state = read(true, 1000, 3600.0).music;
        let word = LyricWord { at: 3000.0, end: 5500.0, text: "歌词".into() };
        let progress = state.word_progress(&word);
        reader.toggle_playback(&mut state);
        assert!(!state.playing);
        reader.advance_clock(&mut state, reader.last_tick + Duration::from_millis(140));
        assert_eq!(state.word_progress(&word), progress);

        let mut old_playing = read(true, 1100, 3740.0);
        reader.apply_report(&state, &mut old_playing, 1100, false);
        assert!(!old_playing.music.playing);
        assert_eq!(old_playing.music.word_progress(&word), progress);

        assert!(!reader.playback_finished(&mut state, false, true));
        let accepted = reader.playback_change.unwrap().accepted_at.unwrap();
        for at in [accepted, accepted + 200] {
            let mut paused = read(false, at, 3800.0);
            reader.apply_report(&state, &mut paused, at, false);
            state = paused.music;
            assert!(!state.playing);
            assert_eq!(state.word_progress(&word), progress);
        }

        reader.toggle_playback(&mut state);
        assert!(state.playing);
        reader.advance_clock(&mut state, reader.last_tick + Duration::from_millis(100));
        let resumed = state.position_ms;
        let mut stale_pause = read(false, accepted + 300, 3800.0);
        reader.apply_report(&state, &mut stale_pause, accepted + 300, false);
        assert!(stale_pause.music.playing);
        assert_eq!(stale_pause.music.position_ms, resumed);

        assert!(!reader.playback_finished(&mut state, true, true));
        let accepted = reader.playback_change.unwrap().accepted_at.unwrap().max(accepted + 301);
        let mut reporting = read(true, accepted, resumed - 160.0);
        reader.apply_report(&state, &mut reporting, accepted, false);
        assert_eq!(reporting.music.position_ms, resumed);
        assert!(reader.resume_adjustment.is_some_and(|adjustment| adjustment < 0.0));
        reader.advance_clock(&mut state, reader.last_tick + Duration::from_millis(100));
        assert!(state.position_ms > resumed);

        reader.explicit_seek();
        let mut sought = read(true, accepted + 500, 2000.0);
        reader.apply_report(&state, &mut sought, accepted + 500, false);
        assert_eq!(sought.music.position_ms, 2000.0);
    }

    #[test]
    fn local_session_needs_a_visible_cue_only_for_the_compact_slot() {
        let reader = MusicReader::new(PathBuf::new(), None);
        let sample = json!({"state":"ready","at":3100,"title":"track","playing":true});
        let mut state = decode(&sample, Player::Local, 3100).unwrap().music;
        for (cue, visible) in [("", false), ("歌词", true), ("  ", false), ("", false)] {
            state.current_lyric = cue.into();
            reader.update_visibility(&mut state, 3100);
            assert_eq!(state.compact_available(), visible);
            assert!(state.active && state.playing);
        }
    }

    #[test]
    fn local_title_and_pause_preference_only_affect_local_sessions() {
        let mut reader = MusicReader::new(PathBuf::new(), None);
        reader.prefs.show_title = true;
        reader.prefs.pause_hide_ms = Some(0);
        let mut state = MusicState { active: true, player: Player::Local, title: "Song".into(), ..Default::default() };
        reader.update_visibility(&mut state, 100);
        assert!(state.compact_available());
        assert_eq!(state.compact_text(), "Song");
        reader.paused_at = Some(100);
        reader.update_visibility(&mut state, 100);
        assert!(!state.compact_available());
        state.player = Player::Netease;
        reader.update_visibility(&mut state, 100);
        assert!(state.compact_available());
    }

    #[test]
    fn pause_yields_the_compact_slot_after_three_seconds_and_resuming_restores_it() {
        let mut reader = MusicReader::new(PathBuf::new(), None);
        let snapshot = json!({"state":"ready", "at":3100, "title":"track", "playing":false, "pausedAt":1000});
        let paused = decode(&snapshot, Player::Netease, 3100).unwrap();
        reader.paused_at = paused.paused_at;
        let mut state = paused.music;
        reader.update_visibility(&mut state, 3999);
        assert!(state.compact_available());
        reader.update_visibility(&mut state, 4000);
        assert!(!state.compact_available());
        assert!(state.active);
        reader.paused_at = None;
        state.playing = true;
        reader.update_visibility(&mut state, 4100);
        assert!(state.compact_available());
    }

    #[test]
    fn netease_tlyric_and_local_bilingual_lyrics_keep_their_own_rows() {
        let sample = json!({"lrc":{"lyric":"[00:01.00]「歌」\n[00:04.20]次の行"},
            "tlyric":{"lyric":"[00:01.02]歌的翻译\n[00:04.30]下一句翻译\n[00:08]不匹配"}});
        let timed = json!({"yrc":{"lyric":"[1000,1800](1000,150,0)「(1150,1400,0)歌(2550,200,0)」"}});
        let lines = netease_lines(&sample, &timed);
        assert_eq!(&lines[0].translation, "歌的翻译");
        assert_eq!(&lines[1].translation, "下一句翻译");
        assert_eq!(lines[0].words.len(), 3);
        let local = parse_local("[00:01.00]<00:01.00>春<00:01.50>の日\n[00:01.00]春日\n[00:04.00]Next", ".lrc");
        assert_eq!(&local[0].translation, "春日");
        assert_eq!(local[0].words[1].at, 1500.0);
        let srt = parse_local("1\n00:00:01,000 --> 00:00:03,000\n「春の日」\n春日\n", ".srt");
        assert_eq!((&*srt[0].text, &*srt[0].translation), ("「春の日」", "春日"));
    }

}
