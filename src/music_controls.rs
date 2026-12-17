use crate::music_source::MusicState;
use crate::music_visuals::Artwork;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::Result as WinResult;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Globalization::{NormalizationKC, NormalizeString};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Player {
    Netease,
    Qq,
    #[default]
    Local,
}

impl Player {
    pub const ALL: [Self; 3] = [Self::Netease, Self::Qq, Self::Local];

    pub fn plugin(self) -> &'static str {
        match self {
            Self::Netease => "netease-lyrics",
            Self::Qq => "qqmusic-lyrics",
            Self::Local => "local-lyrics",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Netease => "网易云音乐",
            Self::Qq => "QQ 音乐",
            Self::Local => "本地播放器",
        }
    }

    fn from_app(id: &str) -> Option<Self> {
        if is_kazumi_app(id) { return None; }
        let id = id.to_ascii_lowercase();
        if id.contains("qqmusic") { Some(Self::Qq) }
        else if id.contains("cloudmusic") || id.contains("netease") { Some(Self::Netease) }
        else if ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "browser"]
            .iter().any(|app| id.contains(app)) { None }
        else { Some(Self::Local) }
    }

    pub fn placement_key(self) -> &'static str {
        if self == Self::Local { "plugin:local-lyrics" } else { "plugin:netease-lyrics" }
    }
}

pub(crate) fn is_kazumi_app(id: &str) -> bool {
    id.rsplit(['\\', '/']).next().unwrap_or_default().to_ascii_lowercase().contains("kazumi")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub player: Player,
    pub title: String,
    pub artist: String,
}

impl Track {
    pub fn current(music: &MusicState) -> Option<Self> {
        music.active.then(|| Self { player: music.player, title: music.title.clone(), artist: music.artist.clone() })
    }
}

fn norm(text: &str) -> String {
    let wide: Vec<_> = text.encode_utf16().collect();
    let size = unsafe { NormalizeString(NormalizationKC, &wide, None) };
    let mut buffer = vec![0; size.max(0) as usize];
    let count = if size > 0 { unsafe { NormalizeString(NormalizationKC, &wide, Some(&mut buffer)) } } else { 0 };
    let normalized = if count > 0 { String::from_utf16_lossy(&buffer[..count as usize]) } else { text.to_owned() };
    normalized.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

fn matching_track(track: &Track, title: &str, artist: &str) -> bool {
    let title = norm(title);
    if title.is_empty() || title != norm(&track.title) { return false; }
    // Artist separators vary between the reader and SMTC, and the local reader
    // uses the player name as its secondary label.
    if track.player == Player::Local || artist.is_empty() || track.artist.is_empty() { return true; }
    let artist_key = |name: &str| norm(name).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let reported = artist_key(artist);
    let expected = artist_key(&track.artist);
    reported.is_empty() || expected.is_empty() || expected.contains(&reported) || reported.contains(&expected)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Previous, Toggle, Next, Seek(u64) }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    pub seek: bool,
}

impl Capabilities {
    pub fn allows(self, action: Action) -> bool {
        match action {
            Action::Previous => self.previous,
            Action::Toggle => self.toggle,
            Action::Next => self.next,
            Action::Seek(_) => self.seek,
        }
    }
}

type MediaResult<T> = Result<T, String>;
const SESSION_ERROR: &str = "请在播放器中开启系统媒体控制，并播放歌曲";

struct Apartment;

impl Apartment {
    fn new() -> WinResult<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)?; }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { RoUninitialize(); } }
}

// Wait only on the worker and put a deadline on each asynchronous SMTC call.
macro_rules! wait {
    ($operation:expr) => {{
        let operation = $operation?;
        let deadline = Instant::now() + Duration::from_secs(4);
        while operation.Status()?.0 == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if operation.Status()?.0 == 0 {
            let _ = operation.Cancel();
            Err(windows::core::Error::new(windows::Win32::Foundation::E_ABORT, "播放器未响应"))
        } else { operation.GetResults() }
    }};
}

fn with_manager<T>(run: impl FnOnce(Manager) -> MediaResult<T>) -> MediaResult<T> {
    let _apartment = Apartment::new().map_err(|_| "无法连接 Windows 媒体控制".to_owned())?;
    let manager = request_manager().map_err(|_| "无法连接 Windows 媒体控制".to_owned())?;
    run(manager)
}

fn request_manager() -> WinResult<Manager> { wait!(Manager::RequestAsync()) }

fn properties(session: &Session) -> WinResult<Properties> { wait!(session.TryGetMediaPropertiesAsync()) }

fn player_of(session: &Session) -> Option<Player> { Player::from_app(&session.SourceAppUserModelId().ok()?.to_string_lossy()) }

fn session_for(manager: &Manager, track: &Track) -> MediaResult<(Session, Properties)> {
    let sessions = manager.GetSessions().map_err(|_| SESSION_ERROR.to_owned())?;
    for session in sessions {
        if player_of(&session) != Some(track.player) { continue; }
        if let Ok(props) = properties(&session) {
            let title = props.Title().unwrap_or_default().to_string_lossy();
            let artist = props.Artist().unwrap_or_default().to_string_lossy();
            if matching_track(track, &title, &artist) { return Ok((session, props)); }
        }
    }
    Err(SESSION_ERROR.into())
}

fn read_capabilities(session: &Session) -> WinResult<Capabilities> {
    let controls = session.GetPlaybackInfo()?.Controls()?;
    Ok(Capabilities {
        previous: controls.IsPreviousEnabled()?,
        toggle: controls.IsPlayPauseToggleEnabled()?,
        next: controls.IsNextEnabled()?,
        seek: controls.IsPlaybackPositionEnabled()?,
    })
}

fn read_artwork(props: &Properties) -> WinResult<Option<Artwork>> {
    let stream = wait!(props.Thumbnail()?.OpenReadAsync())?;
    let size = stream.Size()?;
    if size == 0 || size > 8 * 1024 * 1024 { return Ok(None); }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    if wait!(reader.LoadAsync(size as u32))? as u64 != size { return Ok(None); }
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(Artwork::decode(&bytes))
}

fn perform(session: &Session, action: Action) -> WinResult<bool> {
    match action {
        Action::Previous => wait!(session.TrySkipPreviousAsync()),
        Action::Toggle => wait!(session.TryTogglePlayPauseAsync()),
        Action::Next => wait!(session.TrySkipNextAsync()),
        Action::Seek(ms) => wait!(session.TryChangePlaybackPositionAsync(ms.saturating_mul(10_000).min(i64::MAX as u64) as i64)),
    }
}

pub fn background<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(run()); });
    rx
}

pub fn playback_samples(enabled: [bool; 2]) -> Vec<(Player, Value)> {
    with_manager(|manager| {
        let sessions = manager.GetSessions().map_err(|_| SESSION_ERROR.to_owned())?;
        let mut found: Vec<(Player, Value)> = Vec::new();
        for session in sessions {
            let Some(player) = player_of(&session) else { continue };
            if !enabled[usize::from(player == Player::Local)] { continue; }
            let Ok(info) = session.GetPlaybackInfo() else { continue };
            let Ok(status) = info.PlaybackStatus() else { continue };
            if status != Status::Playing && status != Status::Paused { continue; }
            let playing = status == Status::Playing;
            if found.iter().any(|(p, sample)| *p == player && (!playing || sample["playing"] == true)) { continue; }
            let Ok(props) = properties(&session) else { continue };
            let title = props.Title().unwrap_or_default().to_string_lossy();
            if title.trim().is_empty() { continue; }
            let artist = props.Artist().unwrap_or_default().to_string_lossy();
            let album = props.AlbumTitle().unwrap_or_default().to_string_lossy();
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            let rate = info.PlaybackRate().and_then(|rate| rate.Value()).ok().filter(|r| r.is_finite() && *r > 0.0).unwrap_or(1.0);
            let (position, duration) = session.GetTimelineProperties().map_or((0.0, 0.0), |timeline| {
                let duration = timeline.EndTime().map_or(0.0, |time| time.Duration as f64 / 10_000.0);
                let position = timeline.Position().map_or(0.0, |time| time.Duration as f64 / 10_000.0);
                let updated = timeline.LastUpdatedTime().map_or(0, |time| time.UniversalTime / 10_000 - 11_644_473_600_000);
                let elapsed = if playing && updated > 946_684_800_000 { now.saturating_sub(updated as u64) } else { 0 };
                let elapsed = if player == Player::Local { elapsed } else { elapsed.min(5000) };
                (position + elapsed as f64 * rate, duration)
            });
            found.retain(|(p, _)| *p != player);
            found.push((player, json!({"state":"ready", "at":now, "title":title, "artist":artist, "album":album,
                "position":position, "duration":duration, "playing":playing, "rate":rate})));
        }
        Ok(found)
    }).unwrap_or_default()
}

struct CoverEntry {
    track: Track,
    artwork: Option<Artwork>,
    attempts: u8,
    retry: Instant,
}

type Pending<T> = Option<(Track, Receiver<T>)>;

fn completed<T>(job: &mut Pending<T>) -> Option<(Track, T)> {
    use mpsc::TryRecvError;
    let (_, rx) = job.as_ref()?;
    match rx.try_recv() {
        Ok(result) => job.take().map(|(track, _)| (track, result)),
        Err(TryRecvError::Disconnected) => { *job = None; None }
        Err(TryRecvError::Empty) => None,
    }
}

struct ActionJob {
    track: Track,
    playing: Option<bool>,
    result: Receiver<MediaResult<()>>,
}

#[derive(Default)]
pub struct MusicMedia {
    track: Option<Track>,
    covers: VecDeque<CoverEntry>,
    cover_job: Pending<Option<Artwork>>,
    caps_job: Pending<MediaResult<(Session, Capabilities)>>,
    action_job: Option<ActionJob>,
    session: Option<Session>,
    queued_playing: Option<bool>,
    playback_result: Option<(bool, bool)>,
    checked: Option<Instant>,
    pub caps: Capabilities,
    pub feedback: String,
    pub busy: bool,
}

impl MusicMedia {
    pub fn artwork(&self) -> Option<&Artwork> {
        self.covers.back().filter(|entry| Some(&entry.track) == self.track.as_ref())
            .and_then(|entry| entry.artwork.as_ref())
    }

    pub fn capabilities_checked(&self) -> bool { self.checked.is_some() }

    pub fn take_playback_result(&mut self) -> Option<(bool, bool)> {
        self.playback_result.take()
    }

    pub fn tick(&mut self, music: &MusicState, artwork_visible: bool, detailed: bool) -> bool {
        let now = Instant::now();
        let track = Track::current(music);
        let mut changed = self.track != track;
        if changed {
            self.track = track.clone();
            self.caps = Capabilities::default();
            self.checked = None;
            self.feedback.clear();
            self.session = None;
            self.queued_playing = None;
            self.playback_result = None;
            self.busy = false;
        }
        if let Some((requested, art)) = completed(&mut self.cover_job) {
            // A result can only change the artwork of the still-current request.
            if track.as_ref() == Some(&requested) {
                if let Some(item) = self.covers.iter_mut().find(|entry| entry.track == requested) {
                    item.retry = now + Duration::from_millis(1500);
                    changed |= art.is_some();
                    item.artwork = art;
                }
            }
        }
        if let Some((requested, caps)) = completed(&mut self.caps_job) {
            if track.as_ref() == Some(&requested) {
                self.checked = Some(now);
                match caps {
                    Ok((session, caps)) => {
                        self.session = Some(session);
                        self.caps = caps;
                        if self.feedback == SESSION_ERROR { self.feedback.clear(); }
                    }
                    Err(error) => {
                        self.session = None;
                        self.caps = Capabilities::default();
                        self.feedback = error;
                    }
                }
                changed |= detailed;
            }
        }
        changed |= self.finish_action(track.as_ref()) && detailed;
        let Some(track) = track else { return changed };
        if artwork_visible {
            if self.covers.back().is_none_or(|entry| entry.track != track) {
                let index = self.covers.iter().position(|entry| entry.track == track);
                let entry = index.and_then(|index| self.covers.remove(index)).unwrap_or_else(|| CoverEntry {
                    track: track.clone(), artwork: None, attempts: 0, retry: now,
                });
                self.covers.push_back(entry);
                if self.covers.len() > 12 { self.covers.pop_front(); }
            }
            let item = self.covers.back_mut().unwrap();
            if item.artwork.is_none() && item.attempts < 3 && self.cover_job.is_none() && now >= item.retry {
                item.attempts += 1;
                item.retry = now + Duration::from_millis(1500);
                let key = track.clone();
                self.cover_job = Some((track.clone(), background(move || with_manager(|manager| {
                    let (_, props) = session_for(&manager, &key)?;
                    Ok(read_artwork(&props).ok().flatten())
                }).ok().flatten())));
            }
        }
        if detailed && self.caps_job.is_none() && self.checked.is_none_or(|at| at.elapsed() >= Duration::from_secs(5)) {
            let key = track.clone();
            self.caps_job = Some((track, background(move || with_manager(|manager| {
                let (session, _) = session_for(&manager, &key)?;
                let caps = read_capabilities(&session).map_err(|_| SESSION_ERROR.to_owned())?;
                Ok((session, caps))
            }))));
        }
        changed
    }

    fn finish_action(&mut self, current: Option<&Track>) -> bool {
        let Some(job) = &self.action_job else { return false; };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("播放控制连接失败".into()),
        };
        let job = self.action_job.take().unwrap();
        if current != Some(&job.track) { return false; }
        self.busy = false;
        if let Some(desired) = self.queued_playing.take() {
            // The active request is always a toggle when another toggle is queued.
            let applied = job.playing.map(|target| if result.is_ok() { target } else { !target });
            if applied == Some(desired) {
                self.playback_result = Some((desired, true));
            } else {
                self.start_action(job.track, Action::Toggle, Some(desired));
            }
        } else {
            self.playback_result = job.playing.map(|target| (target, result.is_ok()));
            if let Err(error) = result { self.feedback = error; }
        }
        true
    }

    pub fn run(&mut self, music: &MusicState, action: Action) -> bool {
        if !self.caps.allows(action) { return false; }
        let Some(track) = Track::current(music).filter(|key| Some(key) == self.track.as_ref()) else { return false; };
        let playing = (action == Action::Toggle).then_some(!music.playing);
        if let Some(job) = &self.action_job {
            if job.track != track || job.playing.is_none() || playing.is_none() { return false; }
            self.queued_playing = playing;
        } else {
            self.start_action(track, action, playing);
        }
        self.feedback.clear();
        true
    }

    fn start_action(&mut self, track: Track, action: Action, playing: Option<bool>) {
        self.busy = true;
        let cached = self.session.clone();
        let key = track.clone();
        let result = background(move || {
            let invoke = |session: &Session| {
                if !read_capabilities(session).is_ok_and(|caps| caps.allows(action)) {
                    return if matches!(action, Action::Seek(_)) { Ok(()) } else { Err("播放器不支持该操作".into()) };
                }
                if perform(session, action).unwrap_or(false) { return Ok(()); }
                Err(if matches!(action, Action::Seek(_)) { "未能调整播放进度" } else { "播放器未执行该操作" }.into())
            };
            if let Some(session) = cached {
                let _apartment = Apartment::new().map_err(|_| "无法连接 Windows 媒体控制".to_owned())?;
                invoke(&session)
            } else {
                with_manager(|manager| invoke(&session_for(&manager, &key)?.0))
            }
        });
        self.action_job = Some(ActionJob { track, playing, result });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapid_toggles_keep_the_latest_request_and_ignore_an_obsolete_failure() {
        let mut music = MusicState::default();
        music.active = true;
        music.title = "test track".into();
        let track = Track::current(&music).unwrap();
        let (reply, receiver) = mpsc::channel();
        let mut media = MusicMedia {
            track: Some(track.clone()),
            caps: Capabilities { toggle: true, ..Default::default() },
            busy: true,
            action_job: Some(ActionJob { track: track.clone(), playing: Some(false), result: receiver }),
            ..Default::default()
        };

        // Resume is still accepted while the pause call is in flight.
        assert!(media.run(&music, Action::Toggle));
        assert_eq!(media.queued_playing, Some(true));
        reply.send(Err("pause failed".into())).unwrap();
        assert!(media.finish_action(Some(&track)));
        assert_eq!(media.take_playback_result(), Some((true, true)));
        assert!(media.feedback.is_empty());
        assert!(!media.busy);
    }

    #[test]
    fn smtc_artwork_matches_normalized_title_and_rejects_a_different_song_or_artist() {
        let track = Track { player: Player::Netease, title: "サラマンドラ Ａ".into(), artist: "主唱 / 合唱".into() };
        assert!(matching_track(&track, "サラマンドラa", "主唱、合唱"));
        assert!(!matching_track(&track, "上一首", "主唱"));
        assert!(!matching_track(&track, "サラマンドラa", "别的歌手"));
        assert!(!matching_track(&track, "", ""));
        assert!(Player::from_app("Spotify.exe").is_some());
        assert!(Player::from_app("Chrome.exe").is_none());
    }

    #[test]
    fn media_sessions_skip_kazumi_and_keep_music_and_local_players() {
        assert_eq!(Player::from_app(r"C:\Apps\Kazumi\Kazumi.exe"), None);
        assert_eq!(Player::from_app("cloudmusic.exe"), Some(Player::Netease));
        assert_eq!(Player::from_app(r"C:\Kazumi\PotPlayerMini64.exe"), Some(Player::Local));
    }

    #[test]
    #[ignore = "requires a playing or paused Windows media session and thumbnail"]
    fn live_media_session_provides_artwork_and_reports_supported_controls() {
        let player = match std::env::var("WAKU_MUSIC_VERIFY_PLAYER").as_deref() {
            Ok("qqmusic-lyrics") => Player::Qq,
            _ => Player::Netease,
        };
        let (_, sample) = playback_samples([true, false]).into_iter()
            .find(|(source, _)| *source == player).expect("Windows media session for the selected player");
        let track = Track {
            player, title: sample["title"].as_str().unwrap().into(),
            artist: sample["artist"].as_str().unwrap_or("").into(),
        };
        with_manager(|manager| {
            let (session, properties) = session_for(&manager, &track)?;
            let artwork = read_artwork(&properties).unwrap().expect("Windows media session thumbnail");
            let caps = read_capabilities(&session).unwrap();
            println!("{}: {} | {}×{} | {:?}", player.label(), track.title,
                artwork.image.width(), artwork.image.height(), caps);
            assert!(caps.toggle, "playback toggle capability");
            if std::env::var("WAKU_MUSIC_VERIFY_PAUSE").as_deref() == Ok("1") {
                let playing = || session.GetPlaybackInfo().and_then(|info| info.PlaybackStatus()).ok() == Some(Status::Playing);
                if playing() {
                    assert!(perform(&session, Action::Toggle).unwrap(), "SMTC accepted the pause request");
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while playing() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(25)); }
                    assert!(!playing(), "the active session paused");
                    println!("SMTC pause verified");
                }
            }
            Ok(())
        }).unwrap();
    }

}
