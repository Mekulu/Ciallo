use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::primitives::{draw_icon_charging_battery, draw_device_icon};
use skia_safe::{BlurStyle, MaskFilter};

pub(super) const DEVICE_ROW_H: f32 = 38.0;

pub(super) fn on_notification_shell(kind: ActivityKind) -> bool {
    matches!(kind, ActivityKind::DeviceBrief | ActivityKind::DeviceCharging | ActivityKind::DeviceLow
        | ActivityKind::SystemPower | ActivityKind::LowBattery)
}

#[derive(Clone, Copy)]
pub(super) struct BatteryReading {
    pub value: Option<f32>,
    pub charging: bool,
}

impl BatteryReading {
    pub fn low(self) -> bool { !self.charging && self.value.is_some_and(|v| v <= 0.20) }

    pub fn ink(self) -> Color {
        if self.charging { theme::accent(AccentRole::Green) }
        else if self.low() { theme::accent(AccentRole::Red) }
        else { theme::text(TextRole::Primary) }
    }

    pub fn status(self, available: bool, connected: Option<bool>) -> &'static str {
        match (available, connected, self.charging, self.value) {
            (_, Some(false), _, _) => "未连接",
            (false, _, _, _) | (_, None, _, _) => "状态待更新",
            (_, _, _, Some(1.0)) => "已充满",
            (_, _, true, _) => "正在充电",
            (_, _, false, Some(v)) if v <= 0.20 => "电量过低",
            (_, _, false, None) => "状态待更新",
            _ => "已连接",
        }
    }
}

pub(super) fn draw_device_badge(canvas: &Canvas, cx: f32, cy: f32, size: f32,
    kind: &str, reading: BatteryReading, integrated_battery: bool,
) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    let r = size * 0.5;
    let ink = if integrated_battery { theme::status_icon(reading.ink()) } else { theme::text(TextRole::Primary) };
    let glyph = if size >= 48.0 { 30.0 } else { 26.0 };
    if integrated_battery {
        draw_icon_charging_battery(canvas, cx, cy, 25.0, reading.value, ink, reading.charging);
    } else {
        draw_device_icon(canvas, kind, cx, cy, glyph, ink);
        if reading.charging || reading.low() {
            let badge = if size >= 48.0 { 16.0 } else { 14.0 };
            let (x, y) = (cx + r * 0.64, cy + r * 0.64);
            let role = if reading.charging { AccentRole::Green } else { AccentRole::Red };
            let ink = theme::status_icon(theme::accent(role));
            if reading.charging {
                draw_icon_bolt(canvas, x, y, badge * 0.8, ink);
            } else {
                paint.set_color(ink).set_stroke_width(1.8).set_stroke_cap(skia_safe::paint::Cap::Round);
                canvas.draw_line((x, y - 3.4), (x, y + 0.6), &paint);
                canvas.draw_circle((x, y + 3.1), 0.75, &paint);
            }
        }
    }
}

pub(super) fn draw_battery_bar(canvas: &Canvas, rect: Rect, reading: BatteryReading) {
    let radius = rect.height() * 0.5;
    theme::draw_surface(canvas, rect, radius, SurfaceRole::NestedCard);
    let Some(value) = reading.value.filter(|v| *v > 0.0) else { return; };
    let fill = Rect::from_xywh(rect.left, rect.top, rect.width() * value.clamp(0.0, 1.0), rect.height());
    let fill_path = outline(fill, radius);
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(reading.ink());
    if reading.charging {
        let mut glow = paint.clone();
        glow.set_color(colors::with_alpha(theme::accent(AccentRole::Green), 0.26))
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 2.5, false));
        canvas.draw_path(&fill_path, &glow);
        paint.set_shader(crate::primitives::linear_color_gradient((fill.left, fill.top), (fill.right, fill.top),
            [theme::accent(AccentRole::Green), crate::ui::lerp_color(theme::accent(AccentRole::Green), theme::text(TextRole::Primary), 0.30)]));
    }
    canvas.draw_path(&fill_path, &paint);
}

pub(super) struct DeviceListRow<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub reading: BatteryReading,
    pub disconnected: bool,
}

fn draw_list_battery(canvas: &Canvas, x: f32, y: f32, reading: BatteryReading) {
    let body = Rect::from_xywh(x - 9.0, y - 4.4, 16.6, 8.8);
    let mut ink = Paint::default();
    ink.set_anti_alias(true).set_color(theme::status_icon(theme::text(TextRole::Secondary)))
        .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(1.05);
    canvas.draw_round_rect(body, 2.6, 2.6, &ink);
    ink.set_style(skia_safe::paint::Style::Fill);
    canvas.draw_round_rect(Rect::from_xywh(body.right + 0.6, y - 1.35, 1.1, 2.7), 0.5, 0.5, &ink);

    let interior = body.with_inset((1.65, 1.65));
    if let Some(value) = reading.value.filter(|&value| value > 0.0) {
        let fill = Rect::from_xywh(interior.left, interior.top,
            interior.width() * value.clamp(0.0, 1.0), interior.height());
        ink.set_color(theme::status_icon(reading.ink()));
        canvas.draw_round_rect(fill, 1.05, 1.05, &ink);
    }
    if reading.charging {
        if reading.value.is_none_or(|value| value <= 0.25) {
            ink.set_color(colors::with_alpha(theme::accent(AccentRole::Green), 0.27));
            canvas.draw_round_rect(interior, 1.05, 1.05, &ink);
        }
        draw_icon_bolt(canvas, body.center_x(), y, 9.0, theme::button_style(ButtonRole::Accent(AccentRole::Green)).foreground);
        draw_icon_bolt(canvas, body.center_x(), y, 7.0, theme::text(TextRole::Primary));
    }
}

impl IslandView {
    pub(super) fn draw_device_heading(&self, canvas: &Canvas, name: &str, transport: &str,
        x: f32, y: f32, width: f32, size: f32,
    ) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let name_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)).sized(size);
        let pill_spec = design_ctx.text(TextScale::Micro, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center);
        let pill_w = if transport.is_empty() { 0.0 } else { (fonts.measure_width(transport, &pill_spec) + 14.0).min(60.0) };
        let gap = if pill_w > 0.0 { 7.0 } else { 0.0 };
        let name_w = (fonts.measure_width(name, &name_spec).ceil() + 1.0).min((width - pill_w - gap).max(1.0));
        fonts.draw_text_centered_y(canvas, name, x, y, name_w, &name_spec);
        if pill_w > 0.0 {
            let pill = Rect::from_xywh(x + name_w + gap, y - 9.0, pill_w, 18.0);
            fonts.draw_text_centered_y(canvas, transport, pill.left, y, pill.width(), &pill_spec);
        }
    }

    pub(super) fn draw_device_status(&self, canvas: &Canvas, status: &str, x: f32, y: f32,
        width: f32, reading: BatteryReading,
    ) {
        let design_ctx = StyleContext::current();
        let offset = if reading.charging { 13.0 } else { 0.0 };
        if reading.charging { draw_icon_bolt(canvas, x + 4.0, y, 10.5, theme::accent(AccentRole::Green)); }
        let ink = theme::status_text(if reading.charging || reading.low() { reading.ink() } else { theme::text(TextRole::Secondary) });
        self.assets.fonts.draw_text_centered_y(canvas, status, x + offset, y, width - offset,
            &design_ctx.text(TextScale::Caption, TextInk::Color(ink)));
    }

    pub(super) fn draw_device_rows<'a>(&self, canvas: &Canvas, list: Rect, scroll: f32,
        rows: impl IntoIterator<Item = DeviceListRow<'a>>, interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let _ = interactive;
        let mut paint = Paint::default();
        paint.set_color(theme::separator(20));
        canvas.save();
        canvas.clip_rect(list, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, list, ClipOp::Intersect, true);
        for (i, entry) in rows.into_iter().enumerate() {
            let row = Rect::from_xywh(list.left, list.top + i as f32 * DEVICE_ROW_H - scroll, list.width(), DEVICE_ROW_H);
            if !row.intersects(list) { continue; }
            if i > 0 {
                canvas.draw_rect(Rect::new(row.left + 34.0, row.top, row.right - 6.0, row.top + 0.5), &paint);
            }
            let row_ink = theme::text(if entry.disconnected { TextRole::Disabled } else { TextRole::Primary });
            let y = row.center_y();
            let gauge_x = row.right - 18.0;
            let name_x = row.left + 35.0;
            let kind = crate::live_sources::device_kind(Some(entry.kind), entry.name);
            draw_device_icon(canvas, kind, row.left + 14.0, y, 17.0, row_ink);
            fonts.draw_text_centered_y(canvas, entry.name, name_x, y, (gauge_x - name_x - 81.0).max(1.0),
                &design_ctx.text(TextScale::Heading, TextInk::Color(row_ink)));
            let text = if entry.disconnected { "未连接".to_owned() }
                else { entry.reading.value.map_or_else(|| "—".into(), |v| format!("{:.0}%", v * 100.0)) };
            let tone = if entry.reading.value.is_some() { row_ink } else { theme::status_text(theme::text(TextRole::Secondary)) };
            fonts.draw_text_centered_y(canvas, &text, gauge_x - 77.0, y, 53.0,
                &design_ctx.text(TextScale::Reading, TextInk::Color(tone)).align(TextAlign::Right));
            draw_list_battery(canvas, gauge_x, y, entry.reading);
        }
        drop(_optics);
        canvas.restore();
    }

    pub(super) fn render_overview_devices(&mut self, canvas: &Canvas, body: Rect,
        live: &LiveSources, interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let back = Rect::from_xywh(body.left, body.top, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back, ClickTarget::OverviewBack, interactive);
        let fonts = &self.assets.fonts;
        fonts.draw_text_centered_y(canvas, "设备电量", back.right + 8.0, back.center_y(), 130.0,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));

        let mut rows: Vec<_> = live.devices.iter().map(|device| {
            let reading = BatteryReading {
                value: device.battery.filter(|_| device.connected != Some(false)).map(|n| n as f32 / 100.0),
                charging: device.connected == Some(true) && device.charging == Some(true),
            };
            (device.name.as_str(), device.kind.as_str(), device.connected, reading)
        }).collect();
        rows.sort_by_key(|(_, _, connected, reading)| match connected {
            Some(true) if reading.charging => 0,
            Some(true) if reading.low() => 1,
            Some(true) => 2,
            None => 3,
            Some(false) => 4,
        });
        if let Some((pct, charging)) = self.host_battery {
            rows.insert(0, ("本机电池", "battery", Some(true), BatteryReading {
                value: Some(f32::from(pct) / 100.0), charging: charging == Some(true),
            }));
        }

        if rows.is_empty() {
            self.devices_scroll = 0.0;
            self.devices_scroll_max = 0.0;
            fonts.draw_text_centered_y(canvas, "暂无设备电量", body.left, body.center_y() + 10.0, body.width(),
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            return;
        }
        let charging = rows.iter().filter(|row| row.3.charging).count();
        let connected = rows.iter().filter(|row| row.2 == Some(true)).count();
        let summary = if charging == 0 { format!("{connected} 台已连接") }
            else { format!("{charging} 台充电 · {connected} 台已连接") };
        fonts.draw_text_centered_y(canvas, &summary, body.right - 210.0, back.center_y(), 204.0,
            &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));

        let list = Rect::new(body.left, body.top + 34.0, body.right, body.bottom);
        self.devices_scroll_max = (rows.len() as f32 * DEVICE_ROW_H - list.height()).max(0.0);
        self.devices_scroll = self.devices_scroll.clamp(0.0, self.devices_scroll_max);
        let rows = rows.into_iter().map(|(name, kind, connected, reading)| DeviceListRow {
            name, kind, reading, disconnected: connected == Some(false),
        });
        self.draw_device_rows(canvas, list, self.devices_scroll, rows, interactive);
        self.scrollbars.draw(canvas, super::ScrollArea::Devices, list, list.height() + self.devices_scroll_max, self.devices_scroll, interactive);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ShellMaterial, graphics::surface::with_material};

    #[test]
    fn device_status_glyphs_are_not_on_button_faces() {
        for charging in [false, true] {
            let mut surface = skia_safe::surfaces::raster_n32_premul((64, 64)).unwrap();
            surface.canvas().clear(Color::TRANSPARENT);
            draw_device_badge(surface.canvas(), 32.0, 32.0, 48.0, "headphones",
                BatteryReading { value: Some(0.1), charging }, false);
            let pixels = surface.peek_pixels().unwrap();
            assert_eq!(pixels.get_color((54, 47)).a(), 0);
            assert!((43..52).any(|y| pixels.get_color((47, y)).a() > 80));
        }
    }

    #[test]
    fn device_pictogram_has_no_plate_or_frame_in_any_material() {
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::Legacy, ShellMaterial::LiquidGlass] {
            for enhanced in [false, true] {
                let mut surface = skia_safe::surfaces::raster_n32_premul((64, 64)).unwrap();
                surface.canvas().clear(Color::TRANSPARENT);
                with_material(material, || theme::with_contrast(enhanced, || {
                    draw_device_badge(surface.canvas(), 32.0, 32.0, 48.0, "headphones",
                        BatteryReading { value: None, charging: false }, false);
                }));
                let pixels = surface.peek_pixels().unwrap();
                for xy in [(32,17), (32,32), (9,32), (12,32), (51,32), (32,51)] {
                    assert_eq!(pixels.get_color(xy).a(), 0, "{material:?} unexpected badge pixel at {xy:?}");
                }
                let ink = (20..44).flat_map(|x| (20..44).map(move |y| (x,y))).filter(|&xy| {
                    let c = pixels.get_color(xy);
                    c.a() >= 220 && c.r() > 200 && c.b() > 200
                }).count();
                assert!(ink >= 12, "{material:?}, enhanced {enhanced}, dark glyph pixels {ink}");
            }
        }
    }
}
