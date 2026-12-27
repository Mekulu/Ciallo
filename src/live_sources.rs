use crate::music_source::{MusicPrefs, MusicReader, MusicState};
use crate::music_controls::MusicMedia;
use crate::music_visuals::MusicVisuals;
use crate::system_feedback::audio::Meter;
use crate::weather_api::{self, WeatherError};
use serde_json::Value;
use skia_safe::{images, AlphaType, ColorType, Data, Image, ImageInfo};
use crate::{pet_catalog::Catalog, pet_sprite::Sheet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceEntry {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub connected: Option<bool>,
    pub battery: Option<u32>,
    pub charging: Option<bool>,
    pub transport: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FocusRound {
    pub number: u32,
    pub minutes: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveTimer {
    pub run: u64,
    pub label: String,
    pub(crate) focus: Option<FocusRound>,
    pub is_break: bool,
    pub total_s: f32,
    pub remaining_s: f32,
    pub paused: bool,
    pub finished: bool,
}

pub(crate) fn timer_readout(seconds: u32) -> String {
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(crate) fn timer_duration(s: u32) -> String {
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, sec) => format!("{sec} 秒"),
        (0, min, 0) => format!("{min} 分钟"),
        (0, min, sec) => format!("{min} 分 {sec} 秒"),
        (h, 0, 0) => format!("{h} 小时"),
        (h, min, 0) => format!("{h} 小时 {min} 分"),
        _ => timer_readout(s),
    }
}

impl ActiveTimer {
    pub fn time_text(&self) -> String { timer_readout(self.remaining_s as u32) }

    pub fn phase_label(&self) -> &'static str {
        match (self.finished, self.paused, self.is_break, self.focus.is_some()) {
            (true, _, true, _) => "休息结束",
            (true, _, _, true) => "专注完成",
            (true, _, _, _) => "已结束",
            (_, true, true, _) => "休息暂停",
            (_, true, _, _) => "已暂停",
            (_, _, true, _) => "休息中",
            (_, _, _, true) => "专注中",
            _ => "计时中",
        }
    }

    pub(crate) fn can_skip_break(&self) -> bool {
        self.focus.is_some() && ((self.finished && !self.is_break) || (self.is_break && !self.finished))
    }

    pub(crate) fn display_time(&self) -> String {
        if self.finished { timer_readout(self.total_s as u32) } else { self.time_text() }
    }

    pub(crate) fn can_extend(&self, seconds: u32) -> bool {
        self.focus.is_none() && !self.finished && seconds > 0
            && seconds <= crate::config::timer::MAX_SECONDS.saturating_sub(self.total_s as u32)
    }

    pub(crate) fn ring_fraction(&self) -> f32 {
        if self.finished { 1.0 } else { (self.remaining_s / self.total_s.max(1.0)).clamp(0.0, 1.0) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HourlyWeather {
    pub hour_label: String,
    pub temp_c: f32,
    pub weather_code: i64,
    pub is_day: bool,
    pub precip_prob: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DailyWeather {
    pub day_label: String,
    pub weather_code: i64,
    pub low_c: i32,
    pub high_c: i32,
    pub precip_prob: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherState {
    pub loaded: bool,
    pub city: String,
    pub temp_c: i32,
    pub low_c: i32,
    pub high_c: i32,
    pub condition: String,
    pub weather_code: i64,
    pub is_day: bool,
    pub feels_like_c: Option<i32>,
    pub humidity_pct: Option<u8>,
    pub wind_kmh: Option<f32>,
    pub error: Option<WeatherError>,
    pub hourly: Vec<HourlyWeather>,
    pub daily: Vec<DailyWeather>,
    pub hourly_temps: Vec<f32>,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            loaded: false,
            city: "昆明".into(),
            temp_c: 0,
            low_c: 0,
            high_c: 0,
            condition: String::new(),
            weather_code: -1,
            is_day: true,
            feels_like_c: None,
            humidity_pct: None,
            wind_kmh: None,
            error: None,
            hourly: Vec::new(),
            daily: Vec::new(),
            hourly_temps: Vec::new(),
        }
    }
}

/// 真实实时数据源中心：
/// - 桌宠真实头像解码（读取 multi-data/pets/<pet>/spritesheet.webp）
/// - 真实音乐播放与 LRC 歌词同步（netease-lyrics / qqmusic-lyrics / local-lyrics）
/// - 真实蓝牙与 2.4G 外设电量（device-battery/snapshot.js）
/// - 邮件未读数（原生邮件引擎快照）
/// - 真实 Open-Meteo 天气与温度折线（异步后台刷新）
/// - 真实专注/倒计时计时引擎
pub struct LiveSources {
    multi_data: Option<PathBuf>,
    program_dir: PathBuf,
    pub pet_id: String,
    pub pets: Catalog,
    pub user_plugins: crate::user_plugins::UserPlugins,
    pub pet_avatar: Option<Image>,
    pub desktop_pet: Option<Sheet>,
    pet_sheet_requested: bool,

    pub music: MusicState,
    pub music_media: MusicMedia,
    pub music_visuals: MusicVisuals,
    pub music_meter: Meter,
    music_reader: MusicReader,
    pub devices: Vec<DeviceEntry>,
    pub device_snapshot_ready: bool,
    pub mail_unread: usize,
    pub weather: WeatherState,
    pub timer: Option<ActiveTimer>,
    pomodoro: Option<ActiveTimer>,
    // The public timer snapshot changes only when its displayed second or phase changes.
    timer_seconds_left: [f64; 2],
    next_timer_run: u64,

    weather_at: String,
    weather_enabled: bool,
    weather_rx: Option<Receiver<Result<WeatherState, WeatherError>>>,
    last_music_poll: Instant,
    last_device_poll: Instant,
    device_reader: Option<std::process::Child>,
    device_dir: Option<PathBuf>,
    device_enabled: bool,
    device_started: Option<Instant>,
    last_weather_poll: Instant,
}

impl LiveSources {
    pub fn new(paths: &crate::config::DataPaths, run_readers: bool, pet_id: &str, weather_city: &str, weather_at: &str) -> Self {
        let city = if weather_city.trim().is_empty() {
            "昆明".to_string()
        } else {
            weather_city.trim().to_string()
        };
        let at = if weather_at.trim().is_empty() {
            "25.0389,102.7183".to_string()
        } else {
            weather_at.trim().to_string()
        };
        let native_dir = run_readers.then(|| paths.native_dir.clone());
        let mut me = Self {
            multi_data: paths.legacy_multi_data.clone(),
            program_dir: paths.program_dir.clone(),
            pet_id: pet_id.to_string(),
            pets: Catalog::with_bundled(paths.native_dir.join("pets"), paths.bundled_pets.clone()),
            user_plugins: crate::user_plugins::UserPlugins::new(paths.user_plugins.clone()),
            pet_avatar: None,
            desktop_pet: None,
            pet_sheet_requested: false,
            music: MusicState::default(),
            music_media: MusicMedia::default(),
            music_visuals: MusicVisuals::default(),
            music_meter: Meter::default(),
            music_reader: MusicReader::new(paths.program_dir.clone(), native_dir.clone()),
            device_reader: None,
            device_dir: native_dir.map(|p| p.join("builtin-plugins/device-battery")),
            device_enabled: false,
            device_started: None,
            devices: Vec::new(),
            device_snapshot_ready: false,
            mail_unread: 0,
            weather: WeatherState {
                city,
                ..Default::default()
            },
            timer: None,
            pomodoro: None,
            timer_seconds_left: [0.0; 2],
            next_timer_run: 1,
            weather_at: at,
            weather_enabled: false,
            weather_rx: None,
            last_music_poll: Instant::now() - Duration::from_secs(10),
            last_device_poll: Instant::now() - Duration::from_secs(10),
            last_weather_poll: Instant::now() - Duration::from_secs(700),
        };
        me.load_pet_avatar(pet_id);
        me
    }

    pub fn load_pet_avatar(&mut self, pet_id: &str) {
        self.pet_id = pet_id.to_string();
        self.sync_pet_sheet(false);
        self.pet_avatar = self.pets.get(pet_id).and_then(|pet| pet.thumbnail()).cloned().or_else(|| {
            let bytes = std::fs::read(self.multi_data.as_ref()?.join("icon.png")).ok()?;
            images::deferred_from_encoded_data(Data::new_copy(&bytes), None)
        });
    }

    pub fn sync_pet_sheet(&mut self, requested: bool) {
        if self.pet_sheet_requested == requested { return; }
        self.pet_sheet_requested = requested;
        self.desktop_pet = requested.then(|| self.pets.get(&self.pet_id)?.sheet()).flatten();
    }

    pub fn run_music_action(&mut self, action: crate::music_controls::Action) {
        use crate::music_controls::Action;
        if self.music_media.run(&self.music, action) {
            match action {
                Action::Toggle => self.music_reader.toggle_playback(&mut self.music),
                Action::Seek(_) => self.music_reader.explicit_seek(),
                Action::Next | Action::Previous => {}
            }
        }
    }

    pub fn tick_music_media(&mut self, artwork_visible: bool, detailed: bool) -> bool {
        let mut changed = self.music_media.tick(&self.music, artwork_visible, detailed);
        if let Some((playing, applied)) = self.music_media.take_playback_result() {
            changed |= self.music_reader.playback_finished(&mut self.music, playing, applied);
        }
        changed
    }

    pub fn configure_music(&mut self, prefs: MusicPrefs) {
        if self.music_reader.configure(prefs) {
            self.last_music_poll = Instant::now();
            self.poll_music();
        }
    }

    pub fn tick(&mut self, dt: f32) {
        if self.last_music_poll.elapsed() >= Duration::from_millis(800) {
            self.last_music_poll = Instant::now();
            self.poll_music();
        } else {
            self.music_reader.tick(&mut self.music);
        }

        if self.last_device_poll.elapsed() >= Duration::from_millis(500) {
            self.last_device_poll = Instant::now();
            self.poll_devices();
        }

        if let Some(rx) = &self.weather_rx {
            match rx.try_recv() {
                Ok(result) => self.accept_weather(result),
                Err(mpsc::TryRecvError::Disconnected) => self.accept_weather(Err(WeatherError::Network)),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let refresh_secs = if self.weather.error.is_some() { 30 } else { 600 };
        if self.weather_enabled && self.weather_rx.is_none() && self.last_weather_poll.elapsed() >= Duration::from_secs(refresh_secs) {
            self.spawn_weather_fetch();
        }

        self.advance_timers(dt);
    }

    pub(crate) fn advance_timers(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 { return; }
        for (slot, remaining) in [&mut self.timer, &mut self.pomodoro].into_iter().zip(&mut self.timer_seconds_left) {
            let Some(timer) = slot.as_mut().filter(|timer| !timer.paused && !timer.finished) else { continue };
            *remaining = (*remaining - f64::from(dt)).max(0.0);
            timer.remaining_s = remaining.ceil() as f32;
            timer.finished = *remaining == 0.0;
        }
    }

    pub fn timer_for(&self, pomodoro: bool) -> Option<&ActiveTimer> {
        if pomodoro { self.pomodoro.as_ref() } else { self.timer.as_ref() }
    }

    pub(crate) fn countdown_elapsed(&self) -> f32 {
        self.timer.as_ref().map_or(0.0, |t| (f64::from(t.total_s) - self.timer_seconds_left[0]) as f32)
    }

    fn timer_slot(&mut self, pomodoro: bool) -> &mut Option<ActiveTimer> {
        if pomodoro { &mut self.pomodoro } else { &mut self.timer }
    }

    fn start_timer(&mut self, seconds: u32, label: String, focus: Option<FocusRound>, is_break: bool) {
        let is_pomodoro = focus.is_some();
        let run = self.next_timer_run;
        self.next_timer_run = run.wrapping_add(1).max(1);
        self.timer_seconds_left[usize::from(is_pomodoro)] = f64::from(seconds);
        *self.timer_slot(is_pomodoro) = Some(ActiveTimer {
            run,
            label,
            focus,
            is_break,
            total_s: seconds as f32,
            remaining_s: seconds as f32,
            paused: false,
            finished: false,
        });
    }

    pub fn start_pomodoro(&mut self, minutes: u32) {
        let minutes = minutes.clamp(1, crate::config::timer::MAX_SECONDS / 60);
        self.start_focus_round(FocusRound { number: 1, minutes });
    }

    fn start_focus_round(&mut self, round: FocusRound) {
        let label = format!("第 {} 轮专注 · {} 分钟", round.number, round.minutes);
        self.start_timer(round.minutes * 60, label, Some(round), false);
    }

    pub fn start_break(&mut self, minutes: u32) {
        let Some(t) = self.pomodoro.as_ref().filter(|t| t.finished && !t.is_break) else { return };
        let minutes = minutes.clamp(1, crate::config::timer::MAX_SECONDS / 60);
        self.start_timer(minutes * 60, format!("休息 · {minutes} 分钟"), t.focus, true);
    }

    pub(crate) fn next_focus_round(&mut self) {
        let Some(t) = self.pomodoro.as_ref().filter(|t| t.finished || t.is_break) else { return };
        if let Some(mut round) = t.focus {
            round.number = round.number.saturating_add(1);
            self.start_focus_round(round);
        }
    }

    pub fn start_countdown(&mut self, secs: u32, label: impl Into<String>) {
        self.start_timer(secs.clamp(10, crate::config::timer::MAX_SECONDS), label.into(), None, false);
    }

    pub(crate) fn extend_countdown(&mut self, run: u64, seconds: u32) {
        let Some(t) = self.timer.as_mut().filter(|t| t.run == run && t.can_extend(seconds)) else { return };
        // Keep both the fractional time and elapsed animation phase, even while paused.
        self.timer_seconds_left[0] += f64::from(seconds);
        t.total_s += seconds as f32;
        t.remaining_s = self.timer_seconds_left[0].ceil() as f32;
    }

    pub fn toggle_timer_pause_for(&mut self, pomodoro: bool) {
        if let Some(timer) = self.timer_slot(pomodoro).as_mut().filter(|timer| !timer.finished) {
            timer.paused = !timer.paused;
        }
    }

    pub fn cancel_timer_for(&mut self, pomodoro: bool) {
        *self.timer_slot(pomodoro) = None;
    }

    pub fn toggle_timer_pause(&mut self) { self.toggle_timer_pause_for(false); }

    pub fn connected_devices(&self) -> Vec<&DeviceEntry> {
        self.devices.iter().filter(|d| d.connected == Some(true)).collect()
    }

    pub fn charging_device(&self) -> Option<&DeviceEntry> {
        self.devices.iter().find(|d| d.connected == Some(true) && d.charging == Some(true))
    }

    pub fn media_play_pause(&self) {
        send_media_key(VK_MEDIA_PLAY_PAUSE);
    }

    pub fn media_next(&self) {
        send_media_key(VK_MEDIA_NEXT_TRACK);
    }

    pub fn media_prev(&self) {
        send_media_key(VK_MEDIA_PREV_TRACK);
    }

    pub fn wait_initial_weather(&mut self, timeout_ms: u64) {
        if let Some(rx) = &self.weather_rx {
            match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
                Ok(result) => self.accept_weather(result),
                Err(mpsc::RecvTimeoutError::Disconnected) => self.accept_weather(Err(WeatherError::Network)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn accept_weather(&mut self, result: Result<WeatherState, WeatherError>) {
        self.weather_rx = None;
        self.last_weather_poll = Instant::now();
        match result {
            Ok(weather) => self.weather = weather,
            Err(error) => self.weather.error = Some(error),
        }
    }

    pub fn weather_loading(&self) -> bool {
        self.weather_rx.is_some()
    }

    pub fn set_weather_enabled(&mut self, enabled: bool) {
        if self.weather_enabled == enabled { return; }
        self.weather_enabled = enabled;
        // A late reply from an earlier session must never replace the new forecast.
        self.weather_rx = None;
        if enabled { self.spawn_weather_fetch(); }
    }

    pub fn refresh_weather(&mut self) {
        if !self.weather_loading() { self.spawn_weather_fetch(); }
    }

    pub fn configure_weather(&mut self, city: &str, at: &str) {
        let city = if city.trim().is_empty() { "昆明" } else { city.trim() };
        let at = if at.trim().is_empty() { "25.0389,102.7183" } else { at.trim() };
        if self.weather.city == city && self.weather_at == at { return; }
        self.weather = WeatherState { city: city.into(), ..Default::default() };
        self.weather_at = at.into();
        self.spawn_weather_fetch();
    }

    fn spawn_weather_fetch(&mut self) {
        if !self.weather_enabled { return; }
        self.last_weather_poll = Instant::now();
        let city = self.weather.city.clone();
        let at = self.weather_at.clone();
        let (tx, rx) = mpsc::channel();
        self.weather_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(fetch_open_meteo(&city, &at));
        });
    }

    pub fn configure_devices(&mut self, enabled: bool) {
        let enabled = enabled && self.device_dir.is_some();
        if self.device_enabled == enabled { return; }
        self.device_enabled = enabled;
        if enabled {
            self.poll_devices();
        } else {
            self.stop_device_reader();
            self.devices.clear();
            self.device_snapshot_ready = false;
        }
    }

    fn stop_device_reader(&mut self) {
        if let Some(mut child) = self.device_reader.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.device_started = None;
    }

    fn poll_devices(&mut self) {
        use std::os::windows::process::CommandExt;
        if !self.device_enabled { return; }
        self.device_snapshot_ready = false;
        let plugin = "builtin-plugins/device-battery";
        let shared = self.multi_data.as_ref().map(|root| root.join(plugin).join("snapshot.js"));
        let age = |path: &std::path::Path| {
            path.metadata().ok()?.modified().ok()?.elapsed().ok()
        };
        let path = if let Some(shared) = shared.filter(|path| age(path).is_some_and(|age| age <= Duration::from_secs(25))) {
            self.stop_device_reader();
            shared
        } else {
            let Some(dir) = &self.device_dir else { return };
            let path = dir.join("snapshot.js");
            let alive = self.device_reader.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)));
            if !alive {
                let source = std::iter::once(self.program_dir.as_path())
                    .chain(self.multi_data.as_deref().and_then(std::path::Path::parent))
                    .find(|root| root.join("runtime/pythonw.exe").is_file() && root.join(plugin).join("reader.py").is_file());
                let Some(source) = source else { return; };
                if std::fs::create_dir_all(dir).is_err() { return; }
                self.device_reader = std::process::Command::new(source.join("runtime/pythonw.exe"))
                    .env("PYTHONDONTWRITEBYTECODE", "1")
                    .arg("-B").arg(source.join(plugin).join("reader.py"))
                    .arg("--plugin-dir").arg(dir).current_dir(dir).creation_flags(0x08000000).spawn().ok();
                self.device_started = self.device_reader.as_ref().map(|_| Instant::now());
                return;
            }
            if !age(&path).is_some_and(|age| age <= Duration::from_secs(25)
                && self.device_started.is_some_and(|start| age <= start.elapsed())) {
                return;
            }
            path
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        let Some(v) = extract_jsonp_value(&raw) else {
            return;
        };
        let Some(arr) = v.get("devices").and_then(|d| d.as_array()) else {
            return;
        };
        if arr.is_empty() && (v["incomplete"] == true || v["error"].is_string()) { return; }
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let name = item
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }
            let kind = device_kind(item["kind"].as_str(), &name).to_string();
            let connected = item
                .get("connected")
                .and_then(|b| b.as_bool());
            let battery = item
                .get("battery")
                .and_then(|n| n.as_u64())
                .filter(|&n| n <= 100).map(|n| n as u32);
            let charging = item
                .get("charging")
                .and_then(|b| b.as_bool());
            let transport = item
                .get("transport")
                .and_then(|s| s.as_str())
                .unwrap_or("蓝牙")
                .to_string();
            out.push(DeviceEntry {
                id: item["id"].as_str().unwrap_or("").into(),
                name,
                kind,
                connected,
                battery,
                charging,
                transport,
            });
        }
        self.devices = out;
        self.device_snapshot_ready = true;
    }

    fn poll_music(&mut self) {
        self.music_reader.poll(self.multi_data.as_deref(), &mut self.music);
    }
}

fn extract_jsonp_value(raw: &str) -> Option<Value> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str(&raw[start..=end]).ok()
}

pub(crate) fn device_kind<'a>(kind: Option<&'a str>, name: &str) -> &'a str {
    if let Some(kind) = kind.map(str::trim) {
        match kind.to_ascii_lowercase().as_str() {
            "headset" | "headphone" | "headphones" => return "headphones",
            "" | "battery" | "unknown" | "generic" => {}
            _ => return kind,
        }
    }
    let name = name.to_ascii_lowercase();
    let word = |keyword| name.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == keyword);
    for (kind, terms) in [
        ("mouse", &["mouse", "viper", "vgn", "vxe", "atk", "mx master", "g pro"][..]),
        ("keyboard", &["keyboard", "keychron", "hhkb", "qwertykeys", "qk 80", "qk80", "键盘"][..]),
        ("earbuds", &["airpods", "buds", "freebuds", "earbud", "earphone"][..]),
        ("headphones", &["headset", "headphone", "wh-", "hyperx 飓风", "hyperx cloud", "头戴"][..]),
        ("gamepad", &["xbox", "dualsense", "controller", "gamepad"][..]),
        ("stylus", &["pencil", "stylus"][..]),
        ("watch", &["watch"][..]),
        ("phone", &["iphone"][..]),
        ("speaker", &["speaker"][..]),
    ] {
        if terms.iter().any(|term| name.contains(term)) { return kind; }
    }
    if word("ear") { "earbuds" }
    else if word("pen") { "stylus" }
    else if word("phone") || name.contains("smartphone") { "phone" }
    else if word("akg") || name.contains("sony") || name.contains("bose") { "headphones" }
    else { "battery" }
}

fn fetch_open_meteo(city: &str, at: &str) -> Result<WeatherState, WeatherError> {
    let (lat, lon) = at.split_once(',').ok_or(WeatherError::InvalidData)?;
    let lat: f64 = lat.trim().parse().map_err(|_| WeatherError::InvalidData)?;
    let lon: f64 = lon.trim().parse().map_err(|_| WeatherError::InvalidData)?;
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability,is_day&daily=weather_code,temperature_2m_min,temperature_2m_max,precipitation_probability_max&timezone=auto&forecast_days=5"
    );
    let data = weather_api::get_json(&url)?;
    parse_weather(city, &data).ok_or(WeatherError::InvalidData)
}

fn parse_weather(city: &str, response: &Value) -> Option<WeatherState> {
    let current = &response["current"];
    let timestamp = current["time"].as_str()?;
    let local_date = timestamp.get(..10)?;
    let local_hour = format!("{}:00", timestamp.get(..13)?);
    let weather_code = current["weather_code"].as_i64().unwrap_or(-1);
    let is_day = current["is_day"].as_u64().unwrap_or(1) == 1;
    let temp_c = current["temperature_2m"].as_f64()?.round() as i32;
    let percentage = |v: &Value| v.as_f64().map(|n| n.round().clamp(0.0, 100.0) as u8);
    let chance = |v: &Value| percentage(v).unwrap_or(0);
    let forecast = &response["hourly"];
    let mut hourly = Vec::new();
    if let Some(times) = forecast["time"].as_array() {
        if let Some(start) = times.iter().position(|time| time.as_str() == Some(local_hour.as_str())) {
            for (i, time) in times.iter().enumerate().skip(start).take(12) {
                let Some(hour) = time.as_str().and_then(|time| time.get(11..13))
                    .and_then(|s| s.parse::<u8>().ok()) else { break; };
                let Some(temp) = forecast["temperature_2m"][i].as_f64() else { break; };
                hourly.push(HourlyWeather {
                    hour_label: if i == start { "现在".into() } else { format!("{hour}时") },
                    temp_c: temp as f32,
                    weather_code: forecast["weather_code"][i].as_i64().unwrap_or(-1),
                    is_day: if i == start { is_day } else { forecast["is_day"][i].as_u64().map_or(is_day, |day| day == 1) },
                    precip_prob: chance(&forecast["precipitation_probability"][i]),
                });
            }
        }
    }
    let forecast = &response["daily"];
    let daily: Vec<_> = forecast["time"].as_array().into_iter().flatten().enumerate()
        .filter_map(|(i, date)| Some((i, date.as_str()?)))
        .skip_while(|(_, date)| *date < local_date)
        .take(5)
        .enumerate()
        .filter_map(|(offset, (i, date))| Some(DailyWeather {
            day_label: match offset {
                0 if date == local_date => "今天".into(),
                1 => "明天".into(),
                _ => weekday_label(date).unwrap_or(date).into(),
            },
            weather_code: forecast["weather_code"][i].as_i64().unwrap_or(-1),
            low_c: forecast["temperature_2m_min"][i].as_f64()?.round() as i32,
            high_c: forecast["temperature_2m_max"][i].as_f64()?.round() as i32,
            precip_prob: chance(&forecast["precipitation_probability_max"][i]),
        }))
        .collect();
    let today = daily.first().filter(|day| day.day_label == "今天");
    Some(WeatherState {
        loaded: true,
        city: city.to_string(),
        temp_c,
        low_c: today.map_or(temp_c, |day| day.low_c),
        high_c: today.map_or(temp_c, |day| day.high_c),
        condition: wmo_code_zh(weather_code).into(),
        weather_code,
        is_day,
        feels_like_c: current["apparent_temperature"].as_f64().map(|n| n.round() as i32),
        humidity_pct: percentage(&current["relative_humidity_2m"]),
        wind_kmh: current["wind_speed_10m"].as_f64().map(|n| n as f32),
        error: None,
        hourly_temps: hourly.iter().map(|hour| hour.temp_c).collect(),
        hourly,
        daily,
    })
}

fn weekday_label(date: &str) -> Option<&'static str> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    let date = SYSTEMTIME {
        wYear: year.parse().ok()?, wMonth: month.parse().ok()?, wDay: day.parse().ok()?,
        ..Default::default()
    };
    let mut file_time = FILETIME::default();
    let mut day = SYSTEMTIME::default();
    unsafe {
        SystemTimeToFileTime(&date, &mut file_time).ok()?;
        FileTimeToSystemTime(&file_time, &mut day).ok()?;
    }
    ["周日", "周一", "周二", "周三", "周四", "周五", "周六"].get(day.wDayOfWeek as usize).copied()
}

pub(crate) fn wmo_code_zh(code: i64) -> &'static str {
    match code {
        0 => "晴",
        1 | 2 => "多云",
        3 => "阴",
        45 | 48 => "雾",
        51..=57 => "毛毛雨",
        61..=67 | 80..=82 => "雨",
        71..=77 | 85 | 86 => "雪",
        95..=99 => "雷阵雨",
        _ => "天气待更新",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_preview_does_not_start_or_retry_weather() {
        let paths = crate::config::DataPaths::discover();
        let mut live = LiveSources::new(&paths, false, "", "A", "invalid");
        assert!(!live.weather_loading());
        live.configure_weather("B", "invalid");
        live.refresh_weather();
        assert!(!live.weather_loading());
        live.set_weather_enabled(true);
        assert!(live.weather_loading());
        live.set_weather_enabled(false);
        assert!(!live.weather_loading());
        live.last_weather_poll = Instant::now() - Duration::from_secs(700);
        live.tick(0.016);
        assert!(!live.weather_loading());
    }
    use serde_json::json;

    #[test]
    fn missing_device_kind_uses_name_or_generic_battery() {
        for (source, name, expected) in [
            (None, "Unknown accessory", "battery"),
            (None, "Razer VIPER", "mouse"),
            (None, "AKG N9 Hybrid", "headphones"),
            (Some("battery"), "AKG N9 Hybrid", "headphones"),
            (None, "HyperX 飓风3", "headphones"),
            (None, "QK 80mk2", "keyboard"),
            (Some("battery"), "Keychron K3", "keyboard"),
            (None, "HUAWEI FreeBuds", "earbuds"),
            (Some("battery"), "Wireless Earphone", "earbuds"),
            (None, "Sony WH-1000XM5", "headphones"),
            (None, "DualSense", "gamepad"),
            (None, "Surface Pen", "stylus"),
            (None, "Apple Watch", "watch"),
            (None, "iPhone 16", "phone"),
            (None, "Bose Speaker", "speaker"),
            (Some("gamepad"), "Unknown accessory", "gamepad"),
        ] {
            assert_eq!(device_kind(source, name), expected, "{name}");
        }
    }

    #[test]
    fn missing_optional_metrics_still_show_current_temperature() {
        let data = json!({"current": {
            "time": "2026-11-30T10:00", "temperature_2m": 10.2,
            "relative_humidity_2m": 51.4, "weather_code": null
        }});
        let weather = parse_weather("昆明", &data).unwrap();
        assert!(weather.loaded);
        assert_eq!(weather.temp_c, 10);
        assert_eq!(weather.humidity_pct, Some(51));
        assert_eq!(weather.feels_like_c, None);
        assert_eq!(weather.wind_kmh, None);
        assert_eq!(weather.weather_code, -1);
    }

    #[test]
    fn forecast_aligns_to_city_time_and_crosses_midnight() {
        let dates = ["2026-11-29", "2026-11-30", "2026-12-01", "2026-12-02", "2026-12-03"];
        let times: Vec<_> = dates[..2].iter().flat_map(|date|
            (0..24).map(move |h| format!("{date}T{h:02}:00"))).collect();
        let response = json!({
            "current": {
                "time": "2026-11-29T23:45", "temperature_2m": 13.6,
                "weather_code": 0, "is_day": 0, "apparent_temperature": 11.8,
                "relative_humidity_2m": 73, "wind_speed_10m": 11.5
            },
            "hourly": {
                "time": times, "temperature_2m": (0..48).collect::<Vec<_>>(),
                "weather_code": vec![2; 48], "precipitation_probability": vec![35; 48],
                "is_day": (0..48).map(|i| u8::from((7..19).contains(&(i % 24)))).collect::<Vec<_>>()
            },
            "daily": {
                "time": dates, "weather_code": [0, 3, 61, 71, 95],
                "temperature_2m_min": [8, 6, 7, 5, 9], "temperature_2m_max": [21, 19, 17, 15, 20],
                "precipitation_probability_max": [0, 15, 70, 90, 60]
            }
        });
        let weather = parse_weather("昆明", &response).unwrap();
        assert_eq!((weather.temp_c, weather.feels_like_c, weather.humidity_pct, weather.wind_kmh), (14, Some(12), Some(73), Some(11.5)));
        assert!(!weather.is_day);
        assert_eq!(weather.hourly.len(), 12);
        assert_eq!(weather.hourly[0].hour_label, "现在");
        assert_eq!(weather.hourly[1].hour_label, "0时");
        assert!(!weather.hourly[1].is_day);
        assert!(weather.hourly[8].is_day);
        assert_eq!(weather.hourly[1].precip_prob, 35);
        assert_eq!(weather.hourly_temps, (23..35).map(|h| h as f32).collect::<Vec<_>>());
        assert_eq!(weather.daily.iter().map(|d| d.day_label.as_str()).collect::<Vec<_>>(),
            ["今天", "明天", "周二", "周三", "周四"]);
        assert_eq!((weather.low_c, weather.high_c), (8, 21));
        assert_eq!(weather.daily[2].weather_code, 61);
        assert_eq!(weather.daily[2].precip_prob, 70);
    }
}

pub(crate) fn decode_image_via_wic(path: &Path, dimensions: (i32, i32)) -> Option<Image> {
    let wide: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut w = 0u32;
        let mut h = 0u32;
        frame.GetSize(&mut w, &mut h).ok()?;
        if (w as i32, h as i32) != dimensions {
            return None;
        }
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let stride = (w as usize) * 4;
        let mut buf = vec![0u8; stride * (h as usize)];
        converter
            .CopyPixels(std::ptr::null(), stride as u32, &mut buf)
            .ok()?;
        let info = ImageInfo::new(
            (w as i32, h as i32),
            ColorType::BGRA8888,
            AlphaType::Premul,
            None,
        );
        images::raster_from_data(&info, Data::new_copy(&buf), stride)
    }
}

fn send_media_key(vk: VIRTUAL_KEY) {
    let mk = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [mk(false), mk(true)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

impl Drop for LiveSources {
    fn drop(&mut self) { self.stop_device_reader(); }
}

impl DeviceEntry {
    pub fn key(&self) -> &str {
        if self.id.is_empty() { &self.name } else { &self.id }
    }
}
