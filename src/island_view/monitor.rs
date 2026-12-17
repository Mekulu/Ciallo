use super::*;
use crate::assets::fonts::FontSystem;
use crate::config::MonitorCardConfig;
use crate::design::{
    colors::ColorRole,
    context::UiCtx as StyleContext,
    text::{TextInk, TextScale},
};
use crate::file_shelf_icons::ICON_SIZE;
use crate::graphics::theme::{self, AccentRole, SurfaceRole, TextRole};
use crate::primitives::{
    draw_icon_battery, draw_icon_bolt, draw_icon_gear, linear_color_gradient,
};
use crate::proc_monitor::{
    bin_core_loads, format_io_rate, format_mbps, format_mem_compact, format_mem_short,
    ProcessUsage,
};
use crate::sysmon::{DiskVolume, HISTORY_LEN};
use crate::tasklet_monitor::temperature_ink;
use crate::ui::{
    draw_liquid_segmented, draw_plugin_icon, draw_segmented_animated, lerp_color,
    PluginIconKind,
};
use skia_safe::paint::{Cap, Style};
use skia_safe::{
    images, AlphaType, BlurStyle, ColorType, Data, Image, ImageInfo, MaskFilter,
};
use std::collections::VecDeque;

pub(super) const MONITOR_ROW_H: f32 = 62.0;
pub(super) const MONITOR_COCKPIT_W: f32 = 628.0;
pub(super) const PROC_SEG_W: f32 = 138.0;
pub(super) const PROC_SEG_ITEM_W: f32 = (PROC_SEG_W - 4.0) / 3.0;

const HEADER_H: f32 = 34.0;
const LEFT_W: f32 = 248.0;
const COL_GAP: f32 = 10.0;
const CPU_TILE_H: f32 = 104.0;
const GPU_TILE_H: f32 = 76.0;
const MEM_TILE_H: f32 = 76.0;
const IO_ROW_H: f32 = 32.0;
const WAVE_H: f32 = 122.0;
const PROC_MIN_H: f32 = 222.0;
const PROC_ROW_H: f32 = 34.0;
const BOTTOM_STRIP_H: f32 = 32.0;
const DISK_PAIR_H: f32 = 50.0;
const DISK_PAIR_GAP: f32 = 10.0;
const MAX_SHELL_H: f32 = 460.0;

/// 左侧脉搏脊柱与右上波形舞台的聚焦通道
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MonitorChannel {
    Cpu,
    Gpu,
    Memory,
    Disk,
    Network,
}

impl MonitorChannel {
    fn title(self) -> &'static str {
        match self {
            Self::Cpu => "CPU 实时脉冲",
            Self::Gpu => "显卡实时脉冲",
            Self::Memory => "内存实时脉冲",
            Self::Disk => "磁盘读写脉冲",
            Self::Network => "网络流量脉冲",
        }
    }

    fn accent_role(self) -> AccentRole {
        match self {
            Self::Cpu => AccentRole::Cyan,
            Self::Gpu => AccentRole::Purple,
            Self::Memory => AccentRole::Blue,
            Self::Disk => AccentRole::Pink,
            Self::Network => AccentRole::Cyan,
        }
    }

    pub(crate) fn linked_proc_sort(self) -> Option<ProcSort> {
        match self {
            Self::Cpu => Some(ProcSort::Cpu),
            Self::Memory => Some(ProcSort::Memory),
            Self::Gpu => Some(ProcSort::Gpu),
            Self::Disk | Self::Network => None,
        }
    }
}

/// 右下应用聚光榜排序维度
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcSort {
    Cpu,
    Memory,
    Gpu,
}

impl ProcSort {
    pub(crate) const ALL: [Self; 3] = [Self::Cpu, Self::Memory, Self::Gpu];
    pub(crate) const LABELS: [&'static str; 3] = ["CPU", "内存", "GPU"];

    pub(crate) fn index(self) -> usize {
        match self {
            Self::Cpu => 0,
            Self::Memory => 1,
            Self::Gpu => 2,
        }
    }

    fn accent_role(self) -> AccentRole {
        match self {
            Self::Cpu => AccentRole::Cyan,
            Self::Memory => AccentRole::Blue,
            Self::Gpu => AccentRole::Purple,
        }
    }
}

struct CockpitLayout {
    cpu: bool,
    gpu: bool,
    mem: bool,
    disk_io: bool,
    net: bool,
    chart: bool,
    processes: bool,
    battery: bool,
    disks_count: usize,
    disk_temps_count: usize,
    show_disks_extra: bool,
}

impl CockpitLayout {
    fn new(card: &MonitorCardConfig, mon: &SystemMonitor, hw: &HardwareSnapshot) -> Self {
        let disks_count = if card.disk { mon.display_disks().len() } else { 0 };
        let disk_temps_count = if card.disk_temp { hw.disk_temps.len() } else { 0 };
        Self {
            cpu: card.cpu,
            gpu: card.gpu,
            mem: card.mem,
            disk_io: card.disk_io,
            net: card.net,
            chart: card.chart,
            processes: card.processes,
            battery: card.battery && mon.battery_pct.is_some(),
            disks_count,
            disk_temps_count,
            show_disks_extra: disks_count > 0 || disk_temps_count > 0,
        }
    }

    fn has_left(&self) -> bool {
        self.cpu || self.gpu || self.mem || self.disk_io || self.net
    }

    fn has_right(&self) -> bool {
        self.chart || self.processes
    }

    fn dual_column(&self) -> bool {
        self.has_left() && self.has_right()
    }

    fn panel_width(&self) -> f32 {
        if self.dual_column() {
            MONITOR_COCKPIT_W
        } else {
            metrics::WORKSPACE_W
        }
    }

    fn left_height(&self) -> f32 {
        if !self.has_left() {
            return 0.0;
        }
        let mut h = 16.0; // 上下内边距 8+8
        let mut tiles = 0usize;
        if self.cpu {
            h += CPU_TILE_H;
            tiles += 1;
        }
        if self.gpu {
            h += GPU_TILE_H;
            tiles += 1;
        }
        if self.mem {
            h += MEM_TILE_H;
            tiles += 1;
        }
        if tiles > 1 {
            h += (tiles - 1) as f32 * 4.0;
        }
        let io_rows = usize::from(self.disk_io) + usize::from(self.net);
        if io_rows > 0 {
            if tiles > 0 {
                h += 6.0;
            }
            h += io_rows as f32 * IO_ROW_H + io_rows.saturating_sub(1) as f32 * 2.0;
        }
        h
    }

    fn right_min_height(&self) -> f32 {
        match (self.chart, self.processes) {
            (true, true) => WAVE_H + 8.0 + PROC_MIN_H,
            (true, false) => WAVE_H.max(156.0),
            (false, true) => PROC_MIN_H,
            (false, false) => 0.0,
        }
    }

    fn stage_height(&self) -> f32 {
        if self.dual_column() {
            self.left_height().max(self.right_min_height())
        } else {
            self.left_height().max(self.right_min_height())
        }
    }

    fn has_bottom_strip(&self) -> bool {
        self.battery || self.show_disks_extra
    }

    fn extra_storage_height(&self) -> f32 {
        if !self.show_disks_extra {
            return 0.0;
        }
        let mut h = 20.0;
        let mut parts = 0usize;
        if self.disks_count > 0 {
            let rows = self.disks_count.div_ceil(2);
            h += rows as f32 * DISK_PAIR_H + rows.saturating_sub(1) as f32 * DISK_PAIR_GAP;
            parts += 1;
        }
        if self.disk_temps_count > 0 {
            if parts > 0 {
                h += 10.0;
            }
            let temp_rows = self.disk_temps_count.div_ceil(2);
            h += 18.0 + temp_rows as f32 * 22.0;
        }
        h
    }

    fn primary_content_height(&self) -> f32 {
        let stage = self.stage_height();
        let strip = if self.has_bottom_strip() {
            BOTTOM_STRIP_H + if stage > 0.0 { 8.0 } else { 0.0 }
        } else {
            0.0
        };
        stage + strip
    }

    fn total_content_height(&self) -> f32 {
        let base = self.primary_content_height();
        let extra = self.extra_storage_height();
        if extra > 0.0 {
            base + if base > 0.0 { 8.0 } else { 0.0 } + extra + 2.0
        } else {
            base + 2.0
        }
    }

    fn shell_height(&self) -> f32 {
        // 默认壳体严格贴合主驾驶舱 + 底带（约 456 DIP，一屏完整展示零滚动），
        // 扩展多盘容量条位于下方滚轮展开区，不撑爆主屏高度。
        (30.0 + HEADER_H + self.primary_content_height()).clamp(156.0, MAX_SHELL_H)
    }

    fn resolve_channel(&self, current: MonitorChannel) -> MonitorChannel {
        let enabled = |ch: MonitorChannel| match ch {
            MonitorChannel::Cpu => self.cpu,
            MonitorChannel::Gpu => self.gpu,
            MonitorChannel::Memory => self.mem,
            MonitorChannel::Disk => self.disk_io,
            MonitorChannel::Network => self.net,
        };
        if enabled(current) {
            return current;
        }
        for fallback in [
            MonitorChannel::Cpu,
            MonitorChannel::Gpu,
            MonitorChannel::Memory,
            MonitorChannel::Disk,
            MonitorChannel::Network,
        ] {
            if enabled(fallback) {
                return fallback;
            }
        }
        MonitorChannel::Cpu
    }
}

impl IslandView {
    pub(crate) fn sync_monitor_geometry(
        &mut self,
        store: &ConfigStore,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        main_w: f32,
    ) {
        let visible = store.cfg.monitor_overview_visible();
        let was_visible = std::mem::replace(&mut self.monitor_row_visible, visible);
        if !visible && !was_visible {
            return;
        }
        if !visible && self.overview_sub == OverviewSubView::Monitor {
            self.set_overview_sub(OverviewSubView::Main, main_w);
        }
        let layout = CockpitLayout::new(&store.cfg.monitor.card, mon, hw);
        let width = layout.panel_width();
        let height = layout.shell_height();
        let old_width = std::mem::replace(&mut self.monitor_width, width);
        let old_height = std::mem::replace(&mut self.monitor_height, height);
        let changed = match self.overview_sub {
            OverviewSubView::Main => was_visible != visible,
            OverviewSubView::Monitor => height != old_height || width != old_width,
            _ => false,
        };
        if changed && self.mode == IslandMode::Workspace && self.active_tab == 0 {
            self.shell.transition(
                self.pose_for_mode(IslandMode::Workspace, main_w),
                ShellIntent::SideExpand,
            );
        }
    }

    pub(crate) fn select_monitor_channel(&mut self, channel: MonitorChannel) {
        self.monitor_channel = channel;
        if let Some(sort) = channel.linked_proc_sort() {
            self.select_monitor_proc_sort(sort);
        }
    }

    pub(crate) fn select_monitor_proc_sort(&mut self, sort: ProcSort) {
        self.monitor_proc_sort = sort;
        self.monitor_proc_slider
            .select(sort.index(), PROC_SEG_ITEM_W, PROC_SEG_ITEM_W);
    }

    pub(super) fn draw_monitor_overview_row(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        cfg: &MonitorCardConfig,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        if self.hovered == Some(ClickTarget::OverviewMonitorRow) {
            theme::draw_surface(canvas, rect, 14.0, SurfaceRole::NestedCard);
        }
        let fonts = &self.assets.fonts;
        let x = rect.left + 38.0;
        let available = rect.width() - 176.0;
        let cpu_accent = theme::status_icon(theme::fill_accent(AccentRole::Cyan));
        draw_plugin_icon(
            canvas,
            PluginIconKind::Monitor,
            rect.left + 16.0,
            rect.center_y(),
            18.0,
            cpu_accent,
        );
        fonts.draw_text(
            canvas,
            "性能监控",
            x,
            rect.top + 11.0,
            available,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
        );
        let mut data = Vec::with_capacity(5);
        if cfg.mem {
            data.push(format!("内存 {}%", mon.mem_pct));
        }
        if let Some(gpu) = hw.gpu_pct.filter(|_| cfg.gpu) {
            data.push(format!("显卡 {gpu}%"));
        }
        if let Some(temp) = hw
            .cpu_temp_c
            .filter(|value| cfg.temperature && value.is_finite())
        {
            data.push(format!("{temp:.0}°C"));
        }
        if cfg.net {
            data.push(format!("↓{}", SystemMonitor::format_net_speed(mon.rx_bps)));
        }
        if let Some(disk) = mon.disk_used_pct().filter(|_| cfg.disk) {
            data.push(format!("C 盘 {disk}%"));
        }
        let subtitle = if data.is_empty() {
            "CPU 占用与应用监测".into()
        } else {
            data.join(" · ")
        };
        fonts.draw_text(
            canvas,
            &subtitle,
            x,
            rect.top + 33.0,
            available,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
        );
        let spark = Rect::from_xywh(rect.right - 123.0, rect.center_y() - 9.0, 48.0, 18.0);
        draw_history(canvas, spark, &mon.cpu_history, 100.0, cpu_accent, true, 1.35);
        fonts.draw_text_centered_y(
            canvas,
            &format!("{}%", mon.cpu_pct),
            rect.right - 68.0,
            rect.center_y(),
            42.0,
            &design_ctx
                .text(TextScale::ProminentReading, TextInk::Role(TextRole::Primary))
                .align(TextAlign::Right),
        );
        if interactive {
            self.register_btn(rect, 14.0, ClickTarget::OverviewMonitorRow);
        }
    }

    pub(super) fn render_overview_monitor(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        cfg: &MonitorCardConfig,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        // 1. 极简顶栏（位于滚动裁剪外，为液态按钮预留完整溢出缓冲带）
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        fonts.draw_text_centered_y(
            canvas,
            "性能监控",
            back.right + 10.0,
            back.center_y(),
            140.0,
            &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)),
        );

        let settings = Rect::from_xywh(body.right - 28.0, body.top, 28.0, 28.0);
        let set_hov = self.hovered == Some(ClickTarget::MonitorSettings);
        self.liquid.button_with(
            canvas,
            ClickTarget::MonitorSettings,
            settings,
            14.0,
            ButtonStyle::ghost(),
            set_hov,
            interactive,
            |c, r| {
                draw_icon_gear(
                    c,
                    r.center_x(),
                    r.center_y(),
                    15.5,
                    theme::text(TextRole::Primary),
                );
            },
        );
        if interactive {
            self.register_btn(settings, 14.0, ClickTarget::MonitorSettings);
        }

        // 顶栏右侧精致运行时间 / 时钟信息（不另占整行底栏高度）
        let meta_parts = header_meta_text(cfg, mon);
        if !meta_parts.is_empty() {
            let meta_w = (settings.left - (back.right + 128.0)).max(60.0);
            fonts.draw_text_centered_y(
                canvas,
                &meta_parts,
                settings.left - meta_w - 10.0,
                back.center_y(),
                meta_w,
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary))
                    .align(TextAlign::Right),
            );
        }

        // 2. 布局计算与双层同步滚动裁剪（Skia 画布 + iOS 27 GPU 覆盖层）
        let layout = CockpitLayout::new(cfg, mon, hw);
        let active_channel = layout.resolve_channel(self.monitor_channel);
        let list = Rect::new(body.left, body.top + HEADER_H, body.right, body.bottom);
        self.monitor_scroll_max = (layout.total_content_height() - list.height()).max(0.0);
        self.monitor_scroll = self.monitor_scroll.clamp(0.0, self.monitor_scroll_max);
        let y0 = list.top - self.monitor_scroll;

        // 横向留出 10 DIP 液态溢出缓冲带（严格位于面板 18 DIP 外边距之内）
        let clip_rect = Rect::new(list.left - 10.0, list.top - 2.0, list.right + 10.0, list.bottom + 2.0);
        canvas.save();
        canvas.clip_rect(clip_rect, ClipOp::Intersect, true);
        let _cov_clip = crate::graphics::ios27::clip_rect(canvas, clip_rect, ClipOp::Intersect, true);

        let stage_h = layout.stage_height();
        let mut cursor_y = y0;

        if stage_h > 0.0 {
            if layout.dual_column() {
                let left_rect = Rect::from_xywh(list.left, cursor_y, LEFT_W, stage_h);
                let right_x = left_rect.right + COL_GAP;
                let right_rect = Rect::from_xywh(right_x, cursor_y, list.right - right_x, stage_h);
                self.draw_left_spine(
                    canvas,
                    fonts,
                    left_rect,
                    list,
                    &layout,
                    cfg,
                    mon,
                    hw,
                    active_channel,
                    interactive,
                );
                self.draw_right_stage(
                    canvas,
                    fonts,
                    right_rect,
                    list,
                    &layout,
                    mon,
                    hw,
                    active_channel,
                    interactive,
                );
            } else if layout.has_left() {
                let single = Rect::from_xywh(list.left, cursor_y, list.width(), stage_h);
                self.draw_left_spine(
                    canvas,
                    fonts,
                    single,
                    list,
                    &layout,
                    cfg,
                    mon,
                    hw,
                    active_channel,
                    interactive,
                );
            } else if layout.has_right() {
                let single = Rect::from_xywh(list.left, cursor_y, list.width(), stage_h);
                self.draw_right_stage(
                    canvas,
                    fonts,
                    single,
                    list,
                    &layout,
                    mon,
                    hw,
                    active_channel,
                    interactive,
                );
            }
            cursor_y += stage_h;
        }

        // 3. 底部硬件紧凑状态带（电量 + 存储/硬盘温度快览）
        if layout.has_bottom_strip() {
            if stage_h > 0.0 {
                cursor_y += 8.0;
            }
            let strip_rect = Rect::from_xywh(list.left, cursor_y, list.width(), BOTTOM_STRIP_H);
            self.draw_bottom_hardware_strip(canvas, fonts, strip_rect, list, &layout, cfg, mon, hw, interactive);
            cursor_y += BOTTOM_STRIP_H;
        }

        // 4. 下方滚动扩展区：多盘位容量条 + NVMe 硬盘温度详单（零功能回退）
        let extra_h = layout.extra_storage_height();
        if extra_h > 0.0 {
            cursor_y += 8.0;
            let extra_rect = Rect::from_xywh(list.left, cursor_y, list.width(), extra_h);
            draw_storage_thermal_card(canvas, fonts, extra_rect, cfg, mon, hw);
        }

        drop(_cov_clip);
        canvas.restore();

        let track = Rect::new(list.left, list.top, list.right + 10.0, list.bottom);
        self.scrollbars.draw(canvas, super::ScrollArea::Monitor, track, layout.total_content_height(),
            self.monitor_scroll, interactive);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_left_spine(
        &mut self,
        canvas: &Canvas,
        fonts: &FontSystem,
        rect: Rect,
        viewport: Rect,
        layout: &CockpitLayout,
        cfg: &MonitorCardConfig,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        active: MonitorChannel,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        theme::draw_surface(canvas, rect, 16.0, SurfaceRole::GroupCard);

        let pad = 8.0;
        let ix = rect.left + pad;
        let iw = rect.width() - pad * 2.0;
        let mut y = rect.top + pad;
        let mut drew_tile = false;

        let draw_sep = |canvas: &Canvas, sep_y: f32| {
            let mut paint = Paint::default();
            paint.set_color(theme::separator(20));
            canvas.draw_rect(Rect::new(ix + 6.0, sep_y, ix + iw - 6.0, sep_y + 0.75), &paint);
        };

        // --- CPU 脉搏块（微环 + 睿频/温度 + 16 核动态均衡柱） ---
        if layout.cpu {
            let tile = Rect::from_xywh(ix, y, iw, CPU_TILE_H);
            let selected = layout.chart && active == MonitorChannel::Cpu;
            let target = ClickTarget::MonitorChannel(MonitorChannel::Cpu);
            let hovered = self.hovered.as_ref() == Some(&target);
            draw_spine_tile_bg(canvas, tile, 12.0, selected, hovered);

            let cpu_col = load_accent_color(AccentRole::Cyan, Some(mon.cpu_pct));
            draw_cockpit_ring(
                canvas,
                fonts,
                tile.left + 26.0,
                tile.top + 29.0,
                38.0,
                Some(mon.cpu_pct),
                cpu_col,
            );

            let tx = tile.left + 52.0;
            let tw = tile.right - tx - 8.0;
            fonts.draw_text_centered_y(
                canvas,
                "CPU",
                tx,
                tile.top + 18.0,
                56.0,
                &design_ctx
                    .text(TextScale::Label, TextInk::Role(TextRole::Primary))
                    .emphasized(selected),
            );

            // 右上：实时主频 GHz（无主频时退化显示峰值）
            let peak = series_peak(&mon.cpu_history);
            let right_top = hw
                .cpu_freq_ghz
                .filter(|v| v.is_finite() && *v > 0.2)
                .map(|ghz| format!("{ghz:.2} GHz"))
                .or_else(|| peak.map(|p| format!("峰值 {p:.0}%")))
                .unwrap_or_default();
            if !right_top.is_empty() {
                fonts.draw_text_centered_y(
                    canvas,
                    &right_top,
                    tx + 44.0,
                    tile.top + 18.0,
                    tw - 44.0,
                    &design_ctx
                        .text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))
                        .align(TextAlign::Right),
                );
            }

            // 第二行：温度 / 功耗 / 逻辑核心数
            let mut sub_parts = Vec::with_capacity(2);
            let mut hot = false;
            if cfg.temperature {
                if let Some(t) = hw.cpu_temp_c.filter(|v| v.is_finite()) {
                    hot = t >= 80.0;
                    sub_parts.push(format!("{t:.0}°C"));
                } else if let Some(w) = hw.cpu_power_w.filter(|v| v.is_finite()) {
                    sub_parts.push(format!("{w:.0}W"));
                }
            }
            let cores = hw.logical_cores;
            if cores > 0 {
                sub_parts.push(format!("{cores} 核"));
            }
            let sub = if sub_parts.is_empty() {
                "处理器负载".into()
            } else {
                sub_parts.join(" · ")
            };
            let sub_ink = if hot {
                TextInk::Color(theme::status_text(temperature_ink(
                    hw.cpu_temp_c.unwrap_or(0.0),
                )))
            } else {
                TextInk::Role(TextRole::Tertiary)
            };
            fonts.draw_text_centered_y(
                canvas,
                &sub,
                tx,
                tile.top + 37.5,
                tw,
                &design_ctx.text(TextScale::SmallReading, sub_ink),
            );

            // 下半部：16 核全景均衡柱
            let eq_label_y = tile.top + 62.0;
            fonts.draw_text_centered_y(
                canvas,
                "核心脉动",
                tile.left + 8.0,
                eq_label_y,
                84.0,
                &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary)),
            );
            if let Some(p) = peak {
                fonts.draw_text_centered_y(
                    canvas,
                    &format!("峰值 {p:.0}%"),
                    tile.right - 88.0,
                    eq_label_y,
                    80.0,
                    &design_ctx
                        .text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary))
                        .align(TextAlign::Right),
                );
            }
            let eq_rect = Rect::from_xywh(tile.left + 8.0, tile.top + 73.0, tile.width() - 16.0, 21.0);
            let binned = if !hw.core_loads.is_empty() {
                bin_core_loads(&hw.core_loads, 16)
            } else {
                vec![mon.cpu_pct as f32; 8]
            };
            draw_core_equalizer(canvas, eq_rect, &binned, AccentRole::Cyan);

            if interactive {
                let mut hit = tile;
                if hit.intersect(viewport) {
                    self.register_btn(hit, 12.0, target);
                }
            }
            y += CPU_TILE_H;
            drew_tile = true;
        }

        // --- GPU 脉搏块（微环 + 温度/型号 + 专用显存条） ---
        if layout.gpu {
            if drew_tile {
                draw_sep(canvas, y + 2.0);
                y += 4.0;
            }
            let tile = Rect::from_xywh(ix, y, iw, GPU_TILE_H);
            let selected = layout.chart && active == MonitorChannel::Gpu;
            let target = ClickTarget::MonitorChannel(MonitorChannel::Gpu);
            let hovered = self.hovered.as_ref() == Some(&target);
            draw_spine_tile_bg(canvas, tile, 12.0, selected, hovered);

            let gpu_col = load_accent_color(AccentRole::Purple, hw.gpu_pct);
            draw_cockpit_ring(
                canvas,
                fonts,
                tile.left + 26.0,
                tile.top + 28.0,
                36.0,
                hw.gpu_pct,
                gpu_col,
            );

            let tx = tile.left + 52.0;
            let tw = tile.right - tx - 8.0;
            fonts.draw_text_centered_y(
                canvas,
                "显卡",
                tx,
                tile.top + 18.0,
                52.0,
                &design_ctx
                    .text(TextScale::Label, TextInk::Role(TextRole::Primary))
                    .emphasized(selected),
            );
            let gpu_right = hw
                .gpu_temp_c
                .filter(|v| v.is_finite())
                .map(|t| format!("{t:.0}°C"))
                .or_else(|| hw.gpu_name.clone())
                .or_else(|| series_peak(&mon.gpu_history).map(|p| format!("峰值 {p:.0}%")))
                .unwrap_or_default();
            if !gpu_right.is_empty() {
                fonts.draw_text_centered_y(
                    canvas,
                    &gpu_right,
                    tx + 40.0,
                    tile.top + 18.0,
                    tw - 40.0,
                    &design_ctx
                        .text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))
                        .align(TextAlign::Right),
                );
            }

            let (vram_label, vram_text, vram_pct) = match (hw.gpu_vram_used_gb, hw.gpu_vram_total_gb) {
                (Some(used), Some(total)) if total > 0.05 => (
                    "显存",
                    format!("{used:.1} / {total:.1} GB"),
                    ((used / total) * 100.0).clamp(0.0, 100.0).round() as u32,
                ),
                (Some(used), None) => ("显存", format!("{used:.1} GB"), hw.gpu_pct.unwrap_or(0)),
                (None, Some(total)) if total > 0.05 => ("显存", format!("共 {total:.1} GB"), hw.gpu_pct.unwrap_or(0)),
                _ => (
                    "状态",
                    if hw.gpu_pct.is_some() {
                        "实时负载".into()
                    } else {
                        "等待读数".into()
                    },
                    hw.gpu_pct.unwrap_or(0),
                ),
            };
            fonts.draw_text_centered_y(
                canvas,
                vram_label,
                tx,
                tile.top + 37.5,
                40.0,
                &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary)),
            );
            fonts.draw_text_centered_y(
                canvas,
                &vram_text,
                tx + 34.0,
                tile.top + 37.5,
                tw - 34.0,
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary))
                    .align(TextAlign::Right),
            );

            let bar = Rect::from_xywh(tile.left + 8.0, tile.top + 59.0, tile.width() - 16.0, 4.5);
            draw_slim_bar(canvas, bar, vram_pct, gpu_col);

            if interactive {
                let mut hit = tile;
                if hit.intersect(viewport) {
                    self.register_btn(hit, 12.0, target);
                }
            }
            y += GPU_TILE_H;
            drew_tile = true;
        }

        // --- 内存脉搏块（微环 + 可用 GB + 已用容量条） ---
        if layout.mem {
            if drew_tile {
                draw_sep(canvas, y + 2.0);
                y += 4.0;
            }
            let tile = Rect::from_xywh(ix, y, iw, MEM_TILE_H);
            let selected = layout.chart && active == MonitorChannel::Memory;
            let target = ClickTarget::MonitorChannel(MonitorChannel::Memory);
            let hovered = self.hovered.as_ref() == Some(&target);
            draw_spine_tile_bg(canvas, tile, 12.0, selected, hovered);

            let mem_col = load_accent_color(AccentRole::Blue, Some(mon.mem_pct));
            draw_cockpit_ring(
                canvas,
                fonts,
                tile.left + 26.0,
                tile.top + 28.0,
                36.0,
                Some(mon.mem_pct),
                mem_col,
            );

            let tx = tile.left + 52.0;
            let tw = tile.right - tx - 8.0;
            fonts.draw_text_centered_y(
                canvas,
                "内存",
                tx,
                tile.top + 18.0,
                48.0,
                &design_ctx
                    .text(TextScale::Label, TextInk::Role(TextRole::Primary))
                    .emphasized(selected),
            );
            let avail_gb = (mon.mem_total_gb - mon.mem_used_gb).max(0.0);
            fonts.draw_text_centered_y(
                canvas,
                &format!("可用 {avail_gb:.1} GB"),
                tx + 40.0,
                tile.top + 18.0,
                tw - 40.0,
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))
                    .align(TextAlign::Right),
            );

            fonts.draw_text_centered_y(
                canvas,
                "已用",
                tx,
                tile.top + 37.5,
                36.0,
                &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary)),
            );
            fonts.draw_text_centered_y(
                canvas,
                &format!("{:.1} / {:.1} GB", mon.mem_used_gb, mon.mem_total_gb),
                tx + 34.0,
                tile.top + 37.5,
                tw - 34.0,
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary))
                    .align(TextAlign::Right),
            );

            let bar = Rect::from_xywh(tile.left + 8.0, tile.top + 59.0, tile.width() - 16.0, 4.5);
            draw_slim_bar(canvas, bar, mon.mem_pct, mem_col);

            if interactive {
                let mut hit = tile;
                if hit.intersect(viewport) {
                    self.register_btn(hit, 12.0, target);
                }
            }
            y += MEM_TILE_H;
            drew_tile = true;
        }

        // --- 紧凑 I/O 微行（磁盘读写 & 网络上下行，均可点选联动右侧波形） ---
        if layout.disk_io || layout.net {
            if drew_tile {
                draw_sep(canvas, y + 3.0);
                y += 6.0;
            }
            if layout.disk_io {
                let row = Rect::from_xywh(ix, y, iw, IO_ROW_H);
                let selected = layout.chart && active == MonitorChannel::Disk;
                let target = ClickTarget::MonitorChannel(MonitorChannel::Disk);
                let hovered = self.hovered.as_ref() == Some(&target);
                draw_spine_tile_bg(canvas, row, 9.0, selected, hovered);

                let cy = row.center_y();
                let pink = theme::status_icon(theme::fill_accent(AccentRole::Pink));
                draw_dot(canvas, row.left + 10.0, cy, 2.8, pink);
                fonts.draw_text_centered_y(
                    canvas,
                    "磁盘",
                    row.left + 18.0,
                    cy,
                    32.0,
                    &design_ctx
                        .text(TextScale::Caption, TextInk::Role(TextRole::Primary))
                        .emphasized(selected),
                );
                let io_str = format!(
                    "读 {} · 写 {}",
                    short_rate(hw.disk_read_bps),
                    short_rate(hw.disk_write_bps)
                );
                fonts.draw_text_centered_y(
                    canvas,
                    &io_str,
                    row.left + 48.0,
                    cy,
                    row.width() - 84.0,
                    &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)),
                );
                let act_ink = if hw.disk_active_pct >= 80 {
                    TextInk::Accent(AccentRole::Pink)
                } else {
                    TextInk::Role(TextRole::Tertiary)
                };
                fonts.draw_text_centered_y(
                    canvas,
                    &format!("{}%", hw.disk_active_pct),
                    row.right - 38.0,
                    cy,
                    30.0,
                    &design_ctx
                        .text(TextScale::SmallReading, act_ink)
                        .align(TextAlign::Right),
                );
                if interactive {
                    let mut hit = row;
                    if hit.intersect(viewport) {
                        self.register_btn(hit, 9.0, target);
                    }
                }
                y += IO_ROW_H + 2.0;
            }

            if layout.net {
                let row = Rect::from_xywh(ix, y, iw, IO_ROW_H);
                let selected = layout.chart && active == MonitorChannel::Network;
                let target = ClickTarget::MonitorChannel(MonitorChannel::Network);
                let hovered = self.hovered.as_ref() == Some(&target);
                draw_spine_tile_bg(canvas, row, 9.0, selected, hovered);

                let cy = row.center_y();
                let cyan = theme::status_icon(theme::fill_accent(AccentRole::Cyan));
                draw_dot(canvas, row.left + 10.0, cy, 2.8, cyan);
                fonts.draw_text_centered_y(
                    canvas,
                    "网络",
                    row.left + 18.0,
                    cy,
                    32.0,
                    &design_ctx
                        .text(TextScale::Caption, TextInk::Role(TextRole::Primary))
                        .emphasized(selected),
                );

                // 下载 / 上传彩色微箭头（中间以轻量间隔点区分）
                let rx_str = SystemMonitor::format_net_speed(mon.rx_bps);
                let tx_str = SystemMonitor::format_net_speed(mon.tx_bps);
                let mut cur_x = row.left + 48.0;
                let sep_spec = design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary));
                for (idx, (arrow, role, val)) in [
                    ("↓", AccentRole::Cyan, rx_str.as_str()),
                    ("↑", AccentRole::Green, tx_str.as_str()),
                ]
                .into_iter()
                .enumerate()
                {
                    if idx > 0 {
                        fonts.draw_text_centered_y(canvas, "·", cur_x, cy, 8.0, &sep_spec);
                        cur_x += 7.0;
                    }
                    fonts.draw_text_centered_y(
                        canvas,
                        arrow,
                        cur_x,
                        cy,
                        9.0,
                        &design_ctx.text(TextScale::Micro, TextInk::Accent(role)),
                    );
                    let spec =
                        design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary));
                    let vw = fonts.measure_width(val, &spec).ceil().min(44.0);
                    fonts.draw_text_centered_y(canvas, val, cur_x + 8.5, cy, vw + 2.0, &spec);
                    cur_x += vw + 11.0;
                }

                let peak_bps = mon
                    .rx_history
                    .iter()
                    .zip(&mon.tx_history)
                    .map(|(&r, &t)| (r.max(0.0) + t.max(0.0)) as f64)
                    .fold(mon.rx_bps + mon.tx_bps, f64::max);
                let peak_short = compact_mbps_badge(peak_bps);
                fonts.draw_text_centered_y(
                    canvas,
                    &peak_short,
                    row.right - 58.0,
                    cy,
                    50.0,
                    &design_ctx
                        .text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary))
                        .align(TextAlign::Right),
                );

                if interactive {
                    let mut hit = row;
                    if hit.intersect(viewport) {
                        self.register_btn(hit, 9.0, target);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_right_stage(
        &mut self,
        canvas: &Canvas,
        fonts: &FontSystem,
        rect: Rect,
        viewport: Rect,
        layout: &CockpitLayout,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        active: MonitorChannel,
        interactive: bool,
    ) {
        match (layout.chart, layout.processes) {
            (true, true) => {
                let wave_rect = Rect::from_xywh(rect.left, rect.top, rect.width(), WAVE_H);
                let proc_top = wave_rect.bottom + 8.0;
                let proc_rect =
                    Rect::new(rect.left, proc_top, rect.right, rect.bottom.max(proc_top + PROC_MIN_H));
                draw_pulse_stage(canvas, fonts, wave_rect, active, mon, hw);
                self.draw_process_spotlight(canvas, fonts, proc_rect, viewport, mon, hw, interactive);
            }
            (true, false) => {
                draw_pulse_stage(canvas, fonts, rect, active, mon, hw);
            }
            (false, true) => {
                self.draw_process_spotlight(canvas, fonts, rect, viewport, mon, hw, interactive);
            }
            (false, false) => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_process_spotlight(
        &mut self,
        canvas: &Canvas,
        fonts: &FontSystem,
        rect: Rect,
        viewport: Rect,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        theme::draw_surface(canvas, rect, 16.0, SurfaceRole::GroupCard);

        // 顶栏：标题 + Ciallo 液态分段胶囊 [CPU | 内存 | GPU]
        let head_cy = rect.top + 20.0;
        let sort = self.monitor_proc_sort;
        let dot_col = theme::status_icon(theme::fill_accent(sort.accent_role()));
        draw_dot(canvas, rect.left + 14.0, head_cy, 3.0, dot_col);
        fonts.draw_text_centered_y(
            canvas,
            "应用占用",
            rect.left + 23.0,
            head_cy,
            96.0,
            &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)),
        );

        let seg = Rect::from_xywh(rect.right - PROC_SEG_W - 10.0, head_cy - 12.0, PROC_SEG_W, 24.0);
        let selected = sort.index();
        let hovered = match self.hovered {
            Some(ClickTarget::MonitorProcSort(s)) => Some(s.index()),
            _ => None,
        };
        let pose = if interactive && self.liquid.enabled() {
            self.liquid.tabs(
                "monitor.proc_tab",
                crate::control_widgets::segment_boxes(seg, 3),
                seg,
                selected,
                true,
            )
        } else {
            None
        };
        let seg_rects = if let Some(pose) = pose {
            draw_liquid_segmented(
                canvas,
                fonts,
                seg,
                &ProcSort::LABELS,
                selected,
                hovered,
                &pose,
            )
        } else {
            draw_segmented_animated(
                canvas,
                fonts,
                seg,
                &ProcSort::LABELS,
                selected,
                hovered,
                self.monitor_proc_slider.left.value,
                self.monitor_proc_slider.right.value,
            )
        };
        if interactive {
            for (item_r, tab) in seg_rects.into_iter().zip(ProcSort::ALL) {
                let mut hit = item_r;
                if hit.intersect(viewport) {
                    self.register_btn(hit, 11.0, ClickTarget::MonitorProcSort(tab));
                }
            }
        }

        // 细分割线
        let mut sep = Paint::default();
        sep.set_color(theme::separator(18));
        canvas.draw_rect(
            Rect::new(rect.left + 12.0, rect.top + 38.0, rect.right - 12.0, rect.top + 38.75),
            &sep,
        );

        // 筛选并按当前排序维度取 Top N
        let list_top = rect.top + 43.0;
        let max_rows = (((rect.bottom - 8.0 - list_top) / PROC_ROW_H).floor() as usize).clamp(1, 8);
        let ranked = rank_processes(&hw.processes, sort, max_rows);

        if ranked.is_empty() {
            let empty_msg = match sort {
                ProcSort::Gpu => "当前无活跃 GPU 占用进程",
                _ => "正在采集应用占用…",
            };
            fonts.draw_text_centered_y(
                canvas,
                empty_msg,
                rect.left + 12.0,
                (list_top + rect.bottom - 8.0) * 0.5,
                rect.width() - 24.0,
                &design_ctx
                    .text(TextScale::Caption, TextInk::Role(TextRole::Tertiary))
                    .align(TextAlign::Center),
            );
            return;
        }

        // 相对比例尺上限，让日常 6% 占用也能清晰看出梯度，高占用时撑满
        let bar_scale_max = match sort {
            ProcSort::Cpu => ranked
                .first()
                .map_or(25.0, |p| p.cpu_pct.max(20.0).min(100.0)),
            ProcSort::Memory => {
                let total_bytes = (mon.mem_total_gb.max(4.0) as f64) * 1024.0 * 1024.0 * 1024.0;
                let top_bytes = ranked.first().map_or(0.0, |p| p.mem_bytes as f64);
                top_bytes.max(total_bytes * 0.16) as f32
            }
            ProcSort::Gpu => ranked
                .first()
                .map_or(25.0, |p| p.gpu_pct.max(20.0).min(100.0)),
        };

        let bar_color = theme::status_icon(theme::fill_accent(sort.accent_role()));

        for (i, proc) in ranked.iter().enumerate() {
            let row = Rect::from_xywh(
                rect.left + 6.0,
                list_top + i as f32 * PROC_ROW_H,
                rect.width() - 12.0,
                PROC_ROW_H - 2.0,
            );
            let target = ClickTarget::MonitorProcess(proc.key.clone(), proc.pids.clone());
            let hovered = self.hovered.as_ref() == Some(&target);
            if hovered {
                theme::draw_surface(canvas, row, 9.0, SurfaceRole::HoverSurface);
            }

            let cy = row.center_y();
            let icon_rect = Rect::from_xywh(row.left + 8.0, cy - 10.0, 20.0, 20.0);
            let cached_img = proc
                .icon_key
                .as_deref()
                .and_then(|k| self.resolve_process_icon(k));
            draw_process_icon(canvas, fonts, icon_rect, cached_img.as_ref(), &proc.name);

            // 右侧列宽固定对齐：[副维小读数 38px] [gap 6] [比例条 46px] [gap 6] [主读数 48px] [pad 8]
            let val_w = 48.0;
            let bar_w = 46.0;
            let sec_w = 38.0;
            let val_x = row.right - 8.0 - val_w;
            let bar_x = val_x - 6.0 - bar_w;
            let sec_x = bar_x - 6.0 - sec_w;

            // 应用名称（含可选多进程数后缀）
            let name_x = icon_rect.right + 8.0;
            let name_max_w = (sec_x - 6.0 - name_x).max(40.0);
            let name_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
            if proc.count > 1 {
                let badge = format!(" ·{}", proc.count);
                let badge_spec =
                    design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary));
                let bw = fonts.measure_width(&badge, &badge_spec).ceil();
                let nw = fonts.measure_width(&proc.name, &name_spec).ceil();
                if nw + bw <= name_max_w {
                    fonts.draw_text_centered_y(canvas, &proc.name, name_x, cy, nw + 2.0, &name_spec);
                    fonts.draw_text_centered_y(
                        canvas,
                        &badge,
                        name_x + nw,
                        cy + 0.5,
                        bw + 2.0,
                        &badge_spec,
                    );
                } else {
                    fonts.draw_text_centered_y(canvas, &proc.name, name_x, cy, name_max_w, &name_spec);
                }
            } else {
                fonts.draw_text_centered_y(canvas, &proc.name, name_x, cy, name_max_w, &name_spec);
            }

            // 副维对照读数（单行看懂双维画像）
            let secondary = match sort {
                ProcSort::Cpu | ProcSort::Gpu => format_mem_short(proc.mem_bytes),
                ProcSort::Memory => format!("{:.1}%", proc.cpu_pct),
            };
            fonts.draw_text_centered_y(
                canvas,
                &secondary,
                sec_x,
                cy,
                sec_w,
                &design_ctx
                    .text(TextScale::Micro, TextInk::Role(TextRole::Tertiary))
                    .align(TextAlign::Right),
            );

            // 主维比例微条
            let ratio = match sort {
                ProcSort::Cpu => (proc.cpu_pct / bar_scale_max).clamp(0.0, 1.0),
                ProcSort::Memory => ((proc.mem_bytes as f32) / bar_scale_max).clamp(0.0, 1.0),
                ProcSort::Gpu => (proc.gpu_pct / bar_scale_max).clamp(0.0, 1.0),
            };
            let pct_for_bar = (ratio * 100.0).round() as u32;
            let row_bar_col = if matches!(sort, ProcSort::Cpu | ProcSort::Gpu)
                && ((sort == ProcSort::Cpu && proc.cpu_pct >= 65.0)
                    || (sort == ProcSort::Gpu && proc.gpu_pct >= 75.0))
            {
                theme::status_icon(theme::fill_accent(AccentRole::Red))
            } else {
                bar_color
            };
            draw_slim_bar(
                canvas,
                Rect::from_xywh(bar_x, cy - 2.0, bar_w, 4.0),
                pct_for_bar,
                row_bar_col,
            );

            // 主读数（等宽右对齐）
            let primary = match sort {
                ProcSort::Cpu => format!("{:.1}%", proc.cpu_pct),
                ProcSort::Memory => format_mem_compact(proc.mem_bytes),
                ProcSort::Gpu => format!("{:.1}%", proc.gpu_pct),
            };
            fonts.draw_text_centered_y(
                canvas,
                &primary,
                val_x,
                cy,
                val_w,
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))
                    .align(TextAlign::Right),
            );

            if interactive {
                let mut hit = row;
                if hit.intersect(viewport) {
                    self.register_btn(hit, 9.0, target);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_bottom_hardware_strip(
        &mut self,
        canvas: &Canvas,
        fonts: &FontSystem,
        rect: Rect,
        viewport: Rect,
        layout: &CockpitLayout,
        cfg: &MonitorCardConfig,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let target = ClickTarget::MonitorToggleStorage;
        let hovered = layout.show_disks_extra && self.hovered.as_ref() == Some(&target);
        theme::draw_surface(
            canvas,
            rect,
            12.0,
            if hovered {
                SurfaceRole::HoverSurface
            } else {
                SurfaceRole::GroupCard
            },
        );
        let cy = rect.center_y();
        let mut lx = rect.left + 12.0;

        // 左侧：本机电池状态
        if let Some(pct) = mon.battery_pct.filter(|_| layout.battery) {
            let charging = mon.battery_charging == Some(true);
            let state = match (mon.battery_charging, mon.ac_online) {
                (Some(true), _) => "充电中",
                (_, Some(true)) => "已插电源",
                (_, Some(false)) => "电池供电",
                _ => "",
            };
            let bat_col = if charging {
                theme::status_icon(theme::fill_accent(AccentRole::Green))
            } else if pct <= 20 {
                theme::status_icon(theme::fill_accent(AccentRole::Red))
            } else {
                theme::text(TextRole::Primary)
            };
            if charging {
                draw_icon_bolt(canvas, lx + 6.0, cy, 12.5, bat_col);
            } else {
                draw_icon_battery(canvas, lx + 7.0, cy, 13.5, bat_col);
            }
            lx += 18.0;
            let bat_text = if state.is_empty() {
                format!("电量 {pct}%")
            } else {
                format!("电量 {pct}% · {state}")
            };
            let bat_spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary));
            let bw = fonts.measure_width(&bat_text, &bat_spec).ceil();
            fonts.draw_text_centered_y(canvas, &bat_text, lx, cy, bw + 4.0, &bat_spec);
            lx += bw + 12.0;
        }

        // 右侧：盘位容量 + NVMe 温度快览（点击可平滑滚动查看下方多盘详情）
        if layout.show_disks_extra {
            let mut items = Vec::new();
            if cfg.disk {
                for disk in mon.display_disks().into_iter().take(2) {
                    items.push(format!("{} 盘 {}%", disk.letter, disk.used_pct()));
                }
            }
            if cfg.disk_temp {
                if let Some((model, deg, _)) = hw.disk_temps.first() {
                    items.push(format!("{} {deg}°C", short_disk_model(model)));
                }
            }
            let summary = items.join(" · ");
            if !summary.is_empty() {
                let avail = (rect.right - 26.0 - lx).max(120.0);
                let align = if layout.battery {
                    TextAlign::Right
                } else {
                    TextAlign::Left
                };
                let draw_x = if layout.battery {
                    rect.right - 26.0 - avail
                } else {
                    lx
                };
                fonts.draw_text_centered_y(
                    canvas,
                    &summary,
                    draw_x,
                    cy,
                    avail,
                    &design_ctx
                        .text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))
                        .align(align),
                );
                // 轻指示符提示可展开/滚动多盘详情
                draw_icon_chevron_right(
                    canvas,
                    rect.right - 14.0,
                    cy,
                    9.5,
                    theme::text(TextRole::Tertiary),
                );
                if interactive {
                    let mut hit = rect;
                    if hit.intersect(viewport) {
                        self.register_btn(hit, 12.0, target);
                    }
                }
            }
        }
    }

    fn resolve_process_icon(&mut self, key: &str) -> Option<Image> {
        if let Some(cached) = self.proc_icon_images.get(key) {
            return cached.clone();
        }
        let pixels = self.proc_icons.get(key);
        let decoded = pixels.and_then(|raw| {
            let info = ImageInfo::new(
                (ICON_SIZE, ICON_SIZE),
                ColorType::BGRA8888,
                AlphaType::Premul,
                None,
            );
            images::raster_from_data(&info, Data::new_copy(&raw), ICON_SIZE as usize * 4)
        });
        if self.proc_icon_images.len() >= 96 {
            self.proc_icon_images.clear();
        }
        self.proc_icon_images.insert(key.to_string(), decoded.clone());
        decoded
    }
}

/// 右上三通道实时脉冲舞台（CPU / 显卡 / 内存支持三通道幽灵叠加；磁盘/网络为双线读写/上下行）
fn draw_pulse_stage(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    channel: MonitorChannel,
    mon: &SystemMonitor,
    hw: &HardwareSnapshot,
) {
    let design_ctx = StyleContext::current();
    theme::draw_surface(canvas, rect, 16.0, SurfaceRole::GroupCard);

    let head_cy = rect.top + 17.0;
    let main_col = theme::status_icon(theme::fill_accent(channel.accent_role()));
    draw_dot(canvas, rect.left + 14.0, head_cy, 3.0, main_col);
    fonts.draw_text_centered_y(
        canvas,
        channel.title(),
        rect.left + 23.0,
        head_cy,
        130.0,
        &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)),
    );

    let right_edge = rect.right - 12.0;
    match channel {
        MonitorChannel::Cpu | MonitorChannel::Gpu | MonitorChannel::Memory => {
            let history = match channel {
                MonitorChannel::Cpu => &mon.cpu_history,
                MonitorChannel::Gpu => &mon.gpu_history,
                _ => &mon.mem_history,
            };
            let current_val = match channel {
                MonitorChannel::Cpu => Some(mon.cpu_pct),
                MonitorChannel::Gpu => hw.gpu_pct,
                _ => Some(mon.mem_pct),
            };
            let peak = series_peak(history);
            let avg = series_avg(history);
            let active_tone = load_accent_color(channel.accent_role(), current_val);

            if let Some(p) = peak {
                let peak_str = format!("峰值 {p:.0}%");
                let peak_spec = design_ctx.text(
                    TextScale::SmallReading,
                    TextInk::Color(theme::status_text(active_tone)),
                );
                let pw = fonts.measure_width(&peak_str, &peak_spec).ceil();
                fonts.draw_text_centered_y(
                    canvas,
                    &peak_str,
                    right_edge - pw,
                    head_cy,
                    pw + 2.0,
                    &peak_spec,
                );
                if let Some(a) = avg {
                    let avg_str = format!("均值 {a:.0}% · ");
                    let avg_spec = design_ctx
                        .text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary));
                    let aw = fonts.measure_width(&avg_str, &avg_spec).ceil();
                    fonts.draw_text_centered_y(
                        canvas,
                        &avg_str,
                        right_edge - pw - aw - 2.0,
                        head_cy,
                        aw + 2.0,
                        &avg_spec,
                    );
                }
            }

            let graph = Rect::new(rect.left + 44.0, rect.top + 31.0, rect.right - 12.0, rect.bottom - 10.0);
            draw_mid_grid(canvas, fonts, rect.left + 12.0, graph, "50%");

            // 先绘另两个核心通道的极淡幽灵参考线（三通道叠波特征）
            for (ch, hist) in [
                (MonitorChannel::Cpu, &mon.cpu_history),
                (MonitorChannel::Gpu, &mon.gpu_history),
                (MonitorChannel::Memory, &mon.mem_history),
            ] {
                if ch == channel {
                    continue;
                }
                let ghost_col =
                    theme::opacity(theme::status_icon(theme::fill_accent(ch.accent_role())), 0.17);
                draw_history(canvas, graph, hist, 100.0, ghost_col, false, 1.0);
            }

            // 再绘当前焦点主通道（发光曲面 + 末端光点）
            draw_history(canvas, graph, history, 100.0, active_tone, true, 2.0);
        }
        MonitorChannel::Disk => {
            let summary = format!(
                "读 {} · 写 {}",
                format_io_rate(hw.disk_read_bps),
                format_io_rate(hw.disk_write_bps)
            );
            fonts.draw_text_centered_y(
                canvas,
                &summary,
                rect.left + 130.0,
                head_cy,
                right_edge - (rect.left + 130.0),
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))
                    .align(TextAlign::Right),
            );
            let max = mon
                .disk_read_history
                .iter()
                .chain(&mon.disk_write_history)
                .copied()
                .fold(64.0 * 1024.0, f32::max);
            let graph = Rect::new(rect.left + 44.0, rect.top + 31.0, rect.right - 12.0, rect.bottom - 10.0);
            draw_mid_grid(canvas, fonts, rect.left + 12.0, graph, &short_rate(f64::from(max * 0.5)));
            let write_col = theme::status_icon(theme::fill_accent(AccentRole::Orange));
            let read_col = theme::status_icon(theme::fill_accent(AccentRole::Pink));
            draw_history(canvas, graph, &mon.disk_write_history, max, write_col, false, 1.5);
            draw_history(canvas, graph, &mon.disk_read_history, max, read_col, true, 1.9);
            draw_history_tip(canvas, graph, &mon.disk_write_history, max, write_col, 2.0);
        }
        MonitorChannel::Network => {
            let summary = format!(
                "↓ {} · ↑ {}",
                format_io_rate(mon.rx_bps),
                format_io_rate(mon.tx_bps)
            );
            fonts.draw_text_centered_y(
                canvas,
                &summary,
                rect.left + 130.0,
                head_cy,
                right_edge - (rect.left + 130.0),
                &design_ctx
                    .text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary))
                    .align(TextAlign::Right),
            );
            let max = mon
                .rx_history
                .iter()
                .chain(&mon.tx_history)
                .copied()
                .fold(1024.0, f32::max);
            let graph = Rect::new(rect.left + 44.0, rect.top + 31.0, rect.right - 12.0, rect.bottom - 10.0);
            draw_mid_grid(canvas, fonts, rect.left + 12.0, graph, &short_rate(f64::from(max * 0.5)));
            let tx_col = theme::status_icon(theme::fill_accent(AccentRole::Green));
            let rx_col = theme::status_icon(theme::fill_accent(AccentRole::Cyan));
            draw_history(canvas, graph, &mon.tx_history, max, tx_col, false, 1.5);
            draw_history(canvas, graph, &mon.rx_history, max, rx_col, true, 1.9);
            draw_history_tip(canvas, graph, &mon.tx_history, max, tx_col, 2.0);
        }
    }
}

/// 底部滚动扩展卡片：多盘位存储空间条 + 全部 NVMe 温度详单
fn draw_storage_thermal_card(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    cfg: &MonitorCardConfig,
    mon: &SystemMonitor,
    hw: &HardwareSnapshot,
) {
    let design_ctx = StyleContext::current();
    theme::draw_surface(canvas, rect, 16.0, SurfaceRole::GroupCard);
    let lx = rect.left + 14.0;
    let right = rect.right - 14.0;
    let inner_w = right - lx;
    let mut dy = rect.top + 10.0;
    let mut drew = false;

    if cfg.disk {
        let disks = mon.display_disks();
        if !disks.is_empty() {
            let single_col = disks.len() == 1;
            let col_gap = 16.0;
            let col_w = if single_col {
                inner_w
            } else {
                (inner_w - col_gap) * 0.5
            };
            for (i, disk) in disks.iter().enumerate() {
                let col = if single_col { 0 } else { i % 2 };
                let row = if single_col { i } else { i / 2 };
                let rx = lx + col as f32 * (col_w + col_gap);
                let ry = dy + row as f32 * (DISK_PAIR_H + DISK_PAIR_GAP);
                draw_disk_slot(canvas, fonts, Rect::from_xywh(rx, ry, col_w, DISK_PAIR_H), disk);
            }
            let rows = disks.len().div_ceil(2);
            dy += rows as f32 * DISK_PAIR_H + rows.saturating_sub(1) as f32 * DISK_PAIR_GAP;
            drew = true;
        }
    }

    if cfg.disk_temp && !hw.disk_temps.is_empty() {
        if drew {
            let mut sep = Paint::default();
            sep.set_color(theme::separator(18));
            canvas.draw_rect(Rect::new(lx, dy + 4.5, right, dy + 5.25), &sep);
            dy += 10.0;
        }
        fonts.draw_text_centered_y(
            canvas,
            "硬盘温度传感器",
            lx,
            dy + 8.0,
            140.0,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
        );
        dy += 18.0;
        let col_gap = 16.0;
        let col_w = (inner_w - col_gap) * 0.5;
        for (i, (model, deg, crit)) in hw.disk_temps.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let rx = lx + col as f32 * (col_w + col_gap);
            let rcy = dy + row as f32 * 22.0 + 10.0;
            fonts.draw_text_centered_y(
                canvas,
                &short_disk_model(model),
                rx,
                rcy,
                col_w - 50.0,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)),
            );
            let ink = if crit.is_some_and(|c| *deg >= c) {
                TextInk::Accent(AccentRole::Red)
            } else if *deg >= 65 {
                TextInk::Accent(AccentRole::Orange)
            } else {
                TextInk::Role(TextRole::Secondary)
            };
            fonts.draw_text_centered_y(
                canvas,
                &format!("{deg}°C"),
                rx + col_w - 48.0,
                rcy,
                48.0,
                &design_ctx
                    .text(TextScale::SmallReading, ink)
                    .align(TextAlign::Right),
            );
        }
    }
}

// --- 精雕图形原语（全部通过 UiCtx / theme 语义角色，零硬编码颜色） ---

fn draw_spine_tile_bg(canvas: &Canvas, rect: Rect, radius: f32, selected: bool, hovered: bool) {
    if selected {
        theme::draw_surface(canvas, rect, radius, SurfaceRole::SelectedCard);
    } else if hovered {
        theme::draw_surface(canvas, rect, radius, SurfaceRole::HoverSurface);
    }
}

fn draw_dot(canvas: &Canvas, cx: f32, cy: f32, r: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    canvas.draw_circle((cx, cy), r, &paint);
}

/// Ciallo 招牌精雕微环（完整闭环 + 中心等宽数值，与任务栏仪表家族一脉相承）
fn draw_cockpit_ring(
    canvas: &Canvas,
    fonts: &FontSystem,
    cx: f32,
    cy: f32,
    size: f32,
    value: Option<u32>,
    accent: Color,
) {
    let design_ctx = StyleContext::current();
    let stroke = 3.2;
    let radius = (size - stroke) * 0.5;
    let ring = Rect::from_xywh(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_style(Style::Stroke)
        .set_stroke_width(stroke)
        .set_stroke_cap(Cap::Round)
        .set_color(design_ctx.color(ColorRole::ProgressTrack));
    canvas.draw_oval(ring, &paint);

    if let Some(pct) = value.filter(|&p| p > 0) {
        let sweep = 3.6 * pct.min(100) as f32;
        if pct >= 70 {
            let mut glow = paint.clone();
            glow.set_color(colors::with_alpha(accent, 0.28))
                .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 2.0, false));
            canvas.draw_arc(ring, -90.0, sweep, false, &glow);
        }
        paint.set_color(accent);
        canvas.draw_arc(ring, -90.0, sweep, false, &paint);
    }

    let label = value.map_or_else(|| "—".into(), |p| p.to_string());
    let num_ink = match value {
        Some(p) if p >= 90 => TextInk::Accent(AccentRole::Red),
        Some(_) => TextInk::Role(TextRole::Primary),
        None => TextInk::Role(TextRole::Tertiary),
    };
    fonts.draw_text_centered_y(
        canvas,
        &label,
        cx - radius,
        cy,
        radius * 2.0,
        &design_ctx
            .text(TextScale::Reading, num_ink)
            .align(TextAlign::Center),
    );
}

/// 16 核全景动态均衡柱（竖向胶囊柱 + 材质自适应轨道 + 高负载渐变告警）
fn draw_core_equalizer(canvas: &Canvas, rect: Rect, loads: &[f32], base_role: AccentRole) {
    if loads.is_empty() {
        return;
    }
    let design_ctx = StyleContext::current();
    let n = loads.len();
    let gap = if n >= 12 { 3.0 } else { 4.5 };
    let bar_w = ((rect.width() - gap * (n - 1) as f32) / n as f32).max(3.0);
    let r = (bar_w * 0.42).min(2.5);
    let track_col = design_ctx.color(ColorRole::ProgressTrack);
    let base_col = theme::status_icon(theme::fill_accent(base_role));
    let warn_col = theme::status_icon(theme::fill_accent(AccentRole::Orange));
    let crit_col = theme::status_icon(theme::fill_accent(AccentRole::Red));

    let mut track_paint = Paint::default();
    track_paint.set_anti_alias(true).set_color(track_col);
    let mut fill_paint = Paint::default();
    fill_paint.set_anti_alias(true);

    for (i, &load) in loads.iter().enumerate() {
        let bx = rect.left + i as f32 * (bar_w + gap);
        let col_rect = Rect::from_xywh(bx, rect.top, bar_w, rect.height());
        canvas.draw_path(&outline(col_rect, r), &track_paint);

        let frac = (load / 100.0).clamp(0.0, 1.0);
        let fh = (rect.height() * frac).max(3.0).min(rect.height());
        let fill_rect = Rect::from_xywh(bx, rect.bottom - fh, bar_w, fh);
        let col = if load >= 90.0 {
            crit_col
        } else if load >= 80.0 {
            warn_col
        } else {
            base_col
        };
        fill_paint.set_color(col);
        canvas.draw_path(&outline(fill_rect, r), &fill_paint);
    }
}

fn draw_process_icon(
    canvas: &Canvas,
    fonts: &FontSystem,
    rect: Rect,
    image: Option<&Image>,
    name: &str,
) {
    if let Some(img) = image {
        canvas.save();
        canvas.clip_path(&outline(rect, 5.0), ClipOp::Intersect, true);
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        canvas.draw_image_rect_with_sampling_options(
            img,
            None,
            rect,
            SamplingOptions::from(CubicResampler::catmull_rom()),
            &paint,
        );
        canvas.restore();
        return;
    }

    // 系统内核/无路径进程：绘制材质自适应单字圆角徽标（浅/深字均清晰）
    let design_ctx = StyleContext::current();
    theme::draw_surface(canvas, rect, 5.0, SurfaceRole::ControlWell);
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "·".into());
    fonts.draw_text_centered_y(
        canvas,
        &initial,
        rect.left,
        rect.center_y(),
        rect.width(),
        &design_ctx
            .text(TextScale::Micro, TextInk::Role(TextRole::Secondary))
            .align(TextAlign::Center),
    );
}

fn draw_slim_bar(canvas: &Canvas, rect: Rect, pct: u32, fill_color: Color) {
    let r = rect.height() * 0.5;
    theme::draw_surface(canvas, rect, r, SurfaceRole::Track);
    if pct == 0 {
        return;
    }
    let w = (rect.width() * pct.min(100) as f32 / 100.0).max(rect.height());
    let fill_rect = Rect::from_xywh(rect.left, rect.top, w.min(rect.width()), rect.height());
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(fill_color);
    canvas.draw_path(&outline(fill_rect, r), &paint);
}

fn draw_mid_grid(canvas: &Canvas, fonts: &FontSystem, label_x: f32, graph: Rect, text: &str) {
    let design_ctx = StyleContext::current();
    let mid = graph.center_y();
    fonts.draw_text_centered_y(
        canvas,
        text,
        label_x,
        mid,
        28.0,
        &design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Tertiary)),
    );
    draw_dashed_midline(canvas, graph);
}

fn draw_dashed_midline(canvas: &Canvas, graph: Rect) {
    let design_ctx = StyleContext::current();
    let mid = graph.center_y();
    let mut line = Paint::default();
    line.set_color(design_ctx.color(ColorRole::ChartGrid))
        .set_stroke_width(0.75);
    let mut x = graph.left;
    while x < graph.right {
        canvas.draw_line((x, mid), ((x + 3.0).min(graph.right), mid), &line);
        x += 8.0;
    }
}

fn draw_disk_slot(canvas: &Canvas, fonts: &FontSystem, rect: Rect, disk: &DiskVolume) {
    let design_ctx = StyleContext::current();
    let pct = disk.used_pct();
    let bar_role = if pct >= 90 {
        AccentRole::Red
    } else if pct >= 75 {
        AccentRole::Orange
    } else {
        AccentRole::Purple
    };
    let bar_col = theme::status_icon(theme::fill_accent(bar_role));

    let letter_str = format!("{} 盘", disk.letter);
    let letter_spec = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary));
    let lw = fonts.measure_width(&letter_str, &letter_spec).ceil();
    fonts.draw_text_centered_y(
        canvas,
        &letter_str,
        rect.left,
        rect.top + 9.0,
        lw + 4.0,
        &letter_spec,
    );

    if !disk.label.is_empty() {
        let label_x = rect.left + lw + 6.0;
        let label_w = (rect.right - 44.0 - label_x).max(0.0);
        if label_w > 12.0 {
            fonts.draw_text_centered_y(
                canvas,
                &disk.label,
                label_x,
                rect.top + 9.5,
                label_w,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
            );
        }
    }

    fonts.draw_text_centered_y(
        canvas,
        &format!("{pct}%"),
        rect.right - 42.0,
        rect.top + 9.0,
        42.0,
        &design_ctx
            .text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))
            .align(TextAlign::Right),
    );

    draw_slim_bar(
        canvas,
        Rect::from_xywh(rect.left, rect.top + 22.0, rect.width(), 5.0),
        pct,
        bar_col,
    );

    let gib = |n: u64| n as f64 / (1024.0 * 1024.0 * 1024.0);
    let free_text = format!("可用 {:.0} GB", gib(disk.free_bytes));
    let total_text = format!("共 {:.0} GB", gib(disk.total_bytes));
    let meta = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary));
    fonts.draw_text_centered_y(
        canvas,
        &free_text,
        rect.left,
        rect.top + 39.5,
        rect.width() * 0.52,
        &meta,
    );
    fonts.draw_text_centered_y(
        canvas,
        &total_text,
        rect.left + rect.width() * 0.48,
        rect.top + 39.5,
        rect.width() * 0.52,
        &meta.align(TextAlign::Right),
    );
}

fn draw_history(
    canvas: &Canvas,
    rect: Rect,
    history: &VecDeque<f32>,
    max: f32,
    tone: Color,
    filled: bool,
    stroke_w: f32,
) {
    let step = (rect.width() - 4.0) / (HISTORY_LEN - 1) as f32;
    let start = rect.right - 2.0 - step * history.len().saturating_sub(1) as f32;
    let mut curve = PathBuilder::new();
    let mut fill = PathBuilder::new();
    let mut first = None;
    let mut last: Option<(f32, f32)> = None;
    let seal_fill = |fill: &mut PathBuilder, first: f32, end: f32| {
        fill.line_to((end, rect.bottom))
            .line_to((first, rect.bottom))
            .close();
    };
    for (i, &value) in history.iter().enumerate() {
        if !value.is_finite() {
            if let (Some(x), Some((end, _))) = (first.take(), last.take()) {
                seal_fill(&mut fill, x, end);
            }
            continue;
        }
        let p = (
            start + step * i as f32,
            rect.bottom - 2.0 - (rect.height() - 4.0) * (value / max.max(1.0)).clamp(0.0, 1.0),
        );
        if let Some(prev) = last {
            let a = (prev.0 + step * 0.43, prev.1);
            let b = (p.0 - step * 0.43, p.1);
            curve.cubic_to(a, b, p);
            fill.cubic_to(a, b, p);
        } else {
            first = Some(p.0);
            curve.move_to(p);
            fill.move_to(p);
        }
        last = Some(p);
    }
    if let (Some(x), Some((end, _))) = (first, last) {
        seal_fill(&mut fill, x, end);
    }
    let mut ink = Paint::default();
    ink.set_anti_alias(true);
    if filled {
        ink.set_shader(linear_color_gradient(
            (rect.left, rect.top),
            (rect.left, rect.bottom),
            [colors::with_alpha(tone, 0.24), colors::with_alpha(tone, 0.0)],
        ));
        canvas.draw_path(&fill.detach(), &ink);
        ink.set_shader(None);
    }
    ink.set_style(Style::Stroke)
        .set_stroke_width(stroke_w)
        .set_stroke_cap(Cap::Round)
        .set_color(tone);
    canvas.draw_path(&curve.detach(), &ink);
    if let Some(point) = last.filter(|_| filled) {
        ink.set_style(Style::Fill)
            .set_color(colors::with_alpha(tone, 0.42))
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 2.2, false));
        canvas.draw_circle(point, 4.4, &ink);
        ink.set_mask_filter(None).set_color(tone);
        canvas.draw_circle(point, if stroke_w > 1.5 { 2.6 } else { 1.8 }, &ink);
    }
}

// --- 数据整理与格式化辅助 ---

fn load_accent_color(role: AccentRole, value: Option<u32>) -> Color {
    let base = theme::fill_accent(role);
    let raw = match value {
        Some(p) if p >= 90 => theme::fill_accent(AccentRole::Red),
        Some(p) if p >= 78 => lerp_color(base, theme::fill_accent(AccentRole::Orange), (p - 78) as f32 / 12.0),
        _ => base,
    };
    theme::status_icon(raw)
}

fn series_peak(history: &VecDeque<f32>) -> Option<f32> {
    history
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .reduce(f32::max)
}

fn series_avg(history: &VecDeque<f32>) -> Option<f32> {
    let mut sum = 0.0_f32;
    let mut n = 0usize;
    for &v in history {
        if v.is_finite() {
            sum += v;
            n += 1;
        }
    }
    (n > 0).then(|| sum / n as f32)
}

fn rank_processes(list: &[ProcessUsage], sort: ProcSort, limit: usize) -> Vec<&ProcessUsage> {
    let mut out: Vec<&ProcessUsage> = list
        .iter()
        .filter(|p| match sort {
            ProcSort::Gpu => p.gpu_pct >= 0.05,
            _ => true,
        })
        .collect();
    out.sort_by(|a, b| match sort {
        ProcSort::Cpu => b
            .cpu_pct
            .total_cmp(&a.cpu_pct)
            .then_with(|| b.mem_bytes.cmp(&a.mem_bytes))
            .then_with(|| a.key.cmp(&b.key)),
        ProcSort::Memory => b
            .mem_bytes
            .cmp(&a.mem_bytes)
            .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
            .then_with(|| a.key.cmp(&b.key)),
        ProcSort::Gpu => b
            .gpu_pct
            .total_cmp(&a.gpu_pct)
            .then_with(|| b.mem_bytes.cmp(&a.mem_bytes))
            .then_with(|| a.key.cmp(&b.key)),
    });
    out.truncate(limit);
    out
}

fn header_meta_text(cfg: &MonitorCardConfig, mon: &SystemMonitor) -> String {
    let mut parts = Vec::with_capacity(2);
    if cfg.uptime {
        let hours = mon.uptime_secs / 3600;
        let elapsed = if hours >= 24 {
            format!("{}天{}时", hours / 24, hours % 24)
        } else if hours > 0 {
            format!("{hours}时{}分", mon.uptime_secs / 60 % 60)
        } else {
            format!("{}分钟", mon.uptime_secs / 60)
        };
        parts.push(format!("已运行 {elapsed}"));
    }
    if cfg.clock {
        parts.push(mon.clock_hhmm.clone());
    }
    parts.join(" · ")
}

fn short_rate(bps: f64) -> String {
    if !bps.is_finite() || bps < 1024.0 {
        return "0K".into();
    }
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    if bps >= GIB {
        format!("{:.1}G", bps / GIB)
    } else if bps >= MIB * 10.0 {
        format!("{:.0}M", bps / MIB)
    } else if bps >= MIB {
        format!("{:.1}M", bps / MIB)
    } else {
        format!("{:.0}K", bps / KIB)
    }
}

fn draw_history_tip(
    canvas: &Canvas,
    rect: Rect,
    history: &VecDeque<f32>,
    max: f32,
    tone: Color,
    radius: f32,
) {
    let step = (rect.width() - 4.0) / (HISTORY_LEN - 1) as f32;
    let start = rect.right - 2.0 - step * history.len().saturating_sub(1) as f32;
    if let Some((i, &value)) = history.iter().enumerate().rev().find(|(_, v)| v.is_finite()) {
        let pt = (
            start + step * i as f32,
            rect.bottom - 2.0 - (rect.height() - 4.0) * (value / max.max(1.0)).clamp(0.0, 1.0),
        );
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(tone);
        canvas.draw_circle(pt, radius, &paint);
    }
}

fn compact_mbps_badge(bps: f64) -> String {
    let full = format_mbps(bps);
    full.replace(" Mbps", "Mb")
        .replace(" Gbps", "Gb")
        .replace(" Kbps", "Kb")
}

fn short_disk_model(model: &str) -> String {
    let trimmed = model.trim();
    if trimmed.chars().count() <= 10 {
        return trimmed.to_string();
    }
    let first = trimmed
        .split(|c: char| c == '-' || c == '_' || c.is_whitespace())
        .find(|part| !part.is_empty())
        .unwrap_or(trimmed);
    if first.chars().count() >= 3 {
        first.chars().take(10).collect()
    } else {
        trimmed.chars().take(10).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cockpit_layout_fits_default_screen_without_overflow_and_collapses_cleanly() {
        let mut mon = SystemMonitor::new();
        mon.battery_pct = Some(88);
        let hw = HardwareSnapshot::default();
        let mut cfg = crate::config::MonitorConfig::default();
        let full = CockpitLayout::new(&cfg.card, &mon, &hw);
        assert_eq!(full.panel_width(), MONITOR_COCKPIT_W);
        assert!(full.shell_height() <= MAX_SHELL_H);
        assert!(full.dual_column());

        // 关闭右侧脉冲与进程后平滑收窄回标准工作区宽度
        cfg.card.chart = false;
        cfg.card.processes = false;
        let single = CockpitLayout::new(&cfg.card, &mon, &hw);
        assert_eq!(single.panel_width(), metrics::WORKSPACE_W);
        assert!(!single.dual_column());
    }

    #[test]
    fn channel_selection_links_core_metrics_to_process_sort_and_keeps_io_independent() {
        assert_eq!(MonitorChannel::Cpu.linked_proc_sort(), Some(ProcSort::Cpu));
        assert_eq!(MonitorChannel::Memory.linked_proc_sort(), Some(ProcSort::Memory));
        assert_eq!(MonitorChannel::Gpu.linked_proc_sort(), Some(ProcSort::Gpu));
        assert_eq!(MonitorChannel::Disk.linked_proc_sort(), None);
        assert_eq!(MonitorChannel::Network.linked_proc_sort(), None);
    }

    #[test]
    fn process_ranking_sorts_by_cpu_memory_and_gpu_independently() {
        let sample = vec![
            ProcessUsage {
                name: "chrome".into(),
                key: "chrome".into(),
                count: 14,
                cpu_pct: 4.0,
                mem_bytes: 4_000_000_000,
                gpu_pct: 2.0,
                pids: vec![101],
                icon_key: None,
            },
            ProcessUsage {
                name: "JianyingPro".into(),
                key: "jianyingpro".into(),
                count: 2,
                cpu_pct: 12.0,
                mem_bytes: 1_800_000_000,
                gpu_pct: 38.0,
                pids: vec![202],
                icon_key: None,
            },
            ProcessUsage {
                name: "System".into(),
                key: "system".into(),
                count: 1,
                cpu_pct: 1.5,
                mem_bytes: 200_000_000,
                gpu_pct: 0.0,
                pids: vec![4],
                icon_key: None,
            },
        ];
        assert_eq!(rank_processes(&sample, ProcSort::Cpu, 5)[0].name, "JianyingPro");
        assert_eq!(rank_processes(&sample, ProcSort::Memory, 5)[0].name, "chrome");
        let gpu_rank = rank_processes(&sample, ProcSort::Gpu, 5);
        assert_eq!(gpu_rank.len(), 2); // System 0% GPU 不挤占 GPU 榜
        assert_eq!(gpu_rank[0].name, "JianyingPro");
    }

    #[test]
    fn disk_model_shortener_keeps_clean_brand_labels() {
        assert_eq!(short_disk_model("KIOXIA-EXCERIA PLUS G3"), "KIOXIA");
        assert_eq!(short_disk_model("Samsung SSD 980 PRO 1TB"), "Samsung");
        assert_eq!(short_disk_model("SN850X"), "SN850X");
    }
}
