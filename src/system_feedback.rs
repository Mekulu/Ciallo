use crate::activity_engine::ActivityTone;
pub(crate) mod audio;

use crate::activity_engine::{ActivityEngine, ActivityKind, Presentation, Priority};

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};
use windows::core::GUID;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::{IpHelper::*, WiFi::*};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};

#[derive(Default)]
pub struct AlertSoundCoalescer(Option<Instant>);

impl AlertSoundCoalescer {
    fn admit(&mut self, priority: Priority, now: Instant) -> bool {
        if priority == Priority::P2 || self.0.is_some_and(|last| now.duration_since(last) < Duration::from_millis(1200)) {
            return false;
        }
        self.0 = Some(now);
        true
    }

    pub fn play(&mut self, priority: Priority, now: Instant) {
        use windows::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONASTERISK, MB_ICONEXCLAMATION};
        if self.admit(priority, now) {
            let _ = unsafe { MessageBeep(if priority == Priority::P0 { MB_ICONEXCLAMATION } else { MB_ICONASTERISK }) };
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Network { Wired(String), Wifi(String), None }

unsafe fn ssid(guid: &GUID) -> String {
    let mut handle = HANDLE::default();
    if WlanOpenHandle(2, None, &mut 0, &mut handle) != 0 { return String::new(); }
    let mut data = std::ptr::null_mut();
    let mut size = 0;
    let result = WlanQueryInterface(handle, guid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
    let name = if result == 0 && !data.is_null() && size as usize >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
        let value = &(*(data.cast::<WLAN_CONNECTION_ATTRIBUTES>())).wlanAssociationAttributes.dot11Ssid;
        String::from_utf8_lossy(&value.ucSSID[..(value.uSSIDLength as usize).min(value.ucSSID.len())]).into_owned()
    } else { String::new() };
    if !data.is_null() { WlanFreeMemory(data); }
    let _ = WlanCloseHandle(handle, None);
    name
}

fn network() -> Option<Network> {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).0 != 0 || table.is_null() { return None; }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let active = rows.iter().filter(|row| row.OperStatus.0 == 1
            && row.InterfaceAndOperStatusFlags._bitfield & 0x07 == 1
            && row.MediaConnectState.0 == 1);
        let mut wired = None;
        let mut wifi = None;
        for row in active {
            let name = String::from_utf16_lossy(&row.Alias[..row.Alias.iter().position(|&v| v == 0).unwrap_or(row.Alias.len())]);
            if row.Type == 71 {
                wifi.get_or_insert(row.InterfaceGuid);
            } else if row.Type == 6 && row.PhysicalMediumType.0 != 10 {
                wired.get_or_insert(name);
            }
        }
        FreeMibTable(table.cast());
        Some(if let Some(name) = wired { Network::Wired(name) }
            else if let Some(guid) = wifi { Network::Wifi(ssid(&guid)) }
            else { Network::None })
    }
}

#[derive(Default, Clone)]
struct Snapshot {
    volume: Option<(u8, bool)>,
    brightness: Option<u8>,
    caps: Option<bool>,
    network: Option<Network>,
}

fn changed<T: PartialEq + Clone>(last: &mut Option<T>, value: Option<T>) -> Option<T> {
    let value = value?;
    let result = last.as_ref().is_some_and(|last| *last != value);
    *last = Some(value.clone());
    result.then_some(value)
}

impl Snapshot {
    fn apply(&mut self, mut current: Self, engine: &mut ActivityEngine) {
        let mut brief = |id, kind, title, summary, level| {
            crate::activity_sources::notice(engine, id, kind, Priority::P2, Presentation::Brief,
                title, summary, String::new(), ActivityTone::Info.marker(), level, 1.5);
        };
        if let Some((value, muted)) = changed(&mut self.volume, current.volume) {
            brief("system:volume", ActivityKind::Volume, "音量".into(),
                if muted { "已静音".into() } else { format!("{value}%") }, Some(if muted { 0.0 } else { value as f32 / 100.0 }));
        }
        if let Some(value) = changed(&mut self.brightness, current.brightness) {
            brief("system:brightness", ActivityKind::Brightness, "亮度".into(), format!("{value}%"), Some(value as f32 / 100.0));
        }
        if let Some(value) = changed(&mut self.caps, current.caps) {
            brief("system:caps", ActivityKind::CapsLock, "Caps Lock".into(),
                if value { "大写已开启".into() } else { "大写已关闭".into() }, None);
        }
        if let (Some(Network::Wifi(old)), Some(Network::Wifi(new))) = (&mut self.network, &mut current.network) {
            if new.is_empty() { new.clone_from(old); } else if old.is_empty() { old.clone_from(new); }
        }
        if let Some(value) = changed(&mut self.network, current.network) {
            let (title, name, offline) = match value {
                Network::Wired(name) => ("有线网络已连接", name, false),
                Network::Wifi(name) => ("Wi-Fi 已连接", name, false),
                Network::None => ("网络已断开", String::new(), true),
            };
            crate::activity_sources::notice(engine, "system:network", ActivityKind::Network,
                if offline { Priority::P1 } else { Priority::P2 },
                if offline { Presentation::Pending } else { Presentation::Brief },
                "网络".into(), title.into(), name,
                if offline { ActivityTone::Warning.marker() } else { ActivityTone::Charging.marker() }, None, 3.0);
        }
    }
}

const CURRENT_BRIGHTNESS: GUID = GUID::from_u128(0x8ffee2c6_2d01_46be_adb9_398add0bb4ff);
const POLICY_BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);
#[repr(C)]
struct BrightnessEvent { guid: GUID, size: u32, value: u32 }
#[repr(C)]
struct Callback {
    callback: unsafe extern "system" fn(*mut c_void, u32, *const BrightnessEvent) -> u32,
    context: *mut c_void,
}

#[link(name = "powrprof")]
extern "system" {
    fn PowerSettingRegisterNotification(guid: *const GUID, flags: u32, recipient: *const Callback, handle: *mut isize) -> u32;
    fn PowerSettingUnregisterNotification(handle: isize) -> u32;
}

struct Brightness { value: AtomicU32, worker: Thread }
unsafe extern "system" fn brightness_event(context: *mut c_void, kind: u32, event: *const BrightnessEvent) -> u32 {
    if kind == 0x8013 && !event.is_null() {
        let (guid, size) = ((*event).guid, (*event).size);
        if size >= 4 && matches!(guid, CURRENT_BRIGHTNESS | POLICY_BRIGHTNESS) && (*event).value <= 100 {
            let brightness = &*context.cast::<Brightness>();
            brightness.value.store((*event).value, Ordering::Relaxed);
            brightness.worker.unpark();
        }
    }
    0
}

pub struct Feedback {
    latest: Arc<Mutex<Snapshot>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    baseline: Snapshot,
}

impl Feedback {
    pub fn new(enabled: bool) -> Self {
        let latest = Arc::new(Mutex::new(Snapshot::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = enabled.then(|| {
            let latest = latest.clone();
            let stop = stop.clone();
            thread::spawn(move || {
                let _com = audio::Com::new();
                let mut volume = audio::Reader::new();
                let mut brightness = Brightness { value: AtomicU32::new(101), worker: thread::current() };
                let callback = Callback { callback: brightness_event, context: (&mut brightness as *mut Brightness).cast() };
                let handles = [CURRENT_BRIGHTNESS, POLICY_BRIGHTNESS].map(|guid| {
                    let mut handle = 0;
                    if unsafe { PowerSettingRegisterNotification(&guid, 2, &callback, &mut handle) } == 0 { handle } else { 0 }
                });
                let mut state = Snapshot::default();
                let mut network_at = Instant::now();
                let mut network_initialized = false;
                while !stop.load(Ordering::Relaxed) {
                    state.volume = volume.read();
                    let reading = brightness.value.load(Ordering::Relaxed);
                    state.brightness = (reading <= 100).then_some(reading as u8);
                    state.caps = Some(unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0);
                    if !network_initialized || network_at.elapsed() >= Duration::from_secs(1) {
                        network_initialized = true;
                        state.network = network();
                        network_at = Instant::now();
                    }
                    *latest.lock().unwrap() = state.clone();
                    thread::park_timeout(Duration::from_millis(200));
                }
                for handle in handles.into_iter().filter(|&h| h != 0) {
                    unsafe { PowerSettingUnregisterNotification(handle); }
                }
            })
        });
        Self { latest, stop, worker, baseline: Snapshot::default() }
    }

    pub fn audio_muted(&self) -> bool {
        self.baseline.volume.is_some_and(|(level, muted)| muted || level == 0)
    }

    pub fn sync(&mut self, engine: &mut ActivityEngine) {
        self.baseline.apply(self.latest.lock().unwrap().clone(), engine);
    }
}

impl Drop for Feedback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn establishes_each_baseline_and_recovers_network() {
        let mut engine = ActivityEngine::new();
        let mut baseline = Snapshot::default();
        let mut frame = Snapshot { volume: Some((35, false)), ..Default::default() };
        baseline.apply(frame.clone(), &mut engine);
        frame.brightness = Some(20);
        frame.caps = Some(false);
        frame.network = Some(Network::Wifi("Example".into()));
        baseline.apply(frame.clone(), &mut engine);
        assert!(engine.items.is_empty());
        frame = Snapshot { volume: Some((37, true)), brightness: Some(23), caps: Some(true), network: Some(Network::None) };
        baseline.apply(frame.clone(), &mut engine);
        assert_eq!(engine.items.len(), 4);
        assert_eq!(engine.get("system:network").unwrap().priority, Priority::P1);
        frame.network = Some(Network::Wired("Ethernet".into()));
        baseline.apply(frame, &mut engine);
        assert_eq!(engine.get("system:network").unwrap().presentation, Presentation::Brief);
    }

    #[test]
    fn only_p1_and_p0_sound_and_a_burst_sounds_once() {
        let mut sounds = AlertSoundCoalescer::default();
        let now = Instant::now();
        assert!(!sounds.admit(Priority::P2, now));
        assert!(sounds.admit(Priority::P1, now));
        assert!(!sounds.admit(Priority::P0, now + Duration::from_millis(1199)));
        assert!(sounds.admit(Priority::P0, now + Duration::from_millis(1200)));
    }
}
