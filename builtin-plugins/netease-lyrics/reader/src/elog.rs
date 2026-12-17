// NetEase playback log protocol. MIT attribution: netease-lyrics/THIRD_PARTY_NOTICES.txt.
use serde_json::Value;

#[derive(Default, Debug)]
pub struct Playback {
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub playing: bool,
    pub pid: u32,
    pub paused_at: Option<u64>,
    position: f64,
    at: u64,
    anchored: bool,
}
impl Playback {
    pub fn position(&self, ticks: u64) -> f64 {
        let pos = self.position + if self.playing { ticks.saturating_sub(self.at) as f64 } else { 0.0 };
        pos.max(0.0).min(if self.duration > 0.0 { self.duration } else { f64::INFINITY })
    }
    pub fn line(&mut self, line: &str) {
        let Some((header, body)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) else { return };
        let fields: Vec<&str> = header.split(':').collect();
        let Some(pid) = fields.first().and_then(|s| s.parse::<u32>().ok()) else { return };
        let Some(at) = fields.get(3).and_then(|s| s.parse::<u64>().ok()) else { return };
        if body.contains("exitApp") || body.split_once("Process ").and_then(|(_, s)| s.split_whitespace().next()).and_then(|s| s.parse::<u32>().ok()).is_some_and(|p| p == self.pid && body.contains("exited")) {
            *self = Self::default();
            return;
        }
        let track = body.contains("\"checkPlayPrivilege\"") || body.contains("\"playOneTrackInPlayingList\"");
        let loaded = body.contains("\"native") && body.contains("load完成") && body.contains("\"songId\"");
        if track || loaded {
            let Some(json) = body.find('{').zip(body.rfind('}')).and_then(|(a,b)| serde_json::from_str::<Value>(&body[a..=b]).ok()) else { return };
            let data = json.get("track").unwrap_or(&json);
            let id = if loaded { &data["songId"] } else { &data["id"] };
            let id = id.as_str().map(str::to_owned).or_else(|| id.as_u64().map(|n| n.to_string())).unwrap_or_default();
            if id.is_empty() { return; }
            let different = id != self.song_id;
            let ended = self.duration > 0.0 && self.position(at) >= self.duration - 250.0;
            if different {
                let playing = !body.contains("checkPlayPrivilege");
                *self = Self { song_id: id, pid, at, playing, paused_at: (!playing).then_some(at), ..Self::default() };
            }
            self.pid = pid;
            if track {
                self.title = data["name"].as_str().unwrap_or("").into();
                self.artist = data["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join("/");
                self.album = data["album"]["name"].as_str().unwrap_or("").into();
                if let Some(duration) = number(&data["duration"]) { self.duration = duration; }
            }
            if loaded {
                if let Some(duration) = number(&data["songDuration"]) { self.duration = duration; }
                if different || !self.anchored || ended {
                    self.position = 0.0;
                    self.at = at;
                    self.playing = true;
                    self.paused_at = None;
                }
            }
            return;
        }
        if self.song_id.is_empty() { return; }
        if let Some(position) = number_after(body, "\"setPlayingPosition\"") {
            self.position = (position * 1000.0).max(0.0);
            self.at = at;
            self.anchored = true;
        } else if body.contains("\"native") {
            if let Some(status) = number_after(body, "state\"").filter(|n| *n == 1.0 || *n == 2.0) {
                if status == 1.0 { self.paused_at = None; }
                else if self.playing || self.paused_at.is_none() { self.paused_at = Some(at); }
                self.position = self.position(at);
                self.at = at;
                self.playing = status == 1.0;
                self.anchored = true;
            }
        }
    }
}
fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.parse().ok()).filter(|n| n.is_finite())
}
fn number_after(body: &str, marker: &str) -> Option<f64> {
    let rest = body.split_once(marker)?.1.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok().filter(|n| n.is_finite())
}
pub fn decode(byte: u8) -> u8 {
    let b = byte as u16;
    let high = b >> 4;
    let low = b & 15;
    (((high ^ ((low + 8) % 16)) * 16 + (b >> 6) * 4 + ((!high) & 3)) & 255) as u8
}
#[derive(Default)]
pub struct Log { pub playback: Playback, pending: Vec<u8> }
impl Log {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.pending.extend(bytes.iter().copied().map(decode));
        let Some(last) = self.pending.iter().rposition(|b| *b == b'\n') else { return };
        for line in self.pending[..=last].split(|b| *b == b'\n') {
            if let Ok(text) = std::str::from_utf8(line) { self.playback.line(text); }
        }
        self.pending.drain(..=last);
    }
}
