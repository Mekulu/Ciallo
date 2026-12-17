//! 零管理员权限的原生 Windows 进程占用、每核 CPU 负载、CPU 频率与进程图标采集。
//!
//! 全部在后台传感器线程调用，绝不阻塞 UI 主线程：
//! - `NtQuerySystemInformation(SystemProcessInformation = 5)`：单次调用获取全系统进程（含 `dwm` / `System` / `Memory Compression`）的 CPU 时间与私有工作集内存；
//! - `NtQuerySystemInformation(SystemProcessorPerformanceInformation = 8)`：单次调用获取每个逻辑核心的实时负载；
//! - `CallNtPowerInformation(ProcessorInformation = 11)`：读取处理器基准主频与当前频率；
//! - 复用 `file_shelf_icons::pixels` 提取桌面应用真实图标并按路径做 64 条 LRU 缓存。

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS: u32 = 8;
const PROCESSOR_POWER_INFO_LEVEL: u32 = 11;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const ICON_CACHE_LIMIT: usize = 64;
const CPU_EMA_ALPHA: f32 = 0.45;

/// 聚合后的单个应用（按可执行文件名合并多进程，如多进程 Chrome / EdgeWebView2）
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessUsage {
    /// 展示名（去除 `.exe` 后缀，保留首次出现的自然大小写）
    pub name: String,
    /// 归一化小写键（用于稳定追踪平滑与图标缓存）
    pub key: String,
    /// 同名进程数量
    pub count: u32,
    /// 聚合后的平滑 CPU 占用百分比（0.0..=100.0）
    pub cpu_pct: f32,
    /// 聚合后的物理内存占用（字节，优先私有工作集）
    pub mem_bytes: u64,
    /// 聚合后的 GPU 占用百分比（0.0..=100.0）
    pub gpu_pct: f32,
    /// 用于窗口激活跳转的候选 PID 列表（最多保留 8 个）
    pub pids: Vec<u32>,
    /// 图标缓存键（规范化小写可执行文件绝对路径，系统内核进程为 `None`）
    pub icon_key: Option<String>,
}

/// 进程与 CPU 核心采样结果快照
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessTelemetry {
    pub logical_cores: u32,
    pub core_loads: Vec<f32>,
    pub cpu_base_mhz: Option<u32>,
    pub cpu_current_mhz: Option<u32>,
    pub processes: Vec<ProcessUsage>,
}

/// 线程安全共享的进程图标像素缓存（BGRA 48x48）
#[derive(Clone, Default)]
pub struct ProcessIconCache {
    inner: Arc<Mutex<IconCacheState>>,
}

#[derive(Default)]
struct IconCacheState {
    order: VecDeque<String>,
    entries: HashMap<String, Option<Arc<Vec<u8>>>>,
}

impl ProcessIconCache {
    pub fn get(&self, key: &str) -> Option<Arc<Vec<u8>>> {
        self.inner.lock().unwrap().entries.get(key).cloned().flatten()
    }

    pub fn ensure_loaded(&self, key: &str, original_path: &str) {
        {
            let guard = self.inner.lock().unwrap();
            if guard.entries.contains_key(key) {
                return;
            }
        }
        // 在无锁状态下提取 Shell 图标，避免阻塞 UI 线程读取其他已缓存图标
        let pixels = crate::file_shelf_icons::pixels(original_path).map(Arc::new);
        let mut guard = self.inner.lock().unwrap();
        if guard.entries.contains_key(key) {
            return;
        }
        if guard.order.len() >= ICON_CACHE_LIMIT {
            if let Some(evict) = guard.order.pop_front() {
                guard.entries.remove(&evict);
            }
        }
        guard.order.push_back(key.to_string());
        guard.entries.insert(key.to_string(), pixels);
    }
}

/// 将任意逻辑核数的每核负载压缩到最多 `max_bars` 根可视化微柱（24/32 核自动均分组，不糊成细线）
pub fn bin_core_loads(loads: &[f32], max_bars: usize) -> Vec<f32> {
    if loads.is_empty() || max_bars == 0 {
        return Vec::new();
    }
    if loads.len() <= max_bars {
        return loads.iter().map(|v| v.clamp(0.0, 100.0)).collect();
    }
    let mut out = Vec::with_capacity(max_bars);
    let n = loads.len();
    for i in 0..max_bars {
        let start = i * n / max_bars;
        let end = ((i + 1) * n / max_bars).max(start + 1).min(n);
        let slice = &loads[start..end];
        let avg = slice.iter().copied().sum::<f32>() / slice.len() as f32;
        out.push(avg.clamp(0.0, 100.0));
    }
    out
}

/// 格式化进程内存读数（GB / MB），紧凑等宽友好
pub fn format_mem_compact(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB * 10.0 {
        format!("{:.1} GB", b / GIB)
    } else if b >= GIB * 0.95 {
        format!("{:.1} GB", b / GIB)
    } else {
        format!("{:.0} MB", (b / MIB).max(1.0))
    }
}

/// 进程副维极简内存标签（如 `4.0G` / `310M`）
pub fn format_mem_short(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB * 0.95 {
        format!("{:.1}G", b / GIB)
    } else {
        format!("{:.0}M", (b / MIB).max(1.0))
    }
}

/// 格式化磁盘/网络吞吐速率（`65.5 KB/s` / `1.2 MB/s` / `0 B/s`）
pub fn format_io_rate(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.5 {
        return "0 B/s".into();
    }
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    if bps >= GIB {
        format!("{:.2} GB/s", bps / GIB)
    } else if bps >= MIB * 100.0 {
        format!("{:.0} MB/s", bps / MIB)
    } else if bps >= MIB * 10.0 {
        format!("{:.1} MB/s", bps / MIB)
    } else if bps >= MIB {
        format!("{:.2} MB/s", bps / MIB)
    } else if bps >= KIB * 100.0 {
        format!("{:.0} KB/s", bps / KIB)
    } else if bps >= KIB {
        format!("{:.1} KB/s", bps / KIB)
    } else {
        format!("{:.0} B/s", bps)
    }
}

/// 将任意字节速率换算为网络常用 Mbps 标签（如 `13.3 Mbps` / `480 Kbps`）
pub fn format_mbps(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.5 {
        return "0 Mbps".into();
    }
    let bits_per_sec = bps * 8.0;
    if bits_per_sec >= 1_000_000_000.0 {
        format!("{:.2} Gbps", bits_per_sec / 1_000_000_000.0)
    } else if bits_per_sec >= 100_000_000.0 {
        format!("{:.0} Mbps", bits_per_sec / 1_000_000.0)
    } else if bits_per_sec >= 1_000_000.0 {
        format!("{:.1} Mbps", bits_per_sec / 1_000_000.0)
    } else if bits_per_sec >= 1_000.0 {
        format!("{:.0} Kbps", bits_per_sec / 1_000.0)
    } else {
        "0.0 Mbps".into()
    }
}

/// 后台进程与 CPU 核心采样器（跨帧保留上次时间基准、EMA 平滑和路径缓存）
pub struct ProcessSampler {
    proc_buf: Vec<u8>,
    prev_proc_times: HashMap<(u32, i64), i64>,
    prev_proc_at: Option<Instant>,
    ema_cpu: HashMap<String, f32>,
    prev_cores: Vec<(i64, i64, i64)>,
    pid_paths: HashMap<u32, Option<String>>,
    icons: ProcessIconCache,
    logical_cores: u32,
}

impl ProcessSampler {
    pub fn new(icons: ProcessIconCache) -> Self {
        let logical_cores = query_logical_core_count().max(1);
        Self {
            proc_buf: vec![0u8; 512 * 1024],
            prev_proc_times: HashMap::new(),
            prev_proc_at: None,
            ema_cpu: HashMap::new(),
            prev_cores: Vec::new(),
            pid_paths: HashMap::new(),
            icons,
            logical_cores,
        }
    }

    pub fn sample(
        &mut self,
        gpu_by_pid: &HashMap<u32, f32>,
        include_processes: bool,
    ) -> ProcessTelemetry {
        let core_loads = self.sample_core_loads();
        let logical_cores = if !core_loads.is_empty() {
            core_loads.len() as u32
        } else {
            self.logical_cores
        };
        let (cpu_base_mhz, cpu_current_mhz) = query_cpu_power_mhz(logical_cores as usize);
        let processes = if include_processes {
            self.sample_processes(logical_cores, gpu_by_pid)
        } else {
            Vec::new()
        };
        ProcessTelemetry {
            logical_cores,
            core_loads,
            cpu_base_mhz,
            cpu_current_mhz,
            processes,
        }
    }

    fn sample_core_loads(&mut self) -> Vec<f32> {
        let cap = (self.logical_cores as usize).max(64);
        let mut buf = vec![SystemProcessorPerformanceInformation::default(); cap];
        let mut ret_len = 0u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS,
                buf.as_mut_ptr().cast::<c_void>(),
                (buf.len() * size_of::<SystemProcessorPerformanceInformation>()) as u32,
                &mut ret_len,
            )
        };
        if status < 0 {
            return vec![0.0; self.logical_cores as usize];
        }
        let count = (ret_len as usize / size_of::<SystemProcessorPerformanceInformation>()).min(buf.len());
        if count == 0 {
            return Vec::new();
        }
        let mut loads = Vec::with_capacity(count);
        let had_prev = self.prev_cores.len() == count;
        let mut next_prev = Vec::with_capacity(count);
        for (i, row) in buf[..count].iter().enumerate() {
            let cur = (row.idle_time, row.kernel_time, row.user_time);
            let pct = if had_prev {
                let (pi, pk, pu) = self.prev_cores[i];
                let di = (cur.0 - pi).max(0) as u64;
                let dk = (cur.1 - pk).max(0) as u64;
                let du = (cur.2 - pu).max(0) as u64;
                let total = dk.saturating_add(du);
                if total > 0 {
                    let busy = total.saturating_sub(di);
                    ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                }
            } else {
                0.0
            };
            loads.push(pct);
            next_prev.push(cur);
        }
        self.prev_cores = next_prev;
        loads
    }

    fn sample_processes(
        &mut self,
        logical_cores: u32,
        gpu_by_pid: &HashMap<u32, f32>,
    ) -> Vec<ProcessUsage> {
        let raw = match query_raw_processes(&mut self.proc_buf) {
            Some(list) => list,
            None => return Vec::new(),
        };
        let now = Instant::now();
        let dt_100ns = self
            .prev_proc_at
            .map(|prev| now.duration_since(prev).as_secs_f64() * 1e7)
            .filter(|dt| *dt >= 1e6); // 至少 100ms 间隔防除零尖峰
        self.prev_proc_at = Some(now);

        let denom = dt_100ns.map(|dt| dt * logical_cores.max(1) as f64);
        let mut next_times = HashMap::with_capacity(raw.len());
        let mut live_pids = HashMap::with_capacity(raw.len());

        struct Acc {
            name: String,
            count: u32,
            raw_cpu: f64,
            mem_bytes: u64,
            gpu_pct: f32,
            pids: Vec<u32>,
        }
        let mut grouped: HashMap<String, Acc> = HashMap::new();

        for proc in raw {
            // 跳过 System Idle Process (PID 0)
            if proc.pid == 0 {
                continue;
            }
            live_pids.insert(proc.pid, ());
            let total_time = proc.kernel_time.saturating_add(proc.user_time);
            let time_key = (proc.pid, proc.create_time);
            let cpu = match (denom, self.prev_proc_times.get(&time_key)) {
                (Some(d), Some(&prev)) if d > 0.0 => {
                    let delta = (total_time - prev).max(0) as f64;
                    ((delta / d) * 100.0).clamp(0.0, 100.0)
                }
                _ => 0.0,
            };
            next_times.insert(time_key, total_time);

            let display = normalize_display_name(&proc.image_name, proc.pid);
            let key = display.to_lowercase();
            let gpu = gpu_by_pid.get(&proc.pid).copied().unwrap_or(0.0);

            let entry = grouped.entry(key).or_insert_with(|| Acc {
                name: display,
                count: 0,
                raw_cpu: 0.0,
                mem_bytes: 0,
                gpu_pct: 0.0,
                pids: Vec::new(),
            });
            entry.count += 1;
            entry.raw_cpu += cpu;
            entry.mem_bytes = entry.mem_bytes.saturating_add(proc.mem_bytes);
            entry.gpu_pct = (entry.gpu_pct + gpu).min(100.0);
            if entry.pids.len() < 8 {
                entry.pids.push(proc.pid);
            }
        }
        self.prev_proc_times = next_times;
        self.pid_paths.retain(|pid, _| live_pids.contains_key(pid));

        let mut list: Vec<ProcessUsage> = grouped
            .into_iter()
            .map(|(key, acc)| {
                let raw_cpu = (acc.raw_cpu as f32).clamp(0.0, 100.0);
                let smoothed = match self.ema_cpu.get(&key) {
                    Some(&prev) if dt_100ns.is_some() => {
                        prev + (raw_cpu - prev) * CPU_EMA_ALPHA
                    }
                    _ => raw_cpu,
                };
                ProcessUsage {
                    name: acc.name,
                    key,
                    count: acc.count,
                    cpu_pct: smoothed,
                    mem_bytes: acc.mem_bytes,
                    gpu_pct: acc.gpu_pct,
                    pids: acc.pids,
                    icon_key: None,
                }
            })
            .collect();

        // 更新 EMA 缓存，清理已退出的进程键
        self.ema_cpu = list.iter().map(|p| (p.key.clone(), p.cpu_pct)).collect();

        // 仅保留三榜（CPU / 内存 / GPU）各自前 8 名的并集，大幅减小快照体积与图标提取量
        let mut keep_keys = std::collections::HashSet::new();
        for dim in 0..3 {
            let mut idx: Vec<usize> = (0..list.len()).collect();
            idx.sort_by(|&a, &b| match dim {
                0 => list[b]
                    .cpu_pct
                    .total_cmp(&list[a].cpu_pct)
                    .then_with(|| list[b].mem_bytes.cmp(&list[a].mem_bytes)),
                1 => list[b]
                    .mem_bytes
                    .cmp(&list[a].mem_bytes)
                    .then_with(|| list[b].cpu_pct.total_cmp(&list[a].cpu_pct)),
                _ => list[b]
                    .gpu_pct
                    .total_cmp(&list[a].gpu_pct)
                    .then_with(|| list[b].mem_bytes.cmp(&list[a].mem_bytes)),
            });
            for &i in idx.iter().take(8) {
                keep_keys.insert(list[i].key.clone());
            }
        }
        list.retain(|p| keep_keys.contains(&p.key));

        // 为上榜应用解析可执行路径并懒加载缓存真实图标
        for item in &mut list {
            let mut resolved: Option<String> = None;
            for &pid in &item.pids {
                let path = self
                    .pid_paths
                    .entry(pid)
                    .or_insert_with(|| query_process_image_path(pid))
                    .clone();
                if let Some(p) = path {
                    resolved = Some(p);
                    break;
                }
            }
            if let Some(path) = resolved {
                let norm = path.to_lowercase();
                self.icons.ensure_loaded(&norm, &path);
                item.icon_key = Some(norm);
            }
        }

        // 保持稳定排序（按 CPU 降序兜底），确保 FrameData 对比稳定
        list.sort_by(|a, b| {
            b.cpu_pct
                .total_cmp(&a.cpu_pct)
                .then_with(|| b.mem_bytes.cmp(&a.mem_bytes))
                .then_with(|| a.key.cmp(&b.key))
        });
        list
    }
}

struct RawProcess {
    pid: u32,
    create_time: i64,
    kernel_time: i64,
    user_time: i64,
    mem_bytes: u64,
    image_name: String,
}

fn normalize_display_name(raw: &str, pid: u32) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return if pid == 4 {
            "System".into()
        } else {
            format!("PID {pid}")
        };
    }
    if let Some(stem) = trimmed.strip_suffix(".exe").or_else(|| trimmed.strip_suffix(".EXE")) {
        if !stem.is_empty() {
            return stem.to_string();
        }
    }
    trimmed.to_string()
}

// --- Win32 / Native API FFI（零额外依赖、零管理员权限） ---

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemProcessorPerformanceInformation {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    #[cfg(target_pointer_width = "64")]
    _pad: u32,
    buffer: *const u16,
}

#[repr(C)]
struct SystemProcessInformation {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    #[cfg(target_pointer_width = "64")]
    _pad1: u32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    #[cfg(target_pointer_width = "64")]
    _pad2: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

#[repr(C)]
#[derive(Default)]
struct SystemInfo {
    oem_id: u32,
    page_size: u32,
    min_addr: usize,
    max_addr: usize,
    active_mask: usize,
    number_of_processors: u32,
    processor_type: u32,
    alloc_granularity: u32,
    processor_level: u16,
    processor_revision: u16,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        info_class: u32,
        info: *mut c_void,
        info_len: u32,
        return_len: *mut u32,
    ) -> i32;
}

#[link(name = "powrprof")]
extern "system" {
    fn CallNtPowerInformation(
        info_level: u32,
        in_buf: *const c_void,
        in_len: u32,
        out_buf: *mut c_void,
        out_len: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemInfo(info: *mut SystemInfo);
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn QueryFullProcessImageNameW(
        process: isize,
        flags: u32,
        exe_name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

fn query_logical_core_count() -> u32 {
    let mut info = SystemInfo::default();
    unsafe {
        GetSystemInfo(&mut info);
    }
    info.number_of_processors.max(1)
}

fn query_cpu_power_mhz(cores: usize) -> (Option<u32>, Option<u32>) {
    let count = cores.max(1);
    let mut buf = vec![ProcessorPowerInformation::default(); count];
    let st = unsafe {
        CallNtPowerInformation(
            PROCESSOR_POWER_INFO_LEVEL,
            std::ptr::null(),
            0,
            buf.as_mut_ptr().cast::<c_void>(),
            (buf.len() * size_of::<ProcessorPowerInformation>()) as u32,
        )
    };
    if st != 0 {
        return (None, None);
    }
    let max_mhz = buf.iter().map(|p| p.max_mhz).max().filter(|&v| v > 0);
    let cur_sum: u64 = buf.iter().map(|p| u64::from(p.current_mhz)).sum();
    let cur_mhz = (cur_sum > 0).then_some((cur_sum / count as u64) as u32);
    (max_mhz, cur_mhz)
}

fn query_raw_processes(buf: &mut Vec<u8>) -> Option<Vec<RawProcess>> {
    let mut ret_len = 0u32;
    for _ in 0..4 {
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION_CLASS,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut ret_len,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let needed = (ret_len as usize).max(buf.len() * 2) + 64 * 1024;
            buf.resize(needed, 0);
            continue;
        }
        if status < 0 {
            return None;
        }
        let valid_len = (ret_len as usize).min(buf.len());
        if valid_len < size_of::<SystemProcessInformation>() {
            return None;
        }
        let mut out = Vec::with_capacity(256);
        let mut offset = 0usize;
        while offset + size_of::<SystemProcessInformation>() <= valid_len {
            let entry = unsafe { &*(buf.as_ptr().add(offset) as *const SystemProcessInformation) };
            let name = if !entry.image_name.buffer.is_null() && entry.image_name.length > 0 {
                let chars = (entry.image_name.length as usize) / 2;
                let ptr = entry.image_name.buffer as usize;
                let base = buf.as_ptr() as usize;
                let end = base + valid_len;
                // 校验字符串指针落在当前查询缓冲区之内，防越界读取
                if ptr >= base && ptr.saturating_add(chars * 2) <= end {
                    let slice = unsafe { std::slice::from_raw_parts(entry.image_name.buffer, chars) };
                    String::from_utf16_lossy(slice)
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let mem_bytes = if entry.working_set_private_size > 0 {
                entry.working_set_private_size as u64
            } else {
                entry.working_set_size as u64
            };
            out.push(RawProcess {
                pid: entry.unique_process_id as u32,
                create_time: entry.create_time,
                kernel_time: entry.kernel_time,
                user_time: entry.user_time,
                mem_bytes,
                image_name: name,
            });
            if entry.next_entry_offset == 0 {
                break;
            }
            offset = offset.saturating_add(entry.next_entry_offset as usize);
        }
        return Some(out);
    }
    None
}

fn query_process_image_path(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 || h == -1 {
            return None;
        }
        let mut wide = [0u16; 520];
        let mut len = wide.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, wide.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        if ok && len > 0 {
            let path = String::from_utf16_lossy(&wide[..len as usize]);
            (!path.is_empty()).then_some(path)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nt_process_and_core_queries_read_live_system_without_admin() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<SystemProcessInformation>(), 0x100);
        assert_eq!(size_of::<SystemProcessorPerformanceInformation>(), 48);

        let mut sampler = ProcessSampler::new(ProcessIconCache::default());
        let first = sampler.sample(&HashMap::new(), true);
        assert!(first.logical_cores >= 1);
        assert_eq!(first.core_loads.len(), first.logical_cores as usize);
        assert!(!first.processes.is_empty(), "live process query must return entries");
        assert!(first.processes.iter().all(|p| !p.pids.contains(&0)), "System Idle must be excluded");
        assert!(
            first.processes.iter().any(|p| p.mem_bytes > 1024 * 1024),
            "at least one process must report realistic working-set memory"
        );
    }

    #[test]
    fn core_load_binning_preserves_small_counts_and_averages_many_cores() {
        assert_eq!(bin_core_loads(&[10.0, 40.0, 90.0], 16), vec![10.0, 40.0, 90.0]);
        let thirty_two: Vec<f32> = (0..32).map(|i| if i % 2 == 0 { 20.0 } else { 60.0 }).collect();
        let binned = bin_core_loads(&thirty_two, 16);
        assert_eq!(binned.len(), 16);
        assert!(binned.iter().all(|&v| (v - 40.0).abs() < 0.01));
    }

    #[test]
    fn rate_and_memory_formatters_stay_compact_and_readable() {
        assert_eq!(format_mem_compact(6_871_947_674), "6.4 GB");
        assert_eq!(format_mem_compact(310 * 1024 * 1024), "310 MB");
        assert_eq!(format_mem_short(4_294_967_296), "4.0G");
        assert_eq!(format_mem_short(180 * 1024 * 1024), "180M");
        assert_eq!(format_io_rate(65.5 * 1024.0), "65.5 KB/s");
        assert_eq!(format_io_rate(475.0 * 1024.0), "475 KB/s");
        assert_eq!(format_io_rate(0.0), "0 B/s");
        assert_eq!(format_mbps(13.3 * 1_000_000.0 / 8.0), "13.3 Mbps");
    }
}
