use crate::proc_monitor::{ProcessIconCache, ProcessSampler, ProcessUsage};
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const CPU_TEMPERATURE_FRESH: Duration = Duration::from_secs(8);

/// 硬件与传感器实时数据（PDH GPU 占用/显存/磁盘读写 + 每核 CPU/主频/进程排行 + NVMe SMART + /hw 传感器）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HardwareSnapshot {
    pub gpu_pct: Option<u32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_vram_used_gb: Option<f32>,
    pub gpu_vram_total_gb: Option<f32>,
    pub gpu_name: Option<String>,
    pub cpu_temp_c: Option<f32>,
    pub cpu_temp_critical_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub cpu_freq_ghz: Option<f32>,
    pub logical_cores: u32,
    pub core_loads: Vec<f32>,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub disk_active_pct: u32,
    pub processes: Vec<ProcessUsage>,
    pub proc_revision: u64,
    pub nvme_alerts: Vec<NvmeCriticalAlert>,
    pub nvme_readings: Vec<String>,
    pub disk_temps: Vec<(String, i16, Option<i16>)>, // (model, temp_c, critical_c)
    pub readers: Vec<ReaderStatus>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NvmeCriticalAlert {
    pub drive_id: String,
    pub model: String,
    pub critical_warning: u8,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReaderStatus {
    pub id: String,
    pub name: String,
    pub running: bool,
    pub pid: Option<u32>,
}

#[derive(Default)]
struct SensorState {
    snapshot: HardwareSnapshot,
    cpu_temperature_at: Option<Instant>,
    hw_gpu_temperature_at: Option<Instant>,
}

struct WakeSignal {
    active: AtomicBool,
    lock: Mutex<bool>,
    cv: Condvar,
}

impl WakeSignal {
    fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            lock: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    fn set_active(&self, active: bool) {
        let prev = self.active.swap(active, Ordering::AcqRel);
        if active && !prev {
            if let Ok(mut woken) = self.lock.lock() {
                *woken = true;
                self.cv.notify_one();
            }
        }
    }

    fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    fn wait_timeout(&self, dur: Duration) {
        if let Ok(mut woken) = self.lock.lock() {
            if !*woken {
                let (mut guard, _) = self.cv.wait_timeout(woken, dur).unwrap();
                *guard = false;
            } else {
                *woken = false;
            }
        } else {
            std::thread::sleep(dur);
        }
    }
}

#[derive(Clone)]
pub struct HardwareSensors {
    inner: Arc<Mutex<SensorState>>,
    icons: ProcessIconCache,
    wake: Arc<WakeSignal>,
}

impl HardwareSensors {
    pub fn start(legacy_multi_data: Option<PathBuf>) -> Self {
        let inner = Arc::new(Mutex::new(SensorState::default()));
        let icons = ProcessIconCache::default();
        let wake = Arc::new(WakeSignal::new());
        let bg = inner.clone();
        let bg_icons = icons.clone();
        let bg_wake = wake.clone();
        std::thread::Builder::new()
            .name("waku-hw-sensors".into())
            .spawn(move || sensor_loop(bg, legacy_multi_data, bg_icons, bg_wake))
            .ok();
        Self { inner, icons, wake }
    }

    pub fn snapshot(&self) -> HardwareSnapshot {
        let state = self.inner.lock().unwrap();
        let mut snapshot = state.snapshot.clone();
        if !state.cpu_temperature_at.is_some_and(|at| at.elapsed() < CPU_TEMPERATURE_FRESH) {
            snapshot.cpu_temp_c = None;
            snapshot.cpu_temp_critical_c = None;
        }
        snapshot
    }

    /// 通知后台线程当前性能监控详情页是否打开（打开时立即唤醒并 1.2s 高频更新进程榜，关闭时零进程开销）
    pub fn set_process_sampling(&self, active: bool) {
        self.wake.set_active(active);
    }

    /// 返回线程安全的进程 48×48 BGRA 图标缓存句柄（供 UI 线程按需转 Skia Image）
    pub fn icon_cache(&self) -> ProcessIconCache {
        self.icons.clone()
    }

    /// 接收本地传感器辅助进程（`POST /hw`）上报的真实 CPU/GPU 温度与功耗
    pub fn accept_hw_payload(&self, body: &Value) -> bool {
        let mut state = self.inner.lock().unwrap();
        let st = &mut state.snapshot;
        let mut accepted = false;
        let mut temperature = None;
        let mut gpu_temp = None;
        if let Some(arr) = body["readings"].as_array() {
            for r in arr {
                let id = r["id"].as_str().unwrap_or("");
                if let Some(val) = r["value"].as_f64() {
                    if id == "/cpu/0/temperature/0" {
                        temperature = Some(val as f32);
                        st.cpu_temp_critical_c = None;
                        accepted = true;
                    } else if id == "/cpu/0/power/0" {
                        st.cpu_power_w = Some(val as f32);
                        accepted = true;
                    } else if id.starts_with("/gpu/") && id.contains("/temperature/") {
                        gpu_temp = Some(val as f32);
                        accepted = true;
                    }
                    if let Some(crit) = r["critical"].as_f64() {
                        if id == "/cpu/0/temperature/0" && crit > 50.0 {
                            st.cpu_temp_critical_c = Some(crit as f32);
                        }
                    }
                }
            }
        }
        if let Some(t) = body["cpuTemp"].as_f64() {
            temperature = Some(t as f32);
            st.cpu_temp_critical_c = None;
            accepted = true;
        }
        if let Some(c) = body["cpuCriticalTemp"].as_f64() {
            if c > 50.0 {
                st.cpu_temp_critical_c = Some(c as f32);
            }
        }
        if let Some(g) = body["gpuPct"].as_u64() {
            st.gpu_pct = Some((g as u32).min(100));
            accepted = true;
        }
        if let Some(gt) = body["gpuTemp"].as_f64() {
            gpu_temp = Some(gt as f32);
            accepted = true;
        }
        if let Some(value) = temperature.filter(|value| value.is_finite()) {
            state.snapshot.cpu_temp_c = Some(value);
            state.cpu_temperature_at = Some(Instant::now());
        }
        if let Some(value) = gpu_temp.filter(|value| value.is_finite()) {
            state.snapshot.gpu_temp_c = Some(value);
            state.hw_gpu_temperature_at = Some(Instant::now());
        }
        accepted
    }
}

fn sensor_loop(
    state: Arc<Mutex<SensorState>>,
    legacy_multi_data: Option<PathBuf>,
    icons: ProcessIconCache,
    wake: Arc<WakeSignal>,
) {
    // 初始化 STA COM 以支持 IShellItemImageFactory 提取真实桌面应用图标
    let _ole = crate::file_drop::OleApartment::enter().ok();
    let adapters = query_dxgi_adapters();
    let mut pdh = TelemetryPdhReader::open();
    let nvml = NvmlReader::open();
    let mut proc_sampler = ProcessSampler::new(icons);
    let mut last_nvme = Instant::now() - Duration::from_secs(120);
    let mut last_readers = Instant::now() - Duration::from_secs(30);
    let mut last_proc = Instant::now() - Duration::from_secs(30);
    let mut warmed_processes = false;

    loop {
        let pdh_sample = pdh.as_mut().and_then(|p| p.sample());
        let active_monitor = wake.is_active();
        let should_poll_proc = !warmed_processes
            || (active_monitor && last_proc.elapsed() >= Duration::from_millis(1200))
            || last_proc.elapsed() >= Duration::from_secs(15);

        let gpu_by_pid = pdh_sample
            .as_ref()
            .map(|s| &s.gpu_by_pid)
            .cloned()
            .unwrap_or_default();
        let proc_snap = proc_sampler.sample(&gpu_by_pid, should_poll_proc);
        if should_poll_proc {
            last_proc = Instant::now();
            warmed_processes = true;
        }

        let nvml_temp = nvml.as_ref().and_then(|n| n.temperature_c());

        {
            let mut guard = state.lock().unwrap();
            let hw_temp_fresh = guard
                .hw_gpu_temperature_at
                .is_some_and(|at| at.elapsed() < CPU_TEMPERATURE_FRESH);
            let st = &mut guard.snapshot;

            st.logical_cores = proc_snap.logical_cores;
            st.core_loads = proc_snap.core_loads;

            if let Some(ref s) = pdh_sample {
                if let Some(pct) = s.gpu_pct {
                    st.gpu_pct = Some(pct);
                }
                st.disk_read_bps = s.disk_read_bps;
                st.disk_write_bps = s.disk_write_bps;
                st.disk_active_pct = s.disk_active_pct;

                if let Some((used_gb, total_gb, name)) =
                    resolve_vram(&adapters, &s.vram_by_luid, s.busiest_gpu_luid)
                {
                    st.gpu_vram_used_gb = used_gb;
                    st.gpu_vram_total_gb = total_gb;
                    st.gpu_name = name;
                }
                // 优先用 基准主频 × PDH % Processor Performance 计算睿频 GHz，否则回退 CurrentMhz
                st.cpu_freq_ghz = match (proc_snap.cpu_base_mhz, s.cpu_perf_pct) {
                    (Some(base), Some(perf)) if perf > 1.0 => {
                        Some((base as f32 * (perf / 100.0) / 1000.0).clamp(0.4, 9.9))
                    }
                    _ => proc_snap
                        .cpu_current_mhz
                        .or(proc_snap.cpu_base_mhz)
                        .map(|mhz| mhz as f32 / 1000.0),
                };
            } else {
                st.cpu_freq_ghz = proc_snap
                    .cpu_current_mhz
                    .or(proc_snap.cpu_base_mhz)
                    .map(|mhz| mhz as f32 / 1000.0);
                if st.gpu_vram_total_gb.is_none() {
                    if let Some((used_gb, total_gb, name)) = resolve_vram(&adapters, &HashMap::new(), None) {
                        st.gpu_vram_used_gb = used_gb;
                        st.gpu_vram_total_gb = total_gb;
                        st.gpu_name = name;
                    }
                }
            }

            if !hw_temp_fresh {
                st.gpu_temp_c = nvml_temp;
            }

            if should_poll_proc {
                st.processes = proc_snap.processes;
                st.proc_revision = st.proc_revision.wrapping_add(1);
            }
        }

        if last_nvme.elapsed() >= Duration::from_secs(60) {
            last_nvme = Instant::now();
            let (alerts, readings, temps) = poll_nvme_health_and_temps();
            let mut st = state.lock().unwrap();
            st.snapshot.nvme_alerts = alerts;
            st.snapshot.nvme_readings = readings;
            st.snapshot.disk_temps = temps;
        }

        if last_readers.elapsed() >= Duration::from_secs(10) {
            last_readers = Instant::now();
            if let Some(ref md) = legacy_multi_data {
                let readers = read_companion_status(md);
                state.lock().unwrap().snapshot.readers = readers;
            }
        }

        wake.wait_timeout(Duration::from_millis(1200));
    }
}

// --- 1. 零管理员权限 DXGI 显卡列表 + PDH 全硬件实时采集 ---

struct DxgiAdapterInfo {
    luid: u64,
    vram_bytes: u64,
    name: String,
}

fn query_dxgi_adapters() -> Vec<DxgiAdapterInfo> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    let mut out = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };
    let mut idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        idx += 1;
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let luid = ((desc.AdapterLuid.HighPart as u32 as u64) << 32)
                | (desc.AdapterLuid.LowPart as u64);
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len])
                .trim()
                .to_string();
            out.push(DxgiAdapterInfo {
                luid,
                vram_bytes: desc.DedicatedVideoMemory as u64,
                name,
            });
        }
    }
    out
}

fn resolve_vram(
    adapters: &[DxgiAdapterInfo],
    vram_by_luid: &HashMap<u64, u64>,
    busiest_luid: Option<u64>,
) -> Option<(Option<f32>, Option<f32>, Option<String>)> {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let primary = busiest_luid
        .and_then(|luid| adapters.iter().find(|a| a.luid == luid && a.vram_bytes > 0))
        .or_else(|| adapters.iter().max_by_key(|a| a.vram_bytes))
        .or_else(|| adapters.first());
    if let Some(a) = primary {
        let total = (a.vram_bytes > 0).then(|| (a.vram_bytes as f64 / GIB) as f32);
        let used = vram_by_luid
            .get(&a.luid)
            .copied()
            .or_else(|| vram_by_luid.values().copied().max())
            .map(|b| (b as f64 / GIB) as f32);
        let name = (!a.name.is_empty()).then(|| short_gpu_name(&a.name));
        return Some((used, total, name));
    }
    let used = vram_by_luid
        .values()
        .copied()
        .max()
        .map(|b| (b as f64 / GIB) as f32);
    used.map(|u| (Some(u), None, None))
}

fn short_gpu_name(raw: &str) -> String {
    let s = raw
        .trim()
        .trim_start_matches("NVIDIA GeForce ")
        .trim_start_matches("AMD Radeon ")
        .trim_start_matches("Intel(R) ");
    let clean = s.replace(" Laptop GPU", "").trim().to_string();
    if clean.is_empty() {
        raw.trim().to_string()
    } else {
        clean
    }
}

type OpenQuery = unsafe extern "system" fn(*const u16, usize, *mut isize) -> u32;
type AddCounter = unsafe extern "system" fn(isize, *const u16, usize, *mut isize) -> u32;
type CollectQuery = unsafe extern "system" fn(isize) -> u32;
type FormattedArray =
    unsafe extern "system" fn(isize, u32, *mut u32, *mut u32, *mut u8) -> u32;
type FormattedValue =
    unsafe extern "system" fn(isize, u32, *mut u32, *mut PdhFmtCounterValue) -> u32;
type CloseQuery = unsafe extern "system" fn(isize) -> u32;

#[repr(C)]
#[derive(Default)]
struct PdhFmtCounterValue {
    c_status: u32,
    _pad: u32,
    double_value: f64,
}

const PDH_FMT_DOUBLE: u32 = 0x200;
const PDH_FMT_NOCAP100: u32 = 0x8000;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *const ();
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sec: *mut c_void,
        disp: u32,
        flags: u32,
        tmpl: isize,
    ) -> isize;
    fn DeviceIoControl(
        device: isize,
        code: u32,
        in_buf: *const c_void,
        in_len: u32,
        out_buf: *mut c_void,
        out_len: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(h: isize) -> i32;
}

struct PdhApi {
    open: OpenQuery,
    add: AddCounter,
    collect: CollectQuery,
    array: FormattedArray,
    value: FormattedValue,
    close: CloseQuery,
}

fn load_pdh() -> Option<&'static PdhApi> {
    static API: std::sync::OnceLock<Option<PdhApi>> = std::sync::OnceLock::new();
    API.get_or_init(|| unsafe {
        let name: Vec<u16> = "pdh.dll\0".encode_utf16().collect();
        let h = LoadLibraryExW(name.as_ptr(), 0, 0x800); // LOAD_LIBRARY_SEARCH_SYSTEM32
        if h == 0 {
            return None;
        }
        let get = |s: &CStr| {
            let p = GetProcAddress(h, s.as_ptr() as *const u8);
            (!p.is_null()).then_some(p)
        };
        Some(PdhApi {
            open: std::mem::transmute::<*const (), OpenQuery>(get(c"PdhOpenQueryW")?),
            add: std::mem::transmute::<*const (), AddCounter>(get(c"PdhAddEnglishCounterW")?),
            collect: std::mem::transmute::<*const (), CollectQuery>(get(c"PdhCollectQueryData")?),
            array: std::mem::transmute::<*const (), FormattedArray>(get(
                c"PdhGetFormattedCounterArrayW",
            )?),
            value: std::mem::transmute::<*const (), FormattedValue>(get(
                c"PdhGetFormattedCounterValue",
            )?),
            close: std::mem::transmute::<*const (), CloseQuery>(get(c"PdhCloseQuery")?),
        })
    })
    .as_ref()
}

struct PdhSample {
    gpu_pct: Option<u32>,
    busiest_gpu_luid: Option<u64>,
    gpu_by_pid: HashMap<u32, f32>,
    vram_by_luid: HashMap<u64, u64>,
    disk_read_bps: f64,
    disk_write_bps: f64,
    disk_active_pct: u32,
    cpu_perf_pct: Option<f32>,
}

struct TelemetryPdhReader {
    api: &'static PdhApi,
    query: isize,
    gpu_engine: Option<isize>,
    gpu_vram: Option<isize>,
    disk_read: Option<isize>,
    disk_write: Option<isize>,
    disk_time: Option<isize>,
    cpu_perf: Option<isize>,
    buf: Vec<u64>,
    warmed: bool,
}

impl TelemetryPdhReader {
    fn open() -> Option<Self> {
        let api = load_pdh()?;
        let mut query = 0isize;
        unsafe {
            if (api.open)(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
        }
        let add_opt = |path: &str| -> Option<isize> {
            let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
            let mut counter = 0isize;
            let ok = unsafe { (api.add)(query, wide.as_ptr(), 0, &mut counter) == 0 };
            ok.then_some(counter)
        };
        let gpu_engine = add_opt("\\GPU Engine(*)\\Utilization Percentage");
        let gpu_vram = add_opt("\\GPU Adapter Memory(*)\\Dedicated Usage");
        let disk_read = add_opt("\\PhysicalDisk(_Total)\\Disk Read Bytes/sec");
        let disk_write = add_opt("\\PhysicalDisk(_Total)\\Disk Write Bytes/sec");
        let disk_time = add_opt("\\PhysicalDisk(_Total)\\% Disk Time");
        let cpu_perf = add_opt("\\Processor Information(_Total)\\% Processor Performance");
        if gpu_engine.is_none()
            && gpu_vram.is_none()
            && disk_read.is_none()
            && disk_write.is_none()
            && cpu_perf.is_none()
        {
            unsafe { (api.close)(query) };
            return None;
        }
        unsafe {
            let _ = (api.collect)(query);
        }
        Some(Self {
            api,
            query,
            gpu_engine,
            gpu_vram,
            disk_read,
            disk_write,
            disk_time,
            cpu_perf,
            buf: vec![0u64; 2048],
            warmed: false,
        })
    }

    fn read_scalar(&self, counter: Option<isize>, nocap100: bool) -> Option<f64> {
        let c = counter?;
        let mut out = PdhFmtCounterValue::default();
        let flags = PDH_FMT_DOUBLE | if nocap100 { PDH_FMT_NOCAP100 } else { 0 };
        let st = unsafe { (self.api.value)(c, flags, std::ptr::null_mut(), &mut out) };
        if st == 0 && out.c_status <= 1 && out.double_value.is_finite() && out.double_value >= 0.0 {
            Some(out.double_value)
        } else {
            None
        }
    }

    fn collect_array(&mut self, counter: isize, mut on_item: impl FnMut(&str, f64)) -> bool {
        unsafe {
            for _ in 0..3 {
                let mut size = (self.buf.len() * 8) as u32;
                let mut count = 0u32;
                let st = (self.api.array)(
                    counter,
                    PDH_FMT_DOUBLE | PDH_FMT_NOCAP100,
                    &mut size,
                    &mut count,
                    self.buf.as_mut_ptr() as *mut u8,
                );
                if st == PDH_MORE_DATA {
                    self.buf.resize(size as usize / 8 + 512, 0);
                    continue;
                }
                if st != 0 {
                    return false;
                }
                for n in 0..count as usize {
                    let item = &self.buf[n * 3..n * 3 + 3];
                    if (item[1] as u32) > 1 {
                        continue;
                    }
                    let ptr = item[0] as *const u16;
                    if ptr.is_null() {
                        continue;
                    }
                    let mut len = 0;
                    while *ptr.add(len) != 0 && len < 256 {
                        len += 1;
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                    let v = f64::from_bits(item[2]);
                    if v.is_finite() && v >= 0.0 {
                        on_item(&name, v);
                    }
                }
                return true;
            }
        }
        false
    }

    fn sample(&mut self) -> Option<PdhSample> {
        unsafe {
            if (self.api.collect)(self.query) != 0 {
                return None;
            }
        }
        if !self.warmed {
            self.warmed = true;
            return None;
        }

        let mut gpu_pct = None;
        let mut busiest_gpu_luid = None;
        let mut gpu_by_pid: HashMap<u32, f32> = HashMap::new();
        if let Some(counter) = self.gpu_engine {
            let mut per_engine: HashMap<(u64, u32), f64> = HashMap::new();
            let mut per_pid_engine: HashMap<(u32, u64, u32), f64> = HashMap::new();
            if self.collect_array(counter, |name, v| {
                if let Some((pid, luid, eng)) = parse_gpu_pid_engine(name) {
                    *per_engine.entry((luid, eng)).or_insert(0.0) += v;
                    if let Some(pid) = pid {
                        *per_pid_engine.entry((pid, luid, eng)).or_insert(0.0) += v;
                    }
                }
            }) {
                let mut max_load = 0.0_f64;
                for ((luid, _), load) in per_engine {
                    if load > max_load {
                        max_load = load;
                        busiest_gpu_luid = Some(luid);
                    }
                }
                gpu_pct = Some(max_load.clamp(0.0, 100.0).round() as u32);
                for ((pid, _, _), load) in per_pid_engine {
                    let clamped = load.clamp(0.0, 100.0) as f32;
                    let slot = gpu_by_pid.entry(pid).or_insert(0.0);
                    if clamped > *slot {
                        *slot = clamped;
                    }
                }
            }
        }

        let mut vram_by_luid: HashMap<u64, u64> = HashMap::new();
        if let Some(counter) = self.gpu_vram {
            self.collect_array(counter, |name, v| {
                if let Some(luid) = parse_adapter_luid(name) {
                    let bytes = v.round() as u64;
                    let slot = vram_by_luid.entry(luid).or_insert(0);
                    if bytes > *slot {
                        *slot = bytes;
                    }
                }
            });
        }

        let disk_read_bps = self.read_scalar(self.disk_read, false).unwrap_or(0.0);
        let disk_write_bps = self.read_scalar(self.disk_write, false).unwrap_or(0.0);
        let disk_active_pct = self
            .read_scalar(self.disk_time, false)
            .map_or(0, |v| v.clamp(0.0, 100.0).round() as u32);
        let cpu_perf_pct = self
            .read_scalar(self.cpu_perf, true)
            .map(|v| v.clamp(5.0, 400.0) as f32);

        Some(PdhSample {
            gpu_pct,
            busiest_gpu_luid,
            gpu_by_pid,
            vram_by_luid,
            disk_read_bps,
            disk_write_bps,
            disk_active_pct,
            cpu_perf_pct,
        })
    }
}

impl Drop for TelemetryPdhReader {
    fn drop(&mut self) {
        unsafe {
            (self.api.close)(self.query);
        }
    }
}

fn parse_adapter_luid(name: &str) -> Option<u64> {
    let at = name.find("luid_0x")? + 7;
    let hi = u32::from_str_radix(name.get(at..at + 8)?, 16).ok()?;
    let rest = name.get(at + 8..)?.strip_prefix("_0x")?;
    let lo = u32::from_str_radix(rest.get(..8)?, 16).ok()?;
    Some(((hi as u64) << 32) | (lo as u64))
}

fn parse_gpu_pid_engine(name: &str) -> Option<(Option<u32>, u64, u32)> {
    let pid = name.strip_prefix("pid_").and_then(|rest| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u32>().ok()
    });
    let at = name.find("luid_0x")? + 7;
    let hi = u32::from_str_radix(name.get(at..at + 8)?, 16).ok()?;
    let rest = name.get(at + 8..)?.strip_prefix("_0x")?;
    let lo = u32::from_str_radix(rest.get(..8)?, 16).ok()?;
    let tail = &rest[8..];
    let num = |k: &str| -> Option<u32> {
        let p = tail.find(k)? + k.len();
        let d: String = tail[p..].chars().take_while(char::is_ascii_digit).collect();
        d.parse().ok()
    };
    Some((
        pid,
        ((hi as u64) << 32) | (lo as u64),
        (num("_phys_")? << 16) | num("_eng_")?,
    ))
}

// --- 1.5 可选零管理员权限 NVIDIA NVML 显卡温度读取 ---

type NvmlInit = unsafe extern "C" fn() -> i32;
type NvmlShutdown = unsafe extern "C" fn() -> i32;
type NvmlGetHandle = unsafe extern "C" fn(u32, *mut isize) -> i32;
type NvmlGetTemp = unsafe extern "C" fn(isize, u32, *mut u32) -> i32;

struct NvmlReader {
    device: isize,
    get_temp: NvmlGetTemp,
    shutdown: NvmlShutdown,
}

impl NvmlReader {
    fn open() -> Option<Self> {
        unsafe {
            let name: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
            let h = LoadLibraryExW(name.as_ptr(), 0, 0x800);
            if h == 0 {
                return None;
            }
            let get = |s: &CStr| {
                let p = GetProcAddress(h, s.as_ptr() as *const u8);
                (!p.is_null()).then_some(p)
            };
            let init: NvmlInit = std::mem::transmute(get(c"nvmlInit_v2")?);
            let shutdown: NvmlShutdown = std::mem::transmute(get(c"nvmlShutdown")?);
            let get_handle: NvmlGetHandle =
                std::mem::transmute(get(c"nvmlDeviceGetHandleByIndex_v2")?);
            let get_temp: NvmlGetTemp = std::mem::transmute(get(c"nvmlDeviceGetTemperature")?);
            if init() != 0 {
                return None;
            }
            let mut device = 0isize;
            if get_handle(0, &mut device) != 0 || device == 0 {
                let _ = shutdown();
                return None;
            }
            Some(Self {
                device,
                get_temp,
                shutdown,
            })
        }
    }

    fn temperature_c(&self) -> Option<f32> {
        let mut temp = 0u32;
        let ok = unsafe { (self.get_temp)(self.device, 0, &mut temp) == 0 };
        (ok && temp > 0 && temp < 150).then_some(temp as f32)
    }
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}

// --- 2. 零管理员权限 NVMe SMART 严重警告位与磁盘临界温度检测 ---

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const FILE_SHARE_RW: u32 = 0x3;
const OPEN_EXISTING: u32 = 3;

fn poll_nvme_health_and_temps() -> (Vec<NvmeCriticalAlert>, Vec<String>, Vec<(String, i16, Option<i16>)>) {
    let mut alerts = Vec::new();
    let mut readings = Vec::new();
    let mut temps = Vec::new();

    for num in 0..8u32 {
        let path: Vec<u16> = format!("\\\\.\\PhysicalDrive{num}\0")
            .encode_utf16()
            .collect();
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                0, // access = 0：零管理员权限即可查询温度与部分健康属性
                FILE_SHARE_RW,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if h == -1 || h == 0 {
            continue;
        }

        // 1) 查询型号与总线类型 (PropertyId = 0)
        let mut dev_buf = [0u8; 512];
        let (model, bus) = if query_storage_prop(h, 0, &mut dev_buf) {
            parse_drive_model(&dev_buf)
        } else {
            (format!("Disk {num}"), 0)
        };

        // 2) 查询温度与临界阈值 (PropertyId = 52)
        let mut temp_buf = [0u8; 256];
        if query_storage_prop(h, 52, &mut temp_buf) {
            let crit = i16::from_le_bytes([temp_buf[8], temp_buf[9]]);
            let count = u16::from_le_bytes([temp_buf[12], temp_buf[13]]);
            if count > 0 {
                let t = i16::from_le_bytes([temp_buf[26], temp_buf[27]]);
                if t > -50 && t < 200 {
                    let c_opt = (crit > 0 && crit < 200).then_some(crit);
                    temps.push((model.clone(), t, c_opt));
                }
            }
        }

        // 3) NVMe (bus == 17) 查询 Log Page 2 严重警告位 (StorageAdapterProtocolSpecificProperty = 49)
        if bus == 17 {
            if let Some(cw) = query_nvme_critical_warning(h) {
                readings.push(format!("nvme{num}"));
                if cw != 0 {
                    let mut reasons = Vec::new();
                    if cw & 0x01 != 0 {
                        reasons.push("备用容量低于阈值");
                    }
                    if cw & 0x02 != 0 {
                        reasons.push("温度超出临界范围");
                    }
                    if cw & 0x04 != 0 {
                        reasons.push("介质可靠性下降");
                    }
                    if cw & 0x08 != 0 {
                        reasons.push("已进入只读模式");
                    }
                    alerts.push(NvmeCriticalAlert {
                        drive_id: format!("nvme{num}"),
                        model: model.clone(),
                        critical_warning: cw,
                        reason: if reasons.is_empty() {
                            format!("{model} 报告 SMART 严重警告 (0x{cw:02X})")
                        } else {
                            format!("{model}：{}，请及时备份数据", reasons.join("、"))
                        },
                    });
                }
            }
        }

        unsafe {
            CloseHandle(h);
        }
    }

    (alerts, readings, temps)
}

fn query_storage_prop(h: isize, prop_id: u32, out: &mut [u8]) -> bool {
    let mut query = [0u32; 3];
    query[0] = prop_id; // PropertyId
    query[1] = 0; // PropertyStandardQuery
    let mut ret = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            query.as_ptr() as *const c_void,
            12,
            out.as_mut_ptr() as *mut c_void,
            out.len() as u32,
            &mut ret,
            std::ptr::null_mut(),
        ) != 0
            && ret >= 24
    }
}

fn query_nvme_critical_warning(h: isize) -> Option<u8> {
    // STORAGE_PROPERTY_QUERY (8 bytes) + STORAGE_PROTOCOL_SPECIFIC_DATA (40 bytes) + 512 bytes log page
    let mut buf = vec![0u8; 8 + 40 + 512];
    let put_u32 = |b: &mut [u8], off: usize, v: u32| {
        b[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    put_u32(&mut buf, 0, 49); // StorageAdapterProtocolSpecificProperty
    put_u32(&mut buf, 4, 0); // PropertyStandardQuery
    put_u32(&mut buf, 8, 3); // ProtocolTypeNvme
    put_u32(&mut buf, 12, 2); // NVMeDataTypeLogPage
    put_u32(&mut buf, 16, 2); // SMART / Health Information Log (Page 2)
    put_u32(&mut buf, 20, 0);
    put_u32(&mut buf, 24, 40); // ProtocolDataOffset
    put_u32(&mut buf, 28, 512); // ProtocolDataLength

    let mut ret = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            buf.as_ptr() as *const c_void,
            buf.len() as u32,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut ret,
            std::ptr::null_mut(),
        ) != 0
    };
    if !ok || (ret as usize) < 48 + 16 {
        return None;
    }
    // STORAGE_PROTOCOL_DATA_DESCRIPTOR header (8) + STORAGE_PROTOCOL_SPECIFIC_DATA (40) => log byte 0 at offset 48
    Some(buf[48])
}

fn parse_drive_model(b: &[u8]) -> (String, u32) {
    let u32_at = |at: usize| -> u32 {
        b.get(at..at + 4)
            .map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap()))
    };
    let read_str = |at: usize| -> String {
        let off = u32_at(at) as usize;
        if off == 0 || off >= b.len() {
            return String::new();
        }
        let end = b[off..]
            .iter()
            .position(|&c| c == 0)
            .map_or(b.len(), |n| off + n);
        String::from_utf8_lossy(&b[off..end]).trim().to_string()
    };
    let v = read_str(12);
    let p = read_str(16);
    let model = if v.is_empty() || p.starts_with(&v) {
        p
    } else {
        format!("{v} {p}")
    };
    (model, u32_at(28))
}

// --- 3. 内置读取器状态监测（读取 supervisor-*.status.json） ---

fn read_companion_status(multi_data: &PathBuf) -> Vec<ReaderStatus> {
    let dir = multi_data.join("integrations");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut best_path: Option<PathBuf> = None;
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with("supervisor-") && name.ends_with(".status.json") {
            best_path = Some(ent.path());
            if name.contains("47234") {
                break;
            }
        }
    }
    let Some(path) = best_path else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(obj) = v["readers"].as_object().or_else(|| v["children"].as_object()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, entry) in obj {
        let running = entry["running"].as_bool().unwrap_or(false);
        let pid = entry["pid"].as_u64().map(|p| p as u32);
        let name = match id.as_str() {
            "codex-quota" => "Agent 额度读取器",
            "device-battery" => "蓝牙/外设电量读取器",
            "netease-lyrics" => "音乐读取器",
            "qqmusic-lyrics" => "QQ 音乐/SMTC 读取器",
            "download-activity" => "下载活动读取器",
            _ => id.as_str(),
        };
        out.push(ReaderStatus {
            id: id.clone(),
            name: name.to_string(),
            running,
            pid,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_engine_parser_extracts_pid_luid_and_engine() {
        let parsed = parse_gpu_pid_engine("pid_14820_luid_0x00000000_0x00010A42_phys_0_eng_2_engtype_3D");
        assert_eq!(parsed, Some((Some(14820), 0x0001_0A42, 2)));
        assert_eq!(parse_adapter_luid("luid_0x00000000_0x00010A42_phys_0"), Some(0x0001_0A42));
        assert_eq!(short_gpu_name("NVIDIA GeForce RTX 4070 Laptop GPU"), "RTX 4070");
    }
}
