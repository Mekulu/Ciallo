use std::collections::VecDeque;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    IsWindowVisible, GWL_STYLE, WS_CAPTION,
};

pub const HISTORY_LEN: usize = 60;
const DRIVE_FIXED: u32 = 3;

/// 本机固定磁盘分区实时容量快照（支持 C / D / E 等全部固定卷）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskVolume {
    pub letter: char,
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

impl DiskVolume {
    pub fn used_pct(&self) -> u32 {
        if self.total_bytes == 0 {
            return 0;
        }
        let used = self.total_bytes.saturating_sub(self.free_bytes);
        (used as f64 / self.total_bytes as f64 * 100.0).round() as u32
    }
}

/// 纯 Win32 零开销实时系统监控 + 全屏检测（真实本机 CPU / 内存 / 网速 / 多盘位 / 电池 / 时钟 / 全屏状态）
pub struct SystemMonitor {
    last_poll: Instant,
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    net_sampled: bool,
    prev_rx_bytes: u64,
    prev_tx_bytes: u64,
    prev_net_at: Instant,

    pub cpu_pct: u32,
    pub mem_pct: u32,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub battery_pct: Option<u8>,
    pub battery_charging: Option<bool>,
    pub ac_online: Option<bool>,
    pub disk_c_free: u64,
    pub disk_c_total: u64,
    pub disks: Vec<DiskVolume>,
    pub clock_hhmm: String,
    pub uptime_secs: u64,
    pub cpu_history: VecDeque<f32>,
    pub mem_history: VecDeque<f32>,
    pub gpu_history: VecDeque<f32>,
    pub rx_history: VecDeque<f32>,
    pub tx_history: VecDeque<f32>,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub disk_read_history: VecDeque<f32>,
    pub disk_write_history: VecDeque<f32>,
    pub sample_revision: u64,
    pub is_fullscreen: bool,
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

impl SystemMonitor {
    pub fn new() -> Self {
        let now = Instant::now();
        let mut s = Self {
            last_poll: now - std::time::Duration::from_secs(2),
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            net_sampled: false,
            prev_rx_bytes: 0,
            prev_tx_bytes: 0,
            prev_net_at: now,
            cpu_pct: 0,
            mem_pct: 0,
            mem_used_gb: 0.0,
            mem_total_gb: 32.0,
            rx_bps: 0.0,
            tx_bps: 0.0,
            battery_pct: None,
            battery_charging: None,
            ac_online: None,
            disk_c_free: 0,
            disk_c_total: 0,
            disks: Vec::new(),
            clock_hhmm: "00:00".into(),
            uptime_secs: 0,
            cpu_history: VecDeque::with_capacity(HISTORY_LEN),
            mem_history: VecDeque::with_capacity(HISTORY_LEN),
            gpu_history: VecDeque::with_capacity(HISTORY_LEN),
            rx_history: VecDeque::with_capacity(HISTORY_LEN),
            tx_history: VecDeque::with_capacity(HISTORY_LEN),
            disk_read_bps: 0.0,
            disk_write_bps: 0.0,
            disk_read_history: VecDeque::with_capacity(HISTORY_LEN),
            disk_write_history: VecDeque::with_capacity(HISTORY_LEN),
            sample_revision: 0,
            is_fullscreen: false,
        };
        s.poll_now(&[], None);
        s
    }

    pub fn poll_if_due(&mut self, own_hwnds: &[HWND], gpu_pct: Option<u32>) {
        if self.last_poll.elapsed().as_millis() >= 1000 {
            self.poll_now(own_hwnds, gpu_pct);
        }
    }

    fn poll_now(&mut self, own_hwnds: &[HWND], gpu_pct: Option<u32>) {
        self.last_poll = Instant::now();

        unsafe {
            // 1. 真实 CPU
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                let i = ft_to_u64(idle);
                let k = ft_to_u64(kernel);
                let u = ft_to_u64(user);
                if self.prev_kernel != 0 {
                    let di = i.saturating_sub(self.prev_idle);
                    let dk = k.saturating_sub(self.prev_kernel);
                    let du = u.saturating_sub(self.prev_user);
                    let total = dk + du;
                    if total > 0 {
                        let busy = total.saturating_sub(di);
                        self.cpu_pct = ((busy as f64 / total as f64) * 100.0).round() as u32;
                    }
                }
                self.prev_idle = i;
                self.prev_kernel = k;
                self.prev_user = u;
            }

            // 2. 真实内存
            let mut mem = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut mem).is_ok() {
                self.mem_pct = mem.dwMemoryLoad;
                let total_gb = mem.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
                let avail_gb = mem.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
                self.mem_total_gb = total_gb as f32;
                self.mem_used_gb = (total_gb - avail_gb).max(0.0) as f32;
            }

            // 3. 真实网络上下行速率（过滤回环与虚拟过滤驱动重复计数）
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut table).0 == 0 && !table.is_null() {
                let count = (*table).NumEntries as usize;
                let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
                let mut rx_sum = 0u64;
                let mut tx_sum = 0u64;
                for row in rows {
                    // IF_TYPE_ETHERNET_CSMACD = 6, IF_TYPE_IEEE80211 = 71; 排除 loopback (24) & filter
                    if (row.Type == 6 || row.Type == 71)
                        && row.InterfaceAndOperStatusFlags._bitfield & 0x01 != 0
                    {
                        rx_sum = rx_sum.saturating_add(row.InOctets);
                        tx_sum = tx_sum.saturating_add(row.OutOctets);
                    }
                }
                FreeMibTable(table as *const _);

                let dt = self.prev_net_at.elapsed().as_secs_f64();
                if self.net_sampled && dt >= 0.2 {
                    self.rx_bps = rx_sum.saturating_sub(self.prev_rx_bytes) as f64 / dt;
                    self.tx_bps = tx_sum.saturating_sub(self.prev_tx_bytes) as f64 / dt;
                }
                self.net_sampled = true;
                self.prev_rx_bytes = rx_sum;
                self.prev_tx_bytes = tx_sum;
                self.prev_net_at = Instant::now();
            }

            // 4. 真实电源与电池状态
            let mut ps = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut ps).is_ok() {
                self.ac_online = match ps.ACLineStatus {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                };
                let flag_known = ps.BatteryFlag != 255;
                if ps.BatteryLifePercent <= 100 && !(flag_known && ps.BatteryFlag & 128 != 0) {
                    self.battery_pct = Some(ps.BatteryLifePercent);
                    self.battery_charging = flag_known.then_some(ps.BatteryFlag & 8 != 0);
                } else {
                    self.battery_pct = None;
                    self.battery_charging = None;
                }
            }

            // 5. 枚举本机全部固定磁盘分区（C / D / E 等）并同步系统盘字段用于 P1 低空间提醒
            let volumes = poll_fixed_disks();
            if let Some(sys) = volumes.iter().find(|d| d.letter == 'C').or_else(|| volumes.first()) {
                self.disk_c_free = sys.free_bytes;
                self.disk_c_total = sys.total_bytes;
            }
            self.disks = volumes;

            // 5. 真实本地时钟
            let st = GetLocalTime();
            self.clock_hhmm = format!("{:02}:{:02}", st.wHour, st.wMinute);

            // 6. 前台全屏窗口检测（排除自身窗口与桌面/任务栏壳层）
            self.is_fullscreen = detect_fullscreen_foreground(own_hwnds);
            self.uptime_secs = GetTickCount64() / 1000;
        }
        self.record_sample(gpu_pct);
    }

    pub(crate) fn record_sample(&mut self, gpu_pct: Option<u32>) {
        for (history, reading) in [
            (&mut self.cpu_history, self.cpu_pct as f32),
            (&mut self.mem_history, self.mem_pct as f32),
            (&mut self.gpu_history, gpu_pct.map_or(f32::NAN, |pct| pct as f32)),
            (&mut self.rx_history, self.rx_bps as f32),
            (&mut self.tx_history, self.tx_bps as f32),
            (&mut self.disk_read_history, self.disk_read_bps as f32),
            (&mut self.disk_write_history, self.disk_write_bps as f32),
        ] {
            if history.len() == HISTORY_LEN { history.pop_front(); }
            history.push_back(reading);
        }
        self.sample_revision += 1;
    }

    pub fn disk_used_pct(&self) -> Option<u32> {
        (self.disk_c_total > 0).then(|| {
            let used = self.disk_c_total.saturating_sub(self.disk_c_free);
            (used as f64 / self.disk_c_total as f64 * 100.0).round() as u32
        })
    }

    /// 返回用于界面展示的磁盘列表（优先展示真实枚举的全部固定盘符，兼容仅填充 disk_c_* 的测试与预览数据）
    pub fn display_disks(&self) -> Vec<DiskVolume> {
        if !self.disks.is_empty() {
            return self.disks.clone();
        }
        if self.disk_c_total > 0 {
            return vec![DiskVolume {
                letter: 'C',
                label: "系统".into(),
                free_bytes: self.disk_c_free,
                total_bytes: self.disk_c_total,
            }];
        }
        Vec::new()
    }

    pub fn format_net_speed(bps: f64) -> String {
        if bps >= 1024.0 * 1024.0 * 10.0 {
            format!("{:.0}M", bps / (1024.0 * 1024.0))
        } else if bps >= 1024.0 * 1024.0 {
            format!("{:.1}M", bps / (1024.0 * 1024.0))
        } else if bps >= 1024.0 {
            format!("{:.0}K", bps / 1024.0)
        } else {
            "0K".into()
        }
    }
}

unsafe fn poll_fixed_disks() -> Vec<DiskVolume> {
    let mask = GetLogicalDrives();
    let mut out = Vec::new();
    for bit in 0..26u32 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root: [u16; 4] = [letter as u16, b':' as u16, b'\\' as u16, 0];
        if GetDriveTypeW(PCWSTR(root.as_ptr())) != DRIVE_FIXED {
            continue;
        }
        let mut free_avail = 0u64;
        let mut total_bytes = 0u64;
        if GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total_bytes),
            None,
        )
        .is_err()
            || total_bytes == 0
        {
            continue;
        }
        let mut name_buf = [0u16; 64];
        let label = if GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            Some(&mut name_buf),
            None,
            None,
            None,
            None,
        )
        .is_ok()
        {
            let len = name_buf.iter().position(|&c| c == 0).unwrap_or(name_buf.len());
            String::from_utf16_lossy(&name_buf[..len]).trim().to_string()
        } else {
            String::new()
        };
        let label = if !label.is_empty() {
            label
        } else if letter == 'C' {
            "系统".into()
        } else {
            "本地磁盘".into()
        };
        out.push(DiskVolume {
            letter,
            label,
            free_bytes: free_avail,
            total_bytes,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn samples_keep_sixty_aligned_seconds_and_read_uptime() {
        let before = unsafe { GetTickCount64() } / 1000;
        let mut mon = SystemMonitor::new();
        let after = unsafe { GetTickCount64() } / 1000;
        assert!((before..=after).contains(&mon.uptime_secs));
        for n in 0..75 {
            mon.cpu_pct = n;
            mon.mem_pct = n + 3;
            mon.rx_bps = f64::from(n) * 1024.0;
            mon.tx_bps = f64::from(n) * 512.0;
            mon.record_sample((n != 74).then_some(n + 7));
        }
        for history in [&mon.cpu_history, &mon.mem_history, &mon.gpu_history, &mon.rx_history, &mon.tx_history] {
            assert_eq!(history.len(), HISTORY_LEN);
        }
        assert_eq!(mon.cpu_history.front(), Some(&15.0));
        assert_eq!(mon.cpu_history.back(), Some(&74.0));
        assert_eq!(mon.mem_history.back(), Some(&77.0));
        assert_eq!(mon.gpu_history.front(), Some(&22.0));
        assert!(mon.gpu_history.back().unwrap().is_nan());
        assert_eq!(mon.rx_history.back(), Some(&(74.0 * 1024.0)));
    }
}

pub(crate) unsafe fn foreground_app(own_hwnds: &[HWND]) -> Option<HWND> {
    let fg = GetForegroundWindow();
    if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
        return None;
    }
    if own_hwnds.iter().any(|h| *h == fg) {
        return None;
    }

    let mut cls_buf = [0u16; 128];
    let len = GetClassNameW(fg, &mut cls_buf) as usize;
    let cls = String::from_utf16_lossy(&cls_buf[..len]);
    if matches!(
        cls.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
    ) {
        return None;
    }
    Some(fg)
}

unsafe fn detect_fullscreen_foreground(own_hwnds: &[HWND]) -> bool {
    let Some(fg) = foreground_app(own_hwnds) else { return false; };

    let mut wr = RECT::default();
    if GetWindowRect(fg, &mut wr).is_err() {
        return false;
    }
    let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
        return false;
    }
    let mon = mi.rcMonitor;

    let covers_mon = wr.left <= mon.left + 2
        && wr.top <= mon.top + 2
        && wr.right >= mon.right - 2
        && wr.bottom >= mon.bottom - 2;
    if !covers_mon {
        return false;
    }

    let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
    let has_caption = (style & WS_CAPTION.0) == WS_CAPTION.0;
    if !has_caption {
        return true;
    }

    // 即使保留了 WS_CAPTION 位，若客户区完整覆盖整个显示器也判定为全屏（如部分播放器/无边框游戏）
    let mut cr = RECT::default();
    if GetClientRect(fg, &mut cr).is_ok() {
        let mut tl = POINT { x: cr.left, y: cr.top };
        let mut br = POINT { x: cr.right, y: cr.bottom };
        let _ = ClientToScreen(fg, &mut tl);
        let _ = ClientToScreen(fg, &mut br);
        return tl.x <= mon.left + 2
            && tl.y <= mon.top + 2
            && br.x >= mon.right - 2
            && br.y >= mon.bottom - 2;
    }
    false
}
