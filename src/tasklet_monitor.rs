use crate::design::colors::ColorRole;
use crate::graphics::theme::AccentRole;
use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::assets::{fonts::FontSystem, tokens::colors};
use crate::config::AppConfig;
use crate::graphics::{shape::outline, theme::{self, TextRole}};
use crate::hw_sensors::HardwareSnapshot;
use crate::primitives::{
    draw_icon_battery, draw_icon_bolt, draw_icon_cpu, draw_icon_disk, draw_icon_gpu,
    draw_icon_mem, draw_icon_temperature, draw_surface, linear_color_gradient,
};
use crate::sysmon::SystemMonitor;
use skia_safe::paint::{Cap, Style};
use skia_safe::textlayout::TextAlign;
use skia_safe::{BlurStyle, Canvas, Color, MaskFilter, Paint, Rect};

pub(crate) const MONITOR_SLOTS: usize = 8;
const RING_WIDTH: f32 = 48.0;
const BAR_WIDTH: f32 = 54.0;
const COMPACT_WIDTH: f32 = 22.0;

/// 在主岛和设置预览中优先保留完整时间，不截断读数或单位。
pub(crate) fn capsule_reading(
    fonts: &FontSystem,
    spec: &crate::assets::fonts::TextSpec,
    summary: &str,
    clock: &str,
    available: f32,
) -> Option<(String, f32)> {
    let fit = |label: &str| {
        let width = fonts.measure_width(label, spec).ceil() + 2.0;
        (!label.is_empty() && width <= available).then(|| (label.to_owned(), width))
    };
    match (summary.is_empty(), clock.is_empty()) {
        (_, true) => fit(summary),
        (true, false) => fit(clock),
        _ => fit(&format!("{summary} · {clock}")).or_else(|| fit(clock)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Metric { Cpu, Memory, Gpu, Disk }

impl Metric {
    pub fn theme(self) -> Color {
        match self {
            Self::Cpu => theme::accent(AccentRole::Blue),
            Self::Memory => theme::accent(AccentRole::Blue),
            Self::Gpu => theme::accent(AccentRole::Green),
            Self::Disk => theme::accent(AccentRole::Purple),
        }
    }

    pub fn load_ink(self, pct: u32) -> Color {
        if pct >= 90 { theme::accent(AccentRole::Red) }
        else if pct >= 70 { crate::ui::lerp_color(self.theme(), theme::accent(AccentRole::Orange), (pct - 70) as f32 / 20.0) }
        else { self.theme() }
    }

    pub fn icon(self, canvas: &Canvas, x: f32, y: f32, size: f32, color: Color) {
        let draw = match self {
            Self::Cpu => draw_icon_cpu,
            Self::Memory => draw_icon_mem,
            Self::Gpu => draw_icon_gpu,
            Self::Disk => draw_icon_disk,
        };
        draw(canvas, x, y, size, color);
    }
}

pub(crate) fn temperature_ink(temp: f32) -> Color {
    if temp >= 90.0 { theme::accent(AccentRole::Red) }
    else if temp >= 80.0 { theme::accent(AccentRole::Orange) }
    else { theme::text(TextRole::Secondary) }
}

pub(crate) fn draw_meter(canvas: &Canvas, metric: Metric, x: f32, y: f32, size: f32, value: Option<u32>) {
    // 苹果活动圆环风格：完整 360° 闭环从 12 点钟起扫，内嵌重绘后的高辨识度微硬件图标
    let thin = if size < 24.0 { 1.85 } else { 2.8 };
    let radius = (size - thin) * 0.5;
    let ring = Rect::from_xywh(x - radius, y - radius, 2.0 * radius, 2.0 * radius);
    let mut ink = Paint::default();
    ink.set_anti_alias(true)
        .set_style(Style::Stroke)
        .set_stroke_width(thin)
        .set_stroke_cap(Cap::Round)
        .set_color(StyleContext::current().color(ColorRole::ProgressTrack));
    canvas.draw_oval(ring, &ink);

    let color = theme::status_icon(value.map_or(theme::text(TextRole::Tertiary), |pct| metric.load_ink(pct)));
    if let Some(pct) = value.filter(|pct| *pct > 0) {
        let sweep = 3.6 * pct.min(100) as f32;
        if pct >= 75 {
            let mut glow = ink.clone();
            glow.set_color(colors::with_alpha(color, 0.30))
                .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 1.4, false));
            canvas.draw_arc(ring, -90.0, sweep, false, &glow);
        }
        ink.set_color(color);
        canvas.draw_arc(ring, -90.0, sweep, false, &ink);
    }

    // 图标采用高对比度微亮白（极高负载时随告警转红），彻底告别旧版低辨识度糊成一团的问题
    let icon_ink = match value {
        Some(pct) if pct >= 90 => theme::accent(AccentRole::Red),
        Some(_) => colors::with_alpha(theme::text(TextRole::Primary), 0.90),
        None => theme::text(TextRole::Tertiary),
    };
    let icon_size = if size < 24.0 { 9.8 } else { 15.5 };
    metric.icon(canvas, x, y, icon_size, theme::status_icon(icon_ink));
}

pub(crate) fn draw_load_bar(canvas: &Canvas, rect: Rect, pct: u32, color: Color) {
    let radius = rect.height() * 0.5;
    draw_surface(canvas, rect, radius, StyleContext::current().color(ColorRole::ProgressTrack), 0.0);
    if pct == 0 { return; }
    let fill = Rect::from_xywh(rect.left, rect.top, rect.width() * pct.min(100) as f32 / 100.0, rect.height());
    let path = outline(fill, radius);
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(color);
    if pct >= 70 {
        let mut glow = ink.clone();
        glow.set_color(colors::with_alpha(color, 0.21))
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 1.8, false));
        canvas.draw_path(&path, &glow);
    }
    ink.set_shader(linear_color_gradient((fill.left, fill.top), (fill.right, fill.top), [
            colors::with_alpha(color, 0.62), color,
        ]));
    canvas.draw_path(&path, &ink);
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct TaskletReadings {
    cpu: Option<u32>,
    memory: Option<u32>,
    gpu: Option<u32>,
    temperature: Option<i16>,
    network: Option<[String; 2]>,
    disk: Option<u32>,
    battery: Option<(u8, bool)>,
    clock: Option<String>,
    bars: bool,
}

impl TaskletReadings {
    pub(crate) fn read(cfg: &AppConfig, placement_visible: bool, mon: &SystemMonitor, hw: &HardwareSnapshot) -> Self {
        if !placement_visible || !cfg.plugin_on("monitor") { return Self::default(); }
        let config = &cfg.monitor;
        Self {
            cpu: config.cpu.then_some(mon.cpu_pct),
            memory: config.mem.then_some(mon.mem_pct),
            gpu: hw.gpu_pct.filter(|_| config.gpu),
            temperature: hw.cpu_temp_c.filter(|value| config.temperature && value.is_finite())
                .map(|value| value.round() as i16),
            network: config.net.then(|| [
                SystemMonitor::format_net_speed(mon.rx_bps),
                SystemMonitor::format_net_speed(mon.tx_bps),
            ]),
            disk: mon.disk_used_pct().filter(|_| config.disk),
            battery: mon.battery_pct.filter(|_| config.battery)
                .map(|pct| (pct, mon.battery_charging == Some(true))),
            clock: config.clock.then(|| mon.clock_hhmm.clone()),
            bars: config.tasklet_style == "bar",
        }
    }

    pub(crate) fn widths(&self, fonts: &FontSystem) -> ([f32; MONITOR_SLOTS], [f32; MONITOR_SLOTS]) {
        let measure = |has_reading, width| if has_reading { width } else { 0.0 };
        let gauge = if self.bars { BAR_WIDTH } else { RING_WIDTH };
        let spec = StyleContext::current().text(TextScale::Reading, TextInk::Role(TextRole::Primary));
        let clock = self.clock.as_deref().filter(|s| !s.is_empty())
            .map_or(0.0, |s| fonts.measure_width(s, &spec).ceil() + 9.0);
        let temperature = self.temperature.map_or(0.0, |n| {
            (fonts.measure_width(&format!("{n}°"), &spec).ceil() + 17.0).max(38.0)
        });
        let full = [
            measure(self.cpu.is_some(), gauge), measure(self.memory.is_some(), gauge), measure(self.gpu.is_some(), gauge),
            temperature, measure(self.network.is_some(), 54.0),
            measure(self.disk.is_some(), gauge), measure(self.battery.is_some(), 44.0), clock,
        ];
        // A narrow pin can drop the reading entirely, never just its unit or minutes.
        let limits = [COMPACT_WIDTH, COMPACT_WIDTH, COMPACT_WIDTH, temperature, 20.0, COMPACT_WIDTH, 23.0, clock];
        (full, std::array::from_fn(|i| full[i].min(limits[i])))
    }

    pub(crate) fn draw(&self, canvas: &Canvas, fonts: &FontSystem, mut x: f32, y: f32, widths: [f32; MONITOR_SLOTS]) -> f32 {
        let design_ctx = StyleContext::current();
        let [cpu, mem, gpu, temp, net, disk, battery, clock] = widths;
        let num = design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary));
        for (metric, value, width) in [
            (Metric::Cpu, self.cpu, cpu), (Metric::Memory, self.memory, mem), (Metric::Gpu, self.gpu, gpu),
        ] {
            if let Some(pct) = value.filter(|_| width > 0.0) { self.draw_gauge(canvas, fonts, metric, x, y, width, pct); }
            x += width;
        }
        if let Some(degrees) = self.temperature.filter(|_| temp > 0.0) {
            let ink = temperature_ink(f32::from(degrees));
            draw_icon_temperature(canvas, x + 8.0, y, 12.0, theme::status_icon(ink));
            fonts.draw_text_centered_y(canvas, &format!("{degrees}°"), x + 14.0, y, temp - 15.0,
                &design_ctx.text(TextScale::Reading, TextInk::Color(if degrees < 80 { theme::text(TextRole::Primary) } else { theme::status_text(ink) })));
        }
        x += temp;
        if let Some(values) = self.network.as_ref().filter(|_| net > 0.0) {
            for ((symbol, offset, color), value) in [("↓", -6.2, theme::accent(AccentRole::Cyan)), ("↑", 6.2, theme::accent(AccentRole::Green))].into_iter().zip(values) {
                fonts.draw_text_centered_y(canvas, symbol, x + 4.0, y + offset, 10.0, &design_ctx.text(TextScale::Micro, TextInk::Color(theme::status_icon(color))));
                if net > 20.0 {
                    fonts.draw_text_centered_y(canvas, value, x + 15.0, y + offset, net - 17.0,
                        &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary)));
                }
            }
        }
        x += net;
        if let Some(pct) = self.disk.filter(|_| disk > 0.0) { self.draw_gauge(canvas, fonts, Metric::Disk, x, y, disk, pct); }
        x += disk;
        if let Some((pct, charging)) = self.battery.filter(|_| battery > 0.0) {
            let color = if charging { theme::accent(AccentRole::Green) } else if pct <= 15 { theme::accent(AccentRole::Red) } else { theme::text(TextRole::Primary) };
            let icon_ink = theme::status_icon(color);
            if charging { draw_icon_bolt(canvas, x + 7.0, y, 11.0, icon_ink); }
            else { draw_icon_battery(canvas, x + 7.0, y, 12.0, icon_ink); }
            if battery > 23.0 {
                draw_fitted_number(canvas, fonts, &format!("{pct}%"), x + 15.0, y, battery - 15.0, color);
            }
        }
        x += battery;
        if let Some(text) = self.clock.as_deref().filter(|_| clock > 0.0) {
            fonts.draw_text_centered_y(canvas, text, x + 4.0, y, clock - 7.0, &num);
        }
        x + clock
    }

    fn draw_gauge(&self, canvas: &Canvas, fonts: &FontSystem, metric: Metric, x: f32, y: f32, width: f32, pct: u32) {
        let compact = width == COMPACT_WIDTH;
        let color = theme::status_icon(metric.load_ink(pct));
        let (text_x, text_y) = if self.bars {
            let box_r = Rect::from_xywh(x + 1.0, y - 11.0, width - 4.0, 22.0);
            draw_surface(canvas, box_r, 8.0, StyleContext::current().color(ColorRole::ProgressTrack), 0.0);
            metric.icon(canvas, box_r.left + 9.5, y - 1.8, 11.2, color);
            draw_load_bar(canvas, Rect::from_xywh(box_r.left + 4.0, y + 5.2, box_r.width() - 8.0, 2.4), pct, color);
            (x + 20.0, y - 2.4)
        } else {
            draw_meter(canvas, metric, x + 11.0, y, 19.0, Some(pct));
            (x + 22.5, y)
        };
        if !compact {
            draw_fitted_number(canvas, fonts, &format!("{pct}%"), text_x, text_y, x + width - text_x - 1.0, theme::text(TextRole::Primary));
        }
    }
}

fn draw_fitted_number(canvas: &Canvas, fonts: &FontSystem, text: &str, x: f32, y: f32, width: f32, color: Color) {
    let design_ctx = StyleContext::current();
    let ink = if color == theme::text(TextRole::Primary) { theme::text(TextRole::Primary) } else { theme::status_text(color) };
    let spec = design_ctx.text(TextScale::Reading, TextInk::Color(ink)).align(TextAlign::Right);
    let layout_width = 64.0;
    let paragraph = fonts.build_paragraph(text, &spec, layout_width);
    let scale = (width / (paragraph.max_intrinsic_width() + 1.0)).min(1.0);
    canvas.save();
    canvas.translate((x + width, y));
    canvas.scale((scale, 1.0));
    paragraph.paint(canvas, (-layout_width, -paragraph.height() * 0.5));
    canvas.restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_capsule_preserves_minutes_and_respects_disabled_readings() {
        let fonts = FontSystem::load();
        let spec = StyleContext::current().text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary));
        let pick = |summary, clock, available| capsule_reading(&fonts, &spec, summary, clock, available);
        let (label, width) = pick("13°", "15:08", 500.0).unwrap();
        assert_eq!(label, "13° · 15:08");
        let (time, time_width) = pick("13°", "15:08", width - 1.0).unwrap();
        assert_eq!(time, "15:08");
        assert_eq!(pick("", "15:08", time_width), Some((time, time_width)));
        assert!(pick("13°", "15:08", time_width - 1.0).is_none());
        assert_eq!(pick("13°", "", 500.0).unwrap().0, "13°");
        assert!(pick("", "", 500.0).is_none());
    }

    #[test]
    fn taskbar_network_battery_and_gauge_remain_readable_on_bright_and_dark_glass() {
        use crate::config::ShellMaterial;
        use crate::graphics::surface::with_material;
        use skia_safe::surfaces;

        let readings = TaskletReadings {
            cpu: Some(96), network: Some(["10K".into(), "1K".into()]),
            battery: Some((12, false)), ..Default::default()
        };
        let fonts = FontSystem::load();
        let widths = readings.widths(&fonts).0;
        let luminance = |pixel: Color| {
            let linear = |v: u8| {
                let x = f32::from(v) / 255.0;
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * linear(pixel.r()) + 0.7152 * linear(pixel.g()) + 0.0722 * linear(pixel.b())
        };

        for material in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            // Glass output for the light Windows taskbar, and an unlit dark taskbar.
            for bg in [colors::rgb(105,107,110), colors::rgb(27,30,35)] {
                let mut raster = surfaces::raster_n32_premul((150, 36)).unwrap();
                raster.canvas().clear(bg);
                with_material(material, || {
                    readings.draw(raster.canvas(), &fonts, 0.0, 18.0, widths);
                });
                let pixels = raster.peek_pixels().unwrap();
                for (part, left, right, minimum) in [
                    ("CPU ring and glyph", 1, 21, 3.0), ("CPU value", 22, 47, 4.5),
                    ("network arrows", 50, 62, 3.0), ("network values", 63, 100, 4.5),
                    ("low battery glyph", 102, 117, 3.0), ("low battery value", 118, 145, 4.5),
                ] {
                    let mut visible = 0;
                    for y in 2..34 {
                        for x in left..right {
                            let ratio = (luminance(pixels.get_color((x,y))) + 0.05) / (luminance(bg) + 0.05);
                            if ratio >= minimum { visible += 1; }
                        }
                    }
                    assert!(visible >= 3, "{part}: {material:?} over {bg:?}, {visible} high-contrast pixels");
                }
            }
        }
    }

    #[test]
    fn monitor_clock_and_temperature_are_whole_or_hidden_in_all_materials() {
        use crate::config::ShellMaterial;
        use crate::design::context::{Region, PluginSlot};
        let fonts = FontSystem::load();
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            let mut ctx = StyleContext::current().in_region(Region::TaskbarCapsule).in_slot(PluginSlot::TaskbarWidget);
            ctx.material = material;
            ctx.scope(|| {
                let spec = ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary));
                for (degrees, time) in [(8, "00:01"), (-12, "15:08"), (105, "23:59")] {
                    let readings = TaskletReadings {
                        temperature: Some(degrees), clock: Some(time.into()), ..Default::default()
                    };
                    let (full, compact) = readings.widths(&fonts);
                    assert_eq!(full, compact);
                    assert!(compact[7] - 7.0 >= fonts.measure_width(time, &spec).ceil());
                    assert!(compact[3] - 15.0 >= fonts.measure_width(&format!("{degrees}°"), &spec).ceil());
                }
            });
        }
    }

    #[test]
    fn monitor_switch_gates_reads_and_ring_preserves_the_compact_gauge() {
        let fonts = FontSystem::load();
        let mut cfg = AppConfig::default();
        cfg.monitor.disk = true;
        let mut mon = SystemMonitor::new();
        mon.disk_c_total = 100;
        mon.disk_c_free = 20;
        let hw = HardwareSnapshot { gpu_pct: Some(12), ..Default::default() };
        let (full, compact) = TaskletReadings::read(&cfg, true, &mon, &hw).widths(&fonts);
        for i in [0, 1, 2, 5] { assert_eq!((full[i], compact[i]), (48.0, 22.0)); }
        cfg.monitor.tasklet_style = "bar".into();
        assert_eq!(TaskletReadings::read(&cfg, true, &mon, &hw).widths(&fonts).0[0], 54.0);
        assert_eq!(TaskletReadings::read(&cfg, false, &mon, &hw).widths(&fonts).0, [0.0; MONITOR_SLOTS]);
        cfg.plugins.get_mut("monitor").unwrap().on = false;
        assert_eq!(TaskletReadings::read(&cfg, true, &mon, &hw).widths(&fonts).0, [0.0; MONITOR_SLOTS]);
    }
}
