use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use super::*;
use crate::activity_engine::{AgentReceipt, QuotaNotice, TodoDueEntry};
use crate::todo::{self as todo_data, Snooze, TodoPriority};
use crate::messenger::{conversations, time_label, Avatar, Conversation, Message};
use crate::assets::icons::icon_sampling;
use crate::primitives::{draw_device_icon, draw_notice_icon};
use skia_safe::{BlurStyle, MaskFilter};
use super::devices::{draw_battery_bar, draw_device_badge, BatteryReading, DeviceListRow, DEVICE_ROW_H};
mod agent_body;
use agent_body::AgentBody;

const MESSAGE_ROW: f32 = 61.5;
const AGENT_ROW: f32 = 58.0;
const MAIL_ROW: f32 = 70.0;
const TODO_NOTICE_ROW: f32 = 64.0;
const NOTICE_RADIUS: f32 = 32.0;
const NOTICE_INSET: f32 = 8.0;
const MAIL_INSET: f32 = 10.0;

fn notice_row_radius(row: Rect, inset: f32) -> f32 {
    concentric_radius(NOTICE_RADIUS, inset, row.width(), row.height())
}

pub(super) struct TodoNoticeExit {
    item: TodoDueEntry,
    index: usize,
    motion: ciallo_checklist::CompletionMotion,
}

fn todo_notice_height(rows: &[TodoDueEntry], exits: &[TodoNoticeExit]) -> f32 {
    let live = rows.iter().filter(|row| !exits.iter().any(|exit| exit.item.run() == row.run())).count();
    TODO_NOTICE_ROW * (live as f32 + exits.iter().map(|exit| exit.motion.frame().height).sum::<f32>())
}
const OTP_ROW: f32 = 43.0;
const MAX_LIST_HEIGHT: f32 = 396.0;
const AGENT_HEADING_CENTER: f32 = 30.0;
const AGENT_BODY_TOP: f32 = 45.0;
const AGENT_BODY_LEFT: f32 = 62.0;
const AGENT_BODY_RIGHT: f32 = 40.0;
const AGENT_BODY_BOTTOM: f32 = 13.0;
const AGENT_CARD_EDGE: f32 = 10.0;
const AGENT_GROUP_HEADER: f32 = 36.0;

pub(super) struct AgentCardLayout {
    ctx: StyleContext,
    row: AgentReceipt,
    width: f32,
    expanded: bool,
    body: AgentBody,
    headline_height: f32,
    reply_top: f32,
    footer_top: f32,
    files_top: f32,
    chips_height: f32,
    chips: Vec<AgentFileChip>,
    usage_label: Option<String>,
    usage_beside_files: bool,
    content_height: f32,
}

impl AgentCardLayout {
    fn new(fonts: &crate::assets::fonts::FontSystem, row: &AgentReceipt, width: f32, expanded: bool) -> Self {
        let ctx = StyleContext::current();
        let body = AgentBody::new(fonts, &row.summary, width, row.error.is_some());
        let headline_height = row.error.as_ref().map_or(0.0, |text| fonts.text_height(text, width, &agent_error_spec()));
        let reply_top = headline_height + if headline_height > 0.0 && body.height > 0.0 { 5.0 } else { 0.0 };
        let reply_end = reply_top + body.height;
        let (chips, chip_height) = agent_file_chips(fonts, &row.context.files, expanded, width);
        let usage_label = row.usage.map(|usage| {
            let tokens = crate::token_prefs::count(usage.tokens);
            match usage.usd {
                Some(usd) if usd > 0.0 && usd < 0.001 => format!("本次 {tokens} Token · < $0.001"),
                Some(usd) => format!("本次 {tokens} Token · 约 ${usd:.3}"),
                None => format!("本次 {tokens} Token · 费用未知"),
            }
        });
        let usage_beside_files = chips.last().zip(usage_label.as_ref()).is_some_and(|(chip, label)|
            chip.rect.right + 6.0 + fonts.measure_width(label, &receipt_usage_spec()).ceil() <= width);
        let step_count = if row.error.is_some() { row.context.steps.len().min(3) } else { 0 };
        let footer_top = reply_end + if (step_count > 0 || chip_height > 0.0) && reply_end > 0.0 { 4.0 } else { 0.0 };
        let steps_height = if step_count > 0 { 8.0 + step_count as f32 * 19.0 } else { 0.0 };
        let files_top = footer_top + steps_height + if step_count > 0 && chip_height > 0.0 { 6.0 } else { 0.0 };
        let content_height = files_top + chip_height;
        Self { ctx, row: row.clone(), width, expanded, body, headline_height, reply_top, footer_top,
            files_top, chips_height: chip_height, chips, content_height, usage_label, usage_beside_files }
    }

    fn height(&self) -> f32 {
        (2.0 * AGENT_CARD_EDGE + AGENT_BODY_TOP + self.content_height + AGENT_BODY_BOTTOM)
            .clamp(81.0, MAX_LIST_HEIGHT)
    }
}

fn agent_error_spec() -> TextSpec {
    let design_ctx = StyleContext::current();
    let mut spec = design_ctx.text(TextScale::Heading, TextInk::Accent(AccentRole::Red));
    spec.max_lines = None;
    spec
}

fn receipt_usage_spec() -> TextSpec {
    StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right)
}

pub(super) fn hairline(canvas: &Canvas, row: Rect, inset: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color);
    canvas.draw_rect(Rect::new(row.left + inset, row.top, row.right - 14.0, row.top + 1.0), &paint);
}

fn device_event(kind: ActivityKind, summary: &str) -> Option<&str> {
    (kind == ActivityKind::DeviceBrief).then(|| summary.split(" · ").next().unwrap_or(summary))
}

fn device_detail_reading(item: &ActivityItem) -> (BatteryReading, &str) {
    let event = device_event(item.kind, &item.summary);
    let reading = BatteryReading { value: item.progress.filter(|_| !item.unavailable && event != Some("已断开")), charging: false };
    let status = if item.unavailable { "状态待更新" }
        else if item.kind == ActivityKind::DeviceLow && crate::activity_engine::signals_error(item.accent)
            && reading.value.is_some_and(|v| v <= 0.05) { "电量严重不足" }
        else { event.unwrap_or_else(|| reading.status(true, Some(true))) };
    (reading, status)
}

fn circle(canvas: &Canvas, x: f32, y: f32, size: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    canvas.draw_circle((x, y), size * 0.5, &paint);
}

fn meter(canvas: &Canvas, rect: Rect, value: Option<f32>, color: Color, track: Color) {
    let radius = rect.height() * 0.5;
    draw_surface(canvas, rect, radius, track, 0.0);
    if let Some(fraction) = value.filter(|value| *value > 0.0) {
        let fill = Rect::from_xywh(rect.left, rect.top, rect.width() * fraction.clamp(0.0, 1.0), rect.height());
        draw_surface(canvas, fill, radius, color, 0.0);
    }
}

// Only rows actually presented on the detail card count. Store their original
// identities so a later poll cannot replace what the user has read.
#[derive(Default)]
pub(super) struct ViewedNotice {
    id: String,
    epoch: u64,
    source_requested: bool,
    messages: Vec<Message>,
    letters: Vec<crate::mail_store::MailEntry>,
    results: Vec<(String, u64)>,
}

impl ViewedNotice {
    fn matches(&self, item: &ActivityItem) -> bool { self.id == item.id && self.epoch == item.epoch }

    fn result(&mut self, row: &AgentReceipt) {
        if !self.results.iter().any(|(id, epoch)| id == &row.id && *epoch == row.epoch) {
            self.results.push((row.id.clone(), row.epoch));
        }
    }
}

impl IslandView {
    pub(super) fn notice_source_requested(&mut self) {
        // The source handles its own confirmation, including deferred foreground
        // visits. Closing after a jump must not acknowledge the other rows.
        if let Some(view) = &mut self.viewed_notice { view.source_requested = true; }
    }

    pub(crate) fn finish_viewed_notice(&mut self, engine: &mut ActivityEngine,
        sources: &mut ActivitySourcesBridge, hub: &AgentHub) {
        if self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::MailInbox {
            sources.visit_inbox(engine, |account, uid| self.buttons.iter().any(|b|
                matches!(&b.target, ClickTarget::MailOpenLetter(a, id) if a == account && *id == uid)
                    && b.hit.bounds().height() >= 31.0));
        } else if self.mode == IslandMode::Settings && self.settings.active_tab == MAIL_TAB {
            sources.visit_inbox(engine, |account, uid| self.settings.inbox_shows(account, uid));
        }
        let Some(view) = &self.viewed_notice else { return };
        if matches!(self.mode, IslandMode::ActivityCard | IslandMode::Drawer)
            && self.activity_detail().is_some_and(|item| view.matches(item)) { return; }
        let view = self.viewed_notice.take().unwrap();
        if view.source_requested { return; }
        if !view.messages.is_empty() { crate::messenger::consume_viewed(&view.messages); }
        for (id, epoch) in &view.results { hub.mark_result_seen(id, Some(*epoch)); }
        if view.id == "mail:unread" { sources.consume_mail(&view.letters); }
        // Mail Agent messages are one-shot. Other groups are reconciled from
        // the remaining source rows on this same tick.
        let Some(item) = engine.get(&view.id).filter(|item| view.matches(item)) else { return };
        match item.kind {
            ActivityKind::MailNotice if view.id.starts_with("mail-agent:") && !view.letters.is_empty() =>
                engine.remove_ended(&view.id),
            ActivityKind::Network | ActivityKind::DiskLowSpace | ActivityKind::LowBattery | ActivityKind::DeviceLow =>
                engine.acknowledge_warning(&view.id),
            _ => {}
        }
    }

    // A group row's context menu can jump directly, before opening its detail.
    // A stale menu must not jump to a different row or a newer result.
    pub(super) fn receipt_target(&self, item: &ActivityItem, id: &str, epoch: u64) -> bool {
        let NoticePayload::Agents(rows) = &item.payload else { return false; };
        let matches = |row: &AgentReceipt| row.id == id && row.epoch == epoch;
        match item.kind {
            ActivityKind::AgentResult => rows.first().is_some_and(matches),
            ActivityKind::AgentGroup if self.notice_agent.is_some() =>
                self.selected_agent_receipt(rows).is_some_and(matches),
            ActivityKind::AgentGroup => rows.iter().any(matches),
            _ => false,
        }
    }

    pub(super) fn selected_agent_receipt<'a>(&self, rows: &'a [AgentReceipt]) -> Option<&'a AgentReceipt> {
        let (id, epoch) = self.notice_agent.as_ref()?;
        rows.iter().find(|row| &row.id == id && row.epoch == *epoch)
    }
    pub(super) fn banner_pose(banner: Option<&CompactNotice>, width: f32) -> ShellPose {
        let (width, height) = match banner {
            None => (width, metrics::MAIN_ISLAND_H),
            Some(CompactNotice::Link(_)) => (width.clamp(112.0, 240.0), metrics::MAIN_ISLAND_H),
            Some(CompactNotice::Otp(_)) => (width.max(240.0), metrics::MAIN_ISLAND_H),
            Some(CompactNotice::Activity(banner)) => match banner.kind {
                ActivityKind::DeviceCharging | ActivityKind::SystemPower => (300.0, 72.0),
                ActivityKind::DeviceBrief | ActivityKind::DeviceLow | ActivityKind::LowBattery => (width.max(300.0), 72.0),
                ActivityKind::Volume | ActivityKind::Brightness | ActivityKind::CapsLock => (width.max(300.0), metrics::MAIN_ISLAND_H),
                ActivityKind::TodoDue => (width.max(260.0), metrics::MAIN_ISLAND_H),
                _ => (width.max(348.0), 58.0),
            },
        };
        ShellPose { w: width, h: height, r: height * 0.5 }
    }

    fn agent_icon(&self, canvas: &Canvas, agent: &str, x: f32, y: f32, size: f32, dot: Option<Color>) {
        let glyph = if size == 24.0 { 14.0 } else if size >= 38.0 { 20.0 } else { 19.0 };
        self.draw_quota_logo(canvas, agent, x, y, glyph);
        if let Some(color) = dot {
            let diameter = if size == 24.0 { 6.5 } else { 8.5 };
            let offset = glyph * 0.5 + 1.0;
            circle(canvas, x + offset, y + offset, diameter, color);
        }
    }

    pub(super) fn draw_notification_icon(&self, canvas: &Canvas, id: &str, kind: ActivityKind, payload: &NoticePayload,
        summary: &str, x: f32, y: f32, size: f32, accent: Color) {
        if kind == ActivityKind::FocusTimer {
            let tint = crate::activity_engine::ActivityTone::display(accent);
            let glyph = size * 0.81;
            if id == crate::activity_sources::COUNTDOWN_DONE_ID {
                crate::ui::CountdownArtwork::draw_finished(canvas, x, y, glyph, tint);
            } else {
                let icon = if id == timers::activity(false) { crate::ui::PluginIconKind::Countdown } else { crate::ui::PluginIconKind::Pomodoro };
                self.countdown_art.draw(canvas, icon, x, y, glyph, tint);
            }
            return;
        }
        if let NoticePayload::Agents(rows) = payload {
            let stacked = kind == ActivityKind::AgentGroup && size == 24.0;
            let count = rows.len().min(if stacked { 3 } else { 1 });
            for (i, row) in rows.iter().take(count).enumerate() {
                self.agent_icon(canvas, &row.agent, x + i as f32 * 14.0, y, size,
                    (i + 1 == count).then_some(crate::activity_engine::ActivityTone::display(accent)));
            }
            return;
        }
        if let NoticePayload::Quota(quota) = payload {
            self.draw_quota_logo(canvas, &quota.agent_id, x, y, size.min(18.0));
            let (role, _) = quota_tone_and_status(quota, accent);
            circle(canvas, x + 8.0, y + 8.0, 5.0, theme::accent(role));
            return;
        }
        if let NoticePayload::Todos(rows) = payload {
            todo::due_ring(canvas, x, y, size.min(15.0), todo_notice_priority(rows), true);
            return;
        }
        if kind == ActivityKind::TodoList {
            crate::ui::draw_plugin_icon(canvas, crate::ui::PluginIconKind::Todo, x, y, size.min(17.0),
                theme::status_icon(theme::accent(AccentRole::Mint)));
            return;
        }
        if kind == ActivityKind::QqNotice {
            self.assets.icons.draw_qq(canvas, x, y, size);
            return;
        }
        if let NoticePayload::Device { kind: device, .. } = payload {
            let color = match kind {
                ActivityKind::DeviceLow if crate::activity_engine::signals_error(accent) => theme::accent(AccentRole::Red),
                ActivityKind::DeviceLow => theme::accent(AccentRole::Orange),
                ActivityKind::DeviceBrief if summary.starts_with("已断开") => theme::text(TextRole::Secondary),
                _ => theme::accent(AccentRole::Green),
            };
            let foreground = theme::status_icon(color);
            draw_device_icon(canvas, device, x, y, if size <= 24.0 { 15.0 } else { 19.0 }, foreground);
            return;
        }
        let (icon, tint) = match kind {
            ActivityKind::WeChatAttention => {
                draw_notice_icon(canvas, "wechat", x, y, size * 0.94, theme::accent(AccentRole::Green));
                return;
            }
            ActivityKind::MailNotice => {
                draw_notice_icon(canvas, "mail", x, y, (size * 0.91).min(29.0), theme::accent(AccentRole::Blue));
                return;
            }
            ActivityKind::Network if summary == "网络已断开" => ("wifi-off", theme::accent(AccentRole::Orange)),
            ActivityKind::Network if summary.starts_with("有线") => ("wired", theme::accent(AccentRole::Green)),
            ActivityKind::Network => ("wifi", theme::accent(AccentRole::Green)),
            ActivityKind::DiskLowSpace => ("disk", theme::accent(AccentRole::Orange)),
            ActivityKind::ResourceP0 => ("warning", theme::accent(AccentRole::Red)),
            _ => ("battery", crate::activity_engine::ActivityTone::display(accent)),
        };
        draw_notice_icon(canvas, icon, x, y, if size <= 24.0 { 17.0 } else { 28.0 }, tint);
    }

    pub(super) fn render_notification_banner(&self, canvas: &Canvas, rect: Rect, banner: &MainBanner, detailed: bool) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let cy = rect.center_y();
        match banner.kind {
            ActivityKind::Download => {
                let failed = crate::activity_engine::signals_error(banner.accent);
                let unconfirmed = banner.accent == crate::activity_engine::ActivityTone::Transfer.marker();
                let ink = theme::accent(if failed { AccentRole::Red } else { AccentRole::Green });
                let x = rect.left + 33.0;
                if unconfirmed {
                    Self::transfer_icon(canvas, "文件操作", x, cy, 22.0, theme::accent(AccentRole::Blue));
                } else if failed {
                    draw_notice_icon(canvas, "warning", x, cy, 25.0, ink);
                } else {
                    draw_progress_ring(canvas, x, cy, 28.0, 2.2, Some(1.0), ink, theme::opacity(ink, 0.16));
                    draw_icon_check(canvas, x, cy, 14.0, ink);
                }
                let left = x + 26.0;
                let width = rect.right - left - 24.0;
                fonts.draw_text_centered_y(canvas, &banner.title, left, cy - if detailed { 9.0 } else { 0.0 }, width,
                    &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                if detailed {
                    fonts.draw_text_centered_y(canvas, &banner.summary, left, cy + 10.0, width,
                        &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
                }
            }
            ActivityKind::TodoDue => {
                let NoticePayload::Todos(rows) = &banner.payload else { return; };
                let Some(row) = rows.iter().max_by_key(|row| (row.at_ms, row.priority)) else { return; };
                let time = todo_data::clock_label(row.at_ms);
                self.draw_compact_todo_line(canvas, rect.with_inset((16.0, 0.0)), &row.title,
                    Some((&time, TextInk::Role(TextRole::Secondary))),
                    |c, x, y| todo::due_ring(c, x, y, 15.0, row.priority, true));
            }
            ActivityKind::Volume | ActivityKind::Brightness | ActivityKind::CapsLock => {
                let icon = match banner.kind {
                    ActivityKind::CapsLock => "keyboard",
                    ActivityKind::Brightness => "sun",
                    _ if banner.summary == "已静音" => "muted",
                    _ => "volume",
                };
                draw_notice_icon(canvas, icon, rect.left + 26.0, cy, 20.0, theme::text(TextRole::Secondary));
                let title = design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
                let x = rect.left + 46.0;
                let label_w = fonts.measure_width(&banner.title, &title).ceil() + 1.0;
                fonts.draw_text_centered_y(canvas, &banner.title, x, cy, label_w, &title);
                let value = design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
                let value_w = fonts.measure_width(&banner.summary, &value).ceil().max(34.0);
                let value_x = rect.right - 17.0 - value_w;
                if banner.progress.is_some() {
                    let bar = Rect::new(x + label_w + 10.0, cy - 2.5, value_x - 9.0, cy + 2.5);
                    meter(canvas, bar, banner.progress, theme::text(TextRole::Secondary), theme::surface_style(SurfaceRole::Track).fill);
                }
                fonts.draw_text_centered_y(canvas, &banner.summary, value_x, cy, value_w, &value);
            }
            ActivityKind::QqNotice | ActivityKind::WeChatAttention => {
                if let NoticePayload::Messages(messages) = &banner.payload {
                    if let Some(group) = conversations(messages).first() {
                        self.draw_message_row(canvas, rect, group, detailed, true);
                    }
                }
            }
            ActivityKind::DeviceBrief | ActivityKind::DeviceCharging | ActivityKind::DeviceLow
            | ActivityKind::LowBattery | ActivityKind::SystemPower => {
                let system = banner.kind == ActivityKind::SystemPower;
                let reading = BatteryReading {
                    value: banner.progress.filter(|_| device_event(banner.kind, &banner.summary) != Some("已断开")),
                    charging: banner.kind == ActivityKind::DeviceCharging || (system && crate::activity_engine::signals_charging(banner.accent)),
                };
                let kind = match &banner.payload {
                    NoticePayload::Device { kind, .. } => crate::live_sources::device_kind(Some(kind), &banner.title),
                    _ => "battery",
                };
                let x = rect.left + 69.0;
                let width = rect.width() - 144.0;
                let status = match banner.kind {
                    ActivityKind::SystemPower if reading.charging => "正在充电",
                    ActivityKind::SystemPower => "使用电池供电",
                    ActivityKind::DeviceCharging => "开始充电",
                    ActivityKind::DeviceLow if crate::activity_engine::signals_error(banner.accent) => "电量严重不足",
                    ActivityKind::DeviceLow | ActivityKind::LowBattery => "电量过低",
                    _ => device_event(banner.kind, &banner.summary).unwrap_or(&banner.summary),
                };
                let connected = banner.kind == ActivityKind::DeviceBrief && status == "已连接";
                let foreground = theme::text(TextRole::Primary);
                let icon_x = rect.left + 37.0;
                if connected {
                    draw_device_icon(canvas, kind, icon_x, cy, 26.0, foreground);
                } else {
                    draw_device_badge(canvas, icon_x, cy, 38.0, kind, reading, system);
                }
                fonts.draw_text_centered_y(canvas, &banner.title, x, cy - 10.0, width,
                    &design_ctx.text(TextScale::Caption, TextInk::Color(foreground)));
                fonts.draw_text_centered_y(canvas, status, x, cy + 9.0, width, &design_ctx.text(TextScale::Heading, TextInk::Color(foreground)));
                self.device_preview_ring(canvas, rect.right - 39.0, cy, reading, connected);
            }
            ActivityKind::QuotaLow | ActivityKind::QuotaReset => {
                if let NoticePayload::Quota(quota) = &banner.payload {
                    self.draw_quota_row(canvas, rect, quota, banner.accent, detailed, true);
                }
            }
            ActivityKind::Network => {
                let tone = if crate::activity_engine::signals_charging(banner.accent) { theme::accent(AccentRole::Green) } else { theme::accent(AccentRole::Orange) };
                let icon = if banner.summary.starts_with("有线") { "wired" } else if banner.summary == "网络已断开" { "wifi-off" } else { "wifi" };
                let secondary = if !detailed || banner.details.is_empty() { banner.title.as_str() } else { banner.details.as_str() };
                let status = &banner.summary;
                let name_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
                let state_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
                let width = fonts.measure_width(secondary, &name_spec).max(fonts.measure_width(status, &state_spec)).ceil().min(rect.width() - 100.0);
                let start = rect.center_x() - (width + 56.0) * 0.5;
                draw_notice_icon(canvas, icon, start + 21.0, cy, 38.0, tone);
                fonts.draw_text_centered_y(canvas, secondary, start + 56.0, cy - 10.0, width, &name_spec);
                fonts.draw_text_centered_y(canvas, status, start + 56.0, cy + 10.0, width, &state_spec);
            }
            _ => self.rich_preview(canvas, rect, banner, detailed),
        }
    }

    fn draw_quota_logo(&self, canvas: &Canvas, id: &str, x: f32, y: f32, size: f32) {
        let (_, tint) = crate::quota_data::agent_style(id);
        let ground = if StyleContext::current().region == Region::NotificationCard {
            theme::QuotaSurface::Panel
        } else { theme::QuotaSurface::Clear };
        self.assets.icons.draw_agent(canvas, id, x, y, size, theme::quota_icon_at(tint, (x, y), ground));
    }

    fn device_preview_ring(&self, canvas: &Canvas, x: f32, y: f32, reading: BatteryReading, connected: bool) {
        let design_ctx = StyleContext::current();
        let value = reading.value;
        let color = if connected { theme::accent(AccentRole::Green) } else { reading.ink() };
        let digit = theme::text(TextRole::Primary);
        let color = theme::status_icon(color);
        if let Some(fraction) = value.filter(|&value| reading.charging && value > 0.0) {
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_color(colors::with_alpha(color, 0.42))
                .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(3.8).set_stroke_cap(skia_safe::paint::Cap::Round)
                .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 2.3, false));
            let oval = Rect::from_xywh(x - 21.1, y - 21.1, 42.2, 42.2);
            if fraction >= 1.0 { canvas.draw_oval(oval, &paint); }
            else { canvas.draw_arc(oval, -90.0, fraction * 360.0, false, &paint); }
        }
        let track = theme::opacity(color, if value.is_none() { 0.52 } else { 0.28 });
        draw_progress_ring(canvas, x, y, 46.0, 3.8, value, color, track);
        if connected {
            let text = value.map_or_else(|| "—".into(), |v| format!("{:.0}%", v * 100.0));
            let size = if text == "100%" { 11.5 } else { 13.0 };
            self.assets.fonts.draw_text_centered_y(canvas, &text, x - 19.0, y, 38.0,
                &design_ctx.text(TextScale::Reading, TextInk::Color(digit)).sized(size).align(TextAlign::Center));
        } else {
            self.draw_percentage(canvas, value, x, y, 13.5, 9.5, digit, true);
        }
    }

    fn draw_percentage(&self, canvas: &Canvas, value: Option<f32>, x: f32, y: f32, size: f32, unit: f32, color: Color, centered: bool) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let number = value.map_or_else(|| "—".into(), |v| format!("{:.0}", v * 100.0));
        let number_size = if centered && number == "100" { 12.0 } else { size };
        let number_spec = design_ctx.text(TextScale::Reading, TextInk::Color(color)).sized(number_size);
        let unit_color = if centered { color }
            else { theme::status_text(theme::text(TextRole::Secondary)) };
        let unit_spec = design_ctx.text(TextScale::Reading, TextInk::Color(unit_color)).sized(unit);
        let n = fonts.measure_width(&number, &number_spec);
        let u = if value.is_some() { fonts.measure_width("%", &unit_spec) + 0.5 } else { 0.0 };
        let left = x - (n + u) * if centered { 0.5 } else { 1.0 };
        fonts.draw_text_centered_y(canvas, &number, left, y, n + 1.0, &number_spec);
        if u > 0.0 { fonts.draw_text_centered_y(canvas, "%", left + n + 0.5, y + (number_size - unit) * 0.22, u + 1.0, &unit_spec); }
    }

    fn rich_preview(&self, canvas: &Canvas, rect: Rect, banner: &MainBanner, detailed: bool) {
        let design_ctx = StyleContext::current();
        let agent_preview = match &banner.payload { NoticePayload::Agents(rows) if detailed => rows.first().map(AgentReceipt::preview_text), _ => None };
        let (title, body, time, status, tone) = match &banner.payload {
            NoticePayload::Agents(rows) => {
                let Some(row) = rows.first() else { return; };
                let status = if crate::activity_engine::signals_error(row.accent) { "出错" } else { row.status.as_str() };
                let title = if detailed || banner.kind == ActivityKind::AgentGroup { &banner.title } else { &row.name };
                (title.as_str(), agent_preview.as_deref().unwrap_or("有新结果待查看"),
                    row.elapsed.clone(), status.to_owned(), agent_tone(row))
            }
            NoticePayload::Mail(rows) => {
                let Some(row) = rows.first() else { return; };
                let (title, body) = if detailed { (row.from_name.as_str(), row.subject.as_str()) } else { ("新邮件", "有新内容待查看") };
                (title, body, time_label(row.date_ms), format!("{} 封", rows.len()), theme::accent(AccentRole::Blue))
            }
            _ => (banner.title.as_str(), banner.details.as_str(), String::new(), banner.summary.clone(),
                if crate::activity_engine::signals_error(banner.accent) { theme::accent(AccentRole::Red) } else { theme::accent(AccentRole::Orange) }),
        };
        let x = rect.left + 59.0;
        let cy = rect.center_y();
        self.draw_notification_icon(canvas, &banner.id, banner.kind, &banner.payload, &banner.summary, rect.left + 29.0, cy, 38.0, tone);
        let fonts = &self.assets.fonts;
        let status_spec = design_ctx.text(TextScale::Reading, TextInk::Color(tone)).align(TextAlign::Right);
        let status_w = fonts.measure_width(&status, &status_spec).ceil() + 1.0;
        let width = rect.right - 16.0 - status_w - 10.0 - x;
        let time_spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary));
        let title_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let time_w = fonts.measure_width(&time, &time_spec).ceil() + 1.0;
        let title_w = fonts.measure_width(title, &title_spec).ceil().min((width - time_w - 6.0).max(1.0));
        fonts.draw_text_centered_y(canvas, title, x, cy - 8.0, title_w + 1.0, &title_spec);
        fonts.draw_text_centered_y(canvas, &time, x + title_w + 6.0, cy - 8.0, time_w, &time_spec);
        fonts.draw_text_centered_y(canvas, body, x, cy + 9.0, width, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        fonts.draw_text_centered_y(canvas, &status, rect.right - 16.0 - status_w, cy, status_w, &status_spec);
    }

    fn draw_message_row(&self, canvas: &Canvas, row: Rect, group: &Conversation<'_>, detailed: bool, preview: bool) {
        let ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let wechat = group.latest.source == "wechat";
        let title = match (wechat, detailed, preview) {
            (true, _, true) => "微信",
            (true, _, false) => "微信消息",
            (false, true, _) => group.latest.title.as_str(),
            (false, false, true) => "QQ",
            (false, false, false) => "QQ 消息",
        };
        let body = if wechat { "有新消息待查看" } else if !detailed {
            if preview { "有新消息待查看" } else { "有新内容待查看" }
        } else if group.latest.body.is_empty() { "新消息" } else { &group.latest.body };
        let time = time_label(group.latest.at);
        let time_spec = ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right);
        let time_w = fonts.measure_width(&time, &time_spec).ceil() + 1.0;
        let (icon, left, right, top, bottom, gap) = if preview {
            (29.0, 57.0, 16.0, row.center_y() - 8.0, row.center_y() + 9.0, 10.0)
        } else {
            (30.0, 60.0, 14.0, row.top + 20.0, row.top + 38.0, 12.0)
        };
        let x = row.left + left;
        let tx = row.right - right - time_w;
        let width = (tx - x - gap).max(1.0);
        self.draw_message_avatar(canvas, row.left + icon, row.center_y(), wechat, group.avatar.filter(|_| detailed));
        self.draw_message_heading(canvas, title, group.count, x, top, width, preview, wechat);
        fonts.draw_text_centered_y(canvas, body, x, bottom, width, &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        fonts.draw_text_centered_y(canvas, &time, tx, top, time_w, &time_spec);
    }

    fn draw_message_avatar(&self, canvas: &Canvas, x: f32, y: f32, wechat: bool, avatar: Option<&Avatar>) {
        if wechat {
            draw_notice_icon(canvas, "wechat", x, y, 31.0, theme::accent(AccentRole::Green));
            return;
        }
        if let Some(Avatar(image)) = avatar {
            let dest = Rect::from_xywh(x - 18.0, y - 18.0, 36.0, 36.0);
            canvas.save();
            canvas.clip_path(&outline(dest, 18.0), ClipOp::Intersect, true);
            let scale = 36.0 / image.width().min(image.height()) as f32;
            let (width, height) = (image.width() as f32 * scale, image.height() as f32 * scale);
            let cover = Rect::from_xywh(x - width * 0.5, y - height * 0.5, width, height);
            canvas.draw_image_rect_with_sampling_options(image, None, cover, icon_sampling(), &Paint::default());
            canvas.restore();
            let mark = Rect::from_xywh(dest.right - 12.0, dest.bottom - 13.0, 14.0, 14.0);
            self.assets.icons.draw_qq(canvas, mark.center_x(), mark.center_y(), 14.0);
        } else {
            self.assets.icons.draw_qq(canvas, x, y, 29.0);
        }
    }

    fn draw_message_heading(&self, canvas: &Canvas, title: &str, count: usize, x: f32, y: f32, width: f32, preview: bool, wechat: bool) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let title_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let accent = if wechat { AccentRole::Green } else { AccentRole::Blue };
        let count_spec = design_ctx.text(TextScale::SmallReading, TextInk::Accent(accent));
        let count = if count <= 1 { String::new() } else if !preview { count.to_string() }
            else if wechat { format!("{count} 条新提醒") } else { format!("{count} 条新消息") };
        let count_w = if count.is_empty() { 0.0 } else { fonts.measure_width(&count, &count_spec).ceil() + 8.0 };
        let title_w = fonts.measure_width(title, &title_spec).ceil().min((width - count_w).max(1.0));
        fonts.draw_text_centered_y(canvas, title, x, y, title_w + 1.0, &title_spec);
        if count_w > 0.0 { fonts.draw_text_centered_y(canvas, &count, x + title_w + 7.0, y + 0.5, count_w, &count_spec); }
    }

    pub(super) fn compact_notice_tone(item: &ActivityItem) -> AccentRole {
        if let NoticePayload::Quota(quota) = &item.payload {
            quota_tone_and_status(quota, item.accent).0
        } else if item.kind == ActivityKind::WeChatAttention {
            AccentRole::Green
        } else {
            AccentRole::Blue
        }
    }

    pub(super) fn draw_side_summary(&self, canvas: &Canvas, item: &ActivityItem, summary: &str,
        x: f32, y: f32, width: f32,
    ) {
        let design_ctx = StyleContext::current();
        let spec = if item.kind.is_todo() {
            seats::todo_summary_spec(item)
        } else if let NoticePayload::Quota(quota) = &item.payload {
            let (role, _) = quota_tone_and_status(quota, item.accent);
            design_ctx.text(TextScale::Reading, TextInk::Color(theme::status_text(theme::accent(role))))
        } else if item.kind == ActivityKind::DeviceLow {
            let role = if crate::activity_engine::signals_error(item.accent) { AccentRole::Red } else { AccentRole::Orange };
            design_ctx.text(TextScale::Reading, TextInk::Color(theme::status_text(theme::accent(role))))
        } else {
            let color = if item.kind == ActivityKind::AgentGroup { theme::text(TextRole::Primary) } else { crate::activity_engine::ActivityTone::display(item.accent) };
            design_ctx.text(TextScale::Reading, TextInk::Color(color))
        };
        self.assets.fonts.draw_text_centered_y(canvas, summary, x, y, width, &spec);
    }

    pub(super) fn draw_charge_cell(&self, canvas: &Canvas, item: &ActivityItem, x: f32, y: f32) {
        let color = if item.unavailable { theme::text(TextRole::Secondary) } else { theme::accent(AccentRole::Green) };
        let ink = theme::status_icon(color);
        crate::primitives::draw_icon_charging_battery(canvas, x, y, 20.0,
            item.progress.filter(|_| !item.unavailable), ink, !item.unavailable);
    }

    pub(super) fn draw_charge_value(&self, canvas: &Canvas, item: &ActivityItem, x: f32, y: f32, width: f32) {
        let design_ctx = StyleContext::current();
        let reading = BatteryReading { value: item.progress.filter(|_| !item.unavailable), charging: !item.unavailable };
        let text = reading.value.map_or_else(|| "—".into(), |level| format!("{:.0}%", level * 100.0));
        let spec = design_ctx.text(TextScale::Reading, TextInk::Color(theme::status_text(reading.ink()))).align(TextAlign::Right);
        self.assets.fonts.draw_text_centered_y(canvas, &text, x, y, width, &spec);
    }

    pub(super) fn draw_charge_side(&self, canvas: &Canvas, item: &ActivityItem, rect: Rect, peek: f32, lines: usize, title: (f32, f32)) {
        let design_ctx = StyleContext::current();
        let x = rect.left + lerp(21.0, rect.height() * 0.5, peek);
        let summary_x = x + 15.0;
        let summary_w = (rect.right - summary_x - 11.0).max(1.0);
        let cy = rect.center_y();
        self.draw_charge_cell(canvas, item, x, cy);
        let (title_alpha, title_y) = title;
        if title_alpha > 0.0 {
            let ink = theme::opacity(theme::text(TextRole::Primary), title_alpha);
            self.assets.fonts.draw_text(canvas, &item.title, summary_x, rect.top + 9.0 + title_y, summary_w,
                &design_ctx.text(TextScale::Heading, TextInk::Color(ink)).max_lines(lines));
        }
        let y = lerp(cy, rect.top + if lines == 1 { 41.0 } else { 59.0 }, peek);
        if peek > 0.0 {
            let reading = BatteryReading { value: item.progress, charging: !item.unavailable };
            let state = reading.status(!item.unavailable, Some(true));
            let ink = theme::opacity(theme::text(TextRole::Secondary), title_alpha);
            self.assets.fonts.draw_text_centered_y(canvas, state, summary_x, y, (summary_w - 34.0).max(1.0),
                &design_ctx.text(TextScale::Caption, TextInk::Color(ink)));
        }
        self.draw_charge_value(canvas, item, summary_x, y, summary_w);
    }

    fn active_charging_rows<'a>(&'a self, selected: &'a ActivityItem) -> impl Iterator<Item = &'a ActivityItem> {
        std::iter::once(selected)
            .chain(self.charging_rows.iter().filter(move |item| item.id != selected.id || item.epoch != selected.epoch))
            .filter(|item| item.kind == ActivityKind::DeviceCharging && !item.unavailable
                && matches!(item.payload, NoticePayload::Device { .. }))
    }

    pub(super) fn notice_pose(&self, item: Option<&ActivityItem>) -> ShellPose {
        let (w, h) = match item.map(|item| &item.payload) {
            Some(NoticePayload::Messages(rows)) =>
                (424.0, 2.0 * NOTICE_INSET + (MESSAGE_ROW * conversations(rows).len().max(1) as f32).min(MAX_LIST_HEIGHT)),
            Some(NoticePayload::Agents(rows)) if item.is_some_and(|item| item.kind == ActivityKind::AgentGroup) => (
                424.0_f32.min((self.viewport.1 - self.viewport.0).max(1.0)),
                self.selected_agent_receipt(rows).map_or_else(
                    || 2.0 * NOTICE_INSET + (AGENT_ROW * rows.len().max(1) as f32).min(MAX_LIST_HEIGHT),
                    |row| AGENT_GROUP_HEADER + self.agent_card_height(row)),
            ),
            Some(NoticePayload::Agents(rows)) => (
                424.0_f32.min((self.viewport.1 - self.viewport.0).max(1.0)),
                rows.first().map_or(90.0, |row| self.agent_card_height(row)),
            ),
            Some(NoticePayload::Mail(rows)) => (424.0, 2.0 * MAIL_INSET + self.mail_height(rows).min(MAX_LIST_HEIGHT)),
            Some(NoticePayload::Quota(_)) => (424.0, 2.0 * NOTICE_INSET + MESSAGE_ROW),
            Some(NoticePayload::Todos(rows)) => (424.0, 2.0 * NOTICE_INSET + todo_notice_height(rows, &self.todo_notice_exits).clamp(TODO_NOTICE_ROW, MAX_LIST_HEIGHT)),
            Some(NoticePayload::Device { .. }) => {
                let height = item.filter(|item| item.kind == ActivityKind::DeviceCharging).map_or(116.0, |selected| {
                    let count = self.active_charging_rows(selected).count().max(1);
                    (46.0 + DEVICE_ROW_H * count as f32).min(MAX_LIST_HEIGHT)
                });
                (388.0, height)
            }
            _ => (424.0, 76.0),
        };
        ShellPose { w, h, r: NOTICE_RADIUS }
    }

    pub(super) fn render_activity_card(&mut self, canvas: &Canvas, rect: Rect, interactive: bool) {
        let Some(item) = self.activity_detail().cloned() else { return; };
        if interactive && !item.unavailable && matches!(self.mode, IslandMode::ActivityCard | IslandMode::Drawer)
            && matches!(item.kind, ActivityKind::QqNotice | ActivityKind::WeChatAttention | ActivityKind::MailNotice
                | ActivityKind::AgentResult | ActivityKind::AgentGroup | ActivityKind::Network
                | ActivityKind::DiskLowSpace | ActivityKind::LowBattery | ActivityKind::DeviceLow)
            && self.viewed_notice.as_ref().is_none_or(|view| !view.matches(&item)) {
            self.viewed_notice = Some(ViewedNotice { id: item.id.clone(), epoch: item.epoch, ..Default::default() });
        }
        self.notice_scroll_max = 0.0;
        match &item.payload {
            NoticePayload::Device { .. } if item.kind == ActivityKind::DeviceCharging =>
                self.render_charging_card(canvas, rect, &item, interactive),
            NoticePayload::Device { .. } => self.render_device_card(canvas, rect, &item),
            NoticePayload::Messages(rows) => self.render_message_card(canvas, rect, rows, interactive),
            NoticePayload::Agents(rows) if item.kind == ActivityKind::AgentGroup => {
                if let Some(row) = self.selected_agent_receipt(rows) {
                    if interactive {
                        self.register_btn(rect, NOTICE_RADIUS, ClickTarget::OpenAgentResult(row.id.clone(), row.epoch));
                    }
                    let back = Rect::from_xywh(rect.left + 16.0, rect.top + 9.0, 28.0, 28.0);
                    self.draw_back_icon_btn(canvas, back, ClickTarget::BackToAgentReceipts, interactive);
                    self.render_agent_result(canvas, Rect::new(rect.left, rect.top + AGENT_GROUP_HEADER, rect.right, rect.bottom), row, interactive);
                } else {
                    self.render_agent_group(canvas, rect, rows, interactive);
                }
            }
            NoticePayload::Agents(rows) if item.kind == ActivityKind::AgentResult => {
                if let Some(row) = rows.first() { self.render_agent_result(canvas, rect, row, interactive); }
            }
            NoticePayload::Mail(rows) => self.render_mail_card(canvas, rect, &item, rows, interactive),
            NoticePayload::Quota(quota) => self.render_quota_card(canvas, rect, &item, quota, interactive),
            NoticePayload::Todos(rows) => self.render_todo_due_card(canvas, rect, rows, interactive),
            _ => self.render_resource_row(canvas, rect, &item, interactive),
        }
    }

    fn render_todo_due_card(&mut self, canvas: &Canvas, rect: Rect, rows: &[TodoDueEntry], interactive: bool) {
        let ctx = StyleContext::current();
        let assets = self.assets.clone();
        let inside = rect.with_inset((NOTICE_INSET, NOTICE_INSET));
        let content = todo_notice_height(rows, &self.todo_notice_exits);
        let mut shown: Vec<_> = rows.iter()
            .filter(|row| !self.todo_notice_exits.iter().any(|exit| exit.item.run() == row.run()))
            .map(|row| (row.clone(), None)).collect();
        // Each position was recorded after earlier completions had left the live list.
        for exit in self.todo_notice_exits.iter().rev() {
            shown.insert(exit.index.min(shown.len()), (exit.item.clone(), Some(exit.motion.frame())));
        }
        let now = todo_data::now_ms();
        let hover = match &self.hovered {
            Some(ClickTarget::TodoNoticeRow(id) | ClickTarget::TodoNoticeComplete(id) | ClickTarget::TodoNoticeSnooze(id, _)) =>
                shown.iter().position(|(row, frame)| row.id == *id && frame.is_none()),
            _ => None,
        };
        self.notice_list(canvas, inside, content, interactive, |view, visible| {
            let mut y = inside.top - view.notice_scroll;
            for (i, (item, frame)) in shown.iter().enumerate() {
                let row = Rect::from_xywh(inside.left, y, inside.width(), TODO_NOTICE_ROW * frame.map_or(1.0, |f| f.height));
                y = row.bottom;
                if !row.intersects(visible) { continue; }
                let interactive = interactive && frame.is_none();
                if let Some(frame) = frame {
                    canvas.save();
                    canvas.clip_rect(row, ClipOp::Intersect, true);
                    canvas.save_layer_alpha_f(Some(row), frame.opacity);
                }
                if group_separator_visible(i, hover) { hairline(canvas, row, 48.0, theme::divider()); }
                let radius = notice_row_radius(row, NOTICE_INSET);
                if hover == Some(i) { theme::draw_surface(canvas, row, radius, SurfaceRole::HoverSurface); }
                view.register_visible_row(row, visible, radius, ClickTarget::TodoNoticeRow(item.id), interactive);

                let complete = ClickTarget::TodoNoticeComplete(item.id);
                let check = Rect::from_xywh(row.left + 8.0, row.top + 8.0, 28.0, 28.0);
                view.draw_todo_checkbox(canvas, check, visible, complete.clone(), item.priority, frame.map_or(0.0, |f| f.mark), interactive);

                let fonts = &assets.fonts;
                let x = row.left + 48.0;
                let right = row.right - 16.0;
                let clock = ctx.text(TextScale::SmallReading, TextInk::Accent(todo::due_accent(item.priority))).align(TextAlign::Right);
                let time = todo_data::date_label(item.at_ms, now, false);
                let width = fonts.measure_width(&time, &clock).ceil() + 2.0;
                let time_x = right - width;
                fonts.draw_text_centered_y(canvas, &item.title, x, row.top + 22.0, (time_x - x - 12.0).max(1.0),
                    &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                fonts.draw_text_centered_y(canvas, &time, time_x, row.top + 22.0, width, &clock);

                let top = row.top + 34.0;
                let finish = Rect::from_xywh(x - 8.0, top, 40.0, 24.0);
                view.todo_text_button(canvas, finish, visible, complete, "完成", TextRole::Primary, ButtonStyle::ghost(), interactive);
                let presets = [
                    (Snooze::FifteenMinutes, "推迟 15 分", 72.0),
                    (Snooze::OneHour, "1 小时", 55.0),
                    (Snooze::Tomorrow, "明天", 40.0),
                ];
                let available = (right - finish.right - 8.0).max(0.0);
                let total: f32 = presets.iter().map(|(_, _, width)| width).sum();
                let scale = (available / total).min(1.0);
                let mut left = right - total * scale;
                for (delay, label, width) in presets {
                    let width = width * scale;
                    let area = Rect::from_xywh(left, top, width, 24.0);
                    view.todo_text_button(canvas, area, visible, ClickTarget::TodoNoticeSnooze(item.id, delay),
                        label, TextRole::Secondary, ButtonStyle::ghost(), interactive);
                    left += width;
                }
                if frame.is_some() { canvas.restore(); canvas.restore(); }
            }
        });
    }

    pub(super) fn resolve_todo_notice(&mut self, store: &mut ConfigStore, engine: &mut ActivityEngine,
        sources: &mut ActivitySourcesBridge, id: u64, delay: Option<Snooze>,
    ) {
        let now = todo_data::now_ms();
        if delay.is_none() && self.activity_detail().is_some_and(|item| item.kind == ActivityKind::TodoDue) {
            if let Some(NoticePayload::Todos(rows)) = engine.get(todo_data::DUE_ACTIVITY).map(|item| &item.payload) {
                if let Some((index, row)) = rows.iter().enumerate().find(|(_, row)| row.id == id) {
                    self.todo_notice_exits.push(TodoNoticeExit {
                        item: row.clone(), index, motion: Default::default(),
                    });
                }
            }
        }
        store.edit_todos(|list| match delay {
            Some(delay) => list.snooze(id, delay, now),
            None => list.set_done(id, true, now),
        });
        self.sync_resolved_todos(store, engine, sources, now);
    }

    pub(super) fn sync_resolved_todos(&mut self, store: &ConfigStore, engine: &mut ActivityEngine,
        sources: &mut ActivitySourcesBridge, now: i64,
    ) {
        sources.sync_todos(engine, &store.cfg, &store.todos, now);
        if engine.get(todo_data::DUE_ACTIVITY).is_none() && self.todo_notice_exits.is_empty() {
            self.close_todo_notice(store.main_island_width_dip());
        }
    }

    pub(super) fn tick_todo_notice_exits(&mut self, dt: f32, reduced: bool, engine: &ActivityEngine, width: f32) {
        if self.todo_notice_exits.is_empty() { return; }
        if !matches!(self.mode, IslandMode::ActivityCard | IslandMode::Drawer)
            || !self.activity_detail().is_some_and(|item| item.kind == ActivityKind::TodoDue) {
            self.todo_notice_exits.clear();
            return;
        }
        self.todo_notice_exits.retain_mut(|exit| {
            exit.motion.advance(dt, reduced);
            !exit.motion.finished()
        });
        if self.todo_notice_exits.is_empty() && engine.get(todo_data::DUE_ACTIVITY).is_none() {
            self.close_todo_notice(width);
        }
    }

    fn close_todo_notice(&mut self, width: f32) {
        if self.mode == IslandMode::Drawer {
            self.close_drawer_detail(width);
        } else if self.mode == IslandMode::ActivityCard {
            if let Some(flight) = &mut self.side_focus {
                flight.return_to_seat = false;
                if let NoticePayload::Todos(rows) = &mut flight.item.payload { rows.clear(); }
            }
            self.set_mode(IslandMode::Archipelago, width);
        }
    }

    fn render_message_card(&mut self, canvas: &Canvas, rect: Rect, messages: &[Message], interactive: bool) {
        let cards = conversations(messages);
        let actions: Vec<_> = cards.iter().map(|group| {
            if group.latest.source == "wechat" { ClickTarget::OpenActivitySource }
            else { ClickTarget::OpenQqConversation(group.target.unwrap_or(&group.latest.id).into()) }
        }).collect();
        if interactive && actions.len() == 1 { self.register_btn(rect, NOTICE_RADIUS, actions[0].clone()); }
        let hover = actions.iter().position(|target| self.hovered.as_ref() == Some(target));
        let inside = rect.with_inset((NOTICE_INSET, NOTICE_INSET));
        self.notice_list(canvas, inside, cards.len() as f32 * MESSAGE_ROW, interactive, |view, visible| {
            for (i, group) in cards.iter().enumerate() {
                let row = Rect::from_xywh(inside.left, inside.top + i as f32 * MESSAGE_ROW - view.notice_scroll, inside.width(), MESSAGE_ROW);
                if !row.intersects(visible) { continue; }
                if group_separator_visible(i, hover) { hairline(canvas, row, 60.0, theme::divider()); }
                let radius = notice_row_radius(row, NOTICE_INSET);
                if Some(i) == hover { theme::draw_surface(canvas, row, radius, SurfaceRole::HoverSurface); }
                view.draw_message_row(canvas, row, group, view.detailed_notifications, false);
                if let Some(read) = view.viewed_notice.as_mut().filter(|_| interactive && visible.contains(row.center())) {
                    for message in messages.iter().filter(|message| group.contains(message)) {
                        if !read.messages.iter().any(|old| old.same_receipt(message)) {
                            read.messages.push(message.clone());
                        }
                    }
                }
                view.register_visible_row(row, visible, radius, actions[i].clone(), interactive);
            }
        });
    }

    fn render_charging_card(&mut self, canvas: &Canvas, rect: Rect, selected: &ActivityItem, interactive: bool) {
        let design_ctx = StyleContext::current();
        let inside = Rect::new(rect.left + 16.0, rect.top + 36.0, rect.right - 16.0, rect.bottom - 10.0);
        let count = self.active_charging_rows(selected).count();
        let fonts = &self.assets.fonts;
        fonts.draw_text_centered_y(canvas, "正在充电", inside.left + 7.0, rect.top + 21.0, 150.0,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        if count == 0 {
            self.notice_scroll = 0.0;
            fonts.draw_text_centered_y(canvas, "暂无正在充电的设备", inside.left, inside.center_y(), inside.width(),
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            return;
        }
        fonts.draw_text_centered_y(canvas, &format!("{count} 台设备"), inside.right - 98.0, rect.top + 21.0, 90.0,
            &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
        self.notice_list(canvas, inside, count as f32 * DEVICE_ROW_H, interactive, |view, visible| {
            let rows = view.active_charging_rows(selected).filter_map(|item| match &item.payload {
                NoticePayload::Device { kind, .. } => Some(DeviceListRow {
                    name: &item.title, kind,
                    reading: BatteryReading { value: item.progress, charging: true },
                    disconnected: false,
                }),
                _ => None,
            });
            view.draw_device_rows(canvas, visible, view.notice_scroll, rows, interactive);
        });
    }

    fn render_device_card(&mut self, canvas: &Canvas, rect: Rect, selected: &ActivityItem) {
        let NoticePayload::Device { kind, transport } = &selected.payload else { return; };
        let (reading, status) = device_detail_reading(selected);
        let kind = crate::live_sources::device_kind(Some(kind), &selected.title);
        let x = rect.left + 80.0;
        let right = rect.right - 20.0;
        let (icon_x, icon_y) = (rect.left + 44.0, rect.top + 42.0);
        if selected.kind == ActivityKind::DeviceBrief && status == "已连接" {
            draw_device_icon(canvas, kind, icon_x, icon_y, 30.0, theme::text(TextRole::Primary));
        } else {
            draw_device_badge(canvas, icon_x, icon_y, 48.0, kind, reading, false);
        }
        self.draw_device_heading(canvas, &selected.title, transport, x, rect.top + 32.0, right - x - 74.0, 15.5);
        self.draw_device_status(canvas, status, x, rect.top + 55.0, right - x - 74.0, reading);
        self.draw_percentage(canvas, reading.value, right, rect.top + 42.0, 28.0, 13.0, theme::status_text(reading.ink()), false);
        draw_battery_bar(canvas, Rect::new(rect.left + 20.0, rect.top + 86.0, right, rect.top + 93.0), reading);
    }

    fn render_agent_group(&mut self, canvas: &Canvas, rect: Rect, rows: &[AgentReceipt], interactive: bool) {
        let design_ctx = StyleContext::current();
        let inside = rect.with_inset((NOTICE_INSET, NOTICE_INSET));
        let actions: Vec<_> = rows.iter().map(|row| ClickTarget::ViewAgentReceipt(row.id.clone(), row.epoch)).collect();
        let hover = actions.iter().position(|target| self.hovered.as_ref() == Some(target));
        self.notice_list(canvas, inside, rows.len() as f32 * AGENT_ROW, interactive, |view, visible| {
            for (i, result) in rows.iter().enumerate() {
                let row = Rect::from_xywh(inside.left, inside.top + i as f32 * AGENT_ROW - view.notice_scroll, inside.width(), AGENT_ROW);
                if !row.intersects(visible) { continue; }
                if let Some(read) = view.viewed_notice.as_mut().filter(|_| interactive && visible.contains(row.center())) {
                    read.result(result);
                }
                let hovered = hover == Some(i);
                if i > 0 && group_separator_visible(i, hover) {
                    hairline(canvas, row, 60.0, theme::divider());
                }
                let radius = notice_row_radius(row, NOTICE_INSET);
                if hovered { theme::draw_surface(canvas, row, radius, SurfaceRole::HoverSurface); }
                view.agent_icon(canvas, &result.agent, row.left + 30.0, row.top + 24.0, 36.0, None);
                let fonts = &view.assets.fonts;
                let x = row.left + 60.0;
                let status = design_ctx.text(TextScale::SmallReading, TextInk::Color(agent_tone(result))).align(TextAlign::Right);
                let status_w = fonts.measure_width(&result.status, &status).ceil() + 1.0;
                let status_x = row.right - 38.0 - status_w;
                let copy_right = status_x - 12.0;
                let time = time_label(result.epoch);
                let clock = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right);
                let time_w = fonts.measure_width(&time, &clock).ceil() + 2.0;
                let time_x = copy_right - time_w;
                let name = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
                let project = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary));
                let distinct = view.detailed_notifications && !result.project.is_empty() && result.project != result.name;
                let available = (time_x - x - 7.0).max(1.0);
                let project_width = if distinct {
                    (fonts.measure_width(&result.project, &project).ceil() + 2.0).min(100.0).min(available * 0.53)
                } else { 0.0 };
                let name_width = (fonts.measure_width(&result.name, &name).ceil() + 2.0)
                    .min((available - project_width - if distinct { 7.0 } else { 0.0 }).max(1.0));
                let y = row.top + 20.0;
                fonts.draw_text_centered_y(canvas, &result.name, x, y, name_width, &name);
                if distinct {
                    fonts.draw_text_centered_y(canvas, &result.project, x + name_width + 7.0, y + 1.0, project_width, &project);
                }
                fonts.draw_text_centered_y(canvas, &time, time_x, y + 1.0, time_w, &clock);
                let summary = if view.detailed_notifications { result.preview_text() } else { "有新结果待查看".to_owned() };
                fonts.draw_text_centered_y(canvas, &summary, x, row.top + 38.0, (copy_right - x).max(1.0),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if result.error.is_some() { theme::accent(AccentRole::Red) } else { theme::text(TextRole::Secondary) })));
                fonts.draw_text_centered_y(canvas, &result.status, status_x, row.center_y(), status_w, &status);
                if hovered { draw_icon_chevron_right(canvas, row.right - 19.0, row.center_y(), 10.0, theme::text(TextRole::Tertiary)); }
                view.register_visible_row(row, visible, radius, actions[i].clone(), interactive);
            }
        });
    }

    fn agent_card_layout(&self, row: &AgentReceipt, card_width: f32) -> Rc<AgentCardLayout> {
        let width = (card_width - 2.0 * AGENT_CARD_EDGE - AGENT_BODY_LEFT - AGENT_BODY_RIGHT).max(1.0);
        let mut cache = self.agent_card_layout.borrow_mut();
        let ctx = StyleContext::current();
        if let Some(layout) = cache.as_ref().filter(|layout| layout.ctx == ctx && layout.width == width
            && layout.expanded == self.notice_files_expanded && &layout.row == row)
        {
            return layout.clone();
        }
        let layout = Rc::new(AgentCardLayout::new(&self.assets.fonts, row, width, self.notice_files_expanded));
        *cache = Some(layout.clone());
        layout
    }

    fn agent_card_height(&self, row: &AgentReceipt) -> f32 {
        let width = 424.0_f32.min((self.viewport.1 - self.viewport.0).max(1.0));
        self.agent_card_layout(row, width).height()
    }

    fn render_agent_result(&mut self, canvas: &Canvas, rect: Rect, row: &AgentReceipt, interactive: bool) {
        if let Some(read) = self.viewed_notice.as_mut().filter(|_| interactive) { read.result(row); }
        let design_ctx = StyleContext::current();
        let layout = self.agent_card_layout(row, rect.width());
        let hit = rect.with_inset((AGENT_CARD_EDGE, AGENT_CARD_EDGE));
        let action = ClickTarget::OpenAgentResult(row.id.clone(), row.epoch);
        let toggle = ClickTarget::ToggleAgentResultFiles(row.id.clone(), row.epoch);
        let hovered = self.hovered.as_ref() == Some(&action);
        let radius = notice_row_radius(hit, AGENT_CARD_EDGE);
        if interactive { self.register_btn(rect, NOTICE_RADIUS, action); }
        if hovered {
            let ink = if row.error.is_some() { colors::with_alpha(theme::accent(AccentRole::Red), 0.09) } else { theme::surface_style(SurfaceRole::HoverSurface).fill };
            draw_surface(canvas, hit, radius, ink, 0.0);
        }
        let heading_y = hit.top + AGENT_HEADING_CENTER;
        self.agent_icon(canvas, &row.agent, hit.left + 31.0, heading_y, 36.0, None);
        let x = hit.left + AGENT_BODY_LEFT;
        let right = hit.right - AGENT_BODY_RIGHT;
        self.rich_heading(canvas, &row.heading(), &row.status, &row.elapsed, agent_tone(row), x, right, heading_y);
        let viewport = Rect::new(x, hit.top + AGENT_BODY_TOP, right, hit.bottom - AGENT_BODY_BOTTOM);
        let pinned_files = !layout.expanded && layout.chips_height > 0.0
            && layout.content_height > viewport.height();
        let body = if pinned_files {
            Rect::new(viewport.left, viewport.top, viewport.right, viewport.bottom - layout.chips_height - 6.0)
        } else { viewport };
        let content_height = if pinned_files { layout.files_top } else { layout.content_height };
        self.notice_list(canvas, body, content_height, interactive, |view, visible| {
            let fonts = &view.assets.fonts;
            let y = visible.top - view.notice_scroll;
            if let Some(headline) = row.error.as_ref() {
                if y + layout.headline_height > visible.top {
                    fonts.draw_text(canvas, headline, x, y, layout.width, &agent_error_spec());
                }
                let steps = &row.context.steps;
                if !steps.is_empty() {
                    let line_y = y + layout.footer_top;
                    hairline(canvas, Rect::new(x, line_y, right + 14.0, line_y + 1.0), 0.0, theme::divider());
                    for (i, (label, ok)) in steps.iter().skip(steps.len().saturating_sub(3)).enumerate() {
                        let cy = line_y + 8.0 + (i as f32 + 0.5) * 19.0;
                        let ink = if *ok { colors::with_alpha(theme::accent(AccentRole::Green), 0.7) } else { theme::accent(AccentRole::Red) };
                        circle(canvas, x + 2.5, cy, 5.0, ink);
                        fonts.draw_text_centered_y(canvas, label, x + 12.0, cy, layout.width - 12.0,
                            &design_ctx.text(TextScale::Caption, TextInk::Color(if *ok { theme::text(TextRole::Secondary) } else { theme::text(TextRole::Primary) })));
                    }
                }
            }
            layout.body.paint(canvas, x, y + layout.reply_top);
            if !pinned_files {
                view.render_agent_files(canvas, &layout.chips, visible, y + layout.files_top, &toggle, interactive);
                if layout.usage_beside_files {
                    view.assets.fonts.draw_text_centered_y(canvas, layout.usage_label.as_deref().unwrap_or_default(),
                        x, y + layout.files_top + layout.chips_height - 11.0, layout.width, &receipt_usage_spec());
                }
            }
        });
        if pinned_files {
            self.render_agent_files(canvas, &layout.chips, viewport, viewport.bottom - layout.chips_height, &toggle, interactive);
        }
        if let Some(label) = &layout.usage_label {
            // The existing bottom inset fits a caption when the chip row is full (or absent).
            let center = if !layout.usage_beside_files { Some(rect.bottom - 11.0) }
                else if pinned_files { Some(viewport.bottom - 11.0) } else { None };
            if let Some(center) = center {
                self.assets.fonts.draw_text_centered_y(canvas, label, x, center, layout.width, &receipt_usage_spec());
            }
        }
    }

    fn render_agent_files(&mut self, canvas: &Canvas, chips: &[AgentFileChip], visible: Rect,
        y: f32, toggle: &ClickTarget, interactive: bool)
    {
        let over_toggle = self.hovered.as_ref() == Some(toggle);
        for chip in chips {
            let area = chip.rect.with_offset((visible.left, y));
            if !area.intersects(visible) { continue; }
            if chip.toggle && over_toggle { theme::draw_surface(canvas, area, 7.0, SurfaceRole::HoverSurface); }
            let pad = if chip.toggle { 7.0 } else { 0.0 };
            self.assets.fonts.draw_text_centered_y(canvas, &chip.label, area.left + pad,
                area.center_y(), area.width() - pad * 2.0, &agent_file_chip_spec(chip.toggle));
            if chip.toggle { self.register_visible_row(area, visible, 7.0, toggle.clone(), interactive); }
        }
    }

    fn rich_heading(&self, canvas: &Canvas, title: &str, state: &str, time: &str, tone: Color, x: f32, right: f32, y: f32) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let title_spec = design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary));
        let state_spec = design_ctx.text(TextScale::Caption, TextInk::Color(tone));
        let time_spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right);
        let state_w = fonts.measure_width(state, &state_spec).ceil();
        let time_w = fonts.measure_width(time, &time_spec).ceil();
        let title_w = fonts.measure_width(title, &title_spec).ceil().min((right - x - state_w - time_w - 16.0).max(1.0));
        fonts.draw_text_centered_y(canvas, title, x, y, title_w + 1.0, &title_spec);
        fonts.draw_text_centered_y(canvas, state, x + title_w + 7.0, y + 0.5, state_w + 1.0, &state_spec);
        fonts.draw_text_centered_y(canvas, time, right - time_w - 1.0, y, time_w + 1.0, &time_spec);
    }

    fn rich_row(&self, canvas: &Canvas, row: Rect, item: &ActivityItem, title: &str, state: &str, time: &str,
        body: &str, action: &ClickTarget, radius: f32) {
        let design_ctx = StyleContext::current();
        let hovered = self.hovered.as_ref() == Some(action);
        if hovered { theme::draw_surface(canvas, row, radius, SurfaceRole::HoverSurface); }
        self.draw_notification_icon(canvas, &item.id, item.kind, &item.payload, "", row.left + 31.0, row.top + 30.0, 36.0, item.accent);
        let x = row.left + 62.0;
        let right = row.right - 34.0;
        self.rich_heading(canvas, title, state, time, if item.kind == ActivityKind::MailNotice { theme::accent(AccentRole::Blue) } else { theme::accent(AccentRole::Green) }, x, right, row.top + 22.0);
        self.assets.fonts.draw_text(canvas, body, x, row.top + 34.0, right - x,
            &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).max_lines(2));
        if hovered { draw_icon_chevron_right(canvas, row.right - 16.0, row.top + 22.0, 10.0, theme::text(TextRole::Secondary)); }
    }

    fn mail_height(&self, rows: &[crate::mail_store::MailEntry]) -> f32 {
        rows.iter().map(|m| MAIL_ROW + if self.detailed_notifications && m.otp.is_some() { OTP_ROW } else { 0.0 }).sum::<f32>().max(MAIL_ROW)
    }

    fn render_mail_card(&mut self, canvas: &Canvas, rect: Rect, item: &ActivityItem, rows: &[crate::mail_store::MailEntry], interactive: bool) {
        let design_ctx = StyleContext::current();
        let inside = rect.with_inset((MAIL_INSET, MAIL_INSET));
        if let [mail] = rows {
            if interactive {
                self.register_btn(rect, NOTICE_RADIUS, ClickTarget::OpenNoticeMail(mail.account_id.clone(), mail.uid));
            }
        }
        self.notice_list(canvas, inside, self.mail_height(rows), interactive, |view, visible| {
            let mut y = inside.top - view.notice_scroll;
            for mail in rows {
                let row = Rect::from_xywh(inside.left, y, inside.width(), MAIL_ROW);
                let detailed = view.detailed_notifications;
                let action = ClickTarget::OpenNoticeMail(mail.account_id.clone(), mail.uid);
                let mut mail_hit = row;
                if mail_hit.intersect(visible) {
                    if let Some(read) = view.viewed_notice.as_mut().filter(|_| interactive && visible.contains(row.center())) {
                        if !read.letters.iter().any(|old| old.same_letter(mail)) { read.letters.push(mail.clone()); }
                    }
                    if interactive { view.register_context_row(mail_hit, action.clone()); }
                    let title = if detailed && !mail.from_name.trim().is_empty() { mail.from_name.as_str() } else { "新邮件" };
                    let subject = if !detailed { "有新内容待查看" } else if mail.subject.trim().is_empty() { "无主题" } else { &mail.subject };
                    let radius = notice_row_radius(row, MAIL_INSET);
                    view.rich_row(canvas, row, item, title, "邮件", &time_label(mail.date_ms), subject, &action, radius);
                    view.register_visible_row(row, visible, radius, action.clone(), interactive);
                }
                y = row.bottom;
                if let Some(code) = mail.otp.as_ref().filter(|_| detailed) {
                    let otp = Rect::from_xywh(inside.left, y, inside.width(), OTP_ROW);
                    let copy = ClickTarget::MailCopyOtp(code.clone());
                    let hover = view.hovered.as_ref() == Some(&copy);
                    let mut otp_hit = otp;
                    if otp_hit.intersect(visible) {
                        if interactive { view.register_context_row(otp_hit, action.clone()); }
                        if hover { theme::draw_surface(canvas, otp, 18.0, SurfaceRole::HoverSurface); }
                        if !hover && view.hovered.as_ref() != Some(&action) { hairline(canvas, otp, 62.0, theme::separator(22)); }
                        let fonts = &view.assets.fonts;
                        let mut spec = design_ctx.text(TextScale::ProminentReading, TextInk::Role(TextRole::Primary));
                        spec.letter_spacing = 2.8;
                        fonts.draw_text_centered_y(canvas, code, otp.left + 62.0, otp.center_y(), otp.width() - 165.0, &spec);
                        let copied = view.notice_otp_copied.as_deref() == Some(code.as_str());
                        fonts.draw_text_centered_y(canvas, if copied { "已复制 ✓" } else { "复制" },
                            otp.right - 91.0, otp.center_y(), 78.0,
                            &design_ctx.text(TextScale::Caption, TextInk::Color(if copied { theme::accent(AccentRole::Green) } else { theme::text(TextRole::Secondary) })).align(TextAlign::Right));
                        view.register_visible_row(otp, visible, 18.0, copy, interactive);
                    }
                    y += OTP_ROW;
                }
            }
        });
    }

    fn draw_quota_row(&self, canvas: &Canvas, row: Rect, quota: &QuotaNotice,
        accent: Color, detailed: bool, preview: bool)
    {
        let ctx = StyleContext::current();
        let fonts = &self.assets.fonts;
        let (role, status) = quota_tone_and_status(quota, accent);
        let cy = row.center_y();
        let x = row.left + if preview { 57.0 } else { 60.0 };
        let right = row.right - if preview { 20.0 } else { 17.0 };
        self.draw_quota_logo(canvas, &quota.agent_id, row.left + 30.0, cy, if preview { 28.0 } else { 32.0 });

        // Reserve the full-height reading first. A small unit shares the number's baseline.
        let value = quota.remaining.map_or_else(|| "—".into(), crate::quota_data::remaining_number);
        let ink = if quota.remaining.is_some() { TextInk::Accent(role) } else { TextInk::Role(TextRole::Secondary) };
        let number = ctx.text(TextScale::DisplayReading, ink);
        let unit = ctx.text(TextScale::Reading, ink);
        let unit_w = if quota.remaining.is_some() { fonts.measure_width("%", &unit).ceil() + 1.0 } else { 0.0 };
        let number_w = fonts.measure_width(&value, &number).ceil() + 1.0;
        let number_x = right - unit_w - number_w;
        fonts.draw_text_centered_y(canvas, &value, number_x, cy, number_w, &number);
        if unit_w > 0.0 {
            fonts.draw_text_centered_y(canvas, "%", right - unit_w, cy + (number.size - unit.size) * 0.30, unit_w, &unit);
        }
        let end = number_x.min(right - 54.0) - 16.0;
        let width = (end - x).max(1.0);
        let heading = ctx.text(if preview { TextScale::Heading } else { TextScale::Title }, TextInk::Role(TextRole::Primary));
        let caption = ctx.text(if preview { TextScale::Body } else { TextScale::Caption }, TextInk::Role(TextRole::Secondary));
        let period = match quota.window_label.trim() {
            _ if !detailed => "额度",
            "每周" => "周额度",
            "每日" => "日额度",
            "每月" => "月额度",
            "5 小时" => "5 小时额度",
            "" => "额度",
            label => label,
        };
        // Keep the compact label still during countdown updates. Details belong in the open card.
        if preview {
            let label = if quota.is_reset { "额度已重置" }
                else if quota.remaining == Some(0.0) { "额度已用尽" }
                else { period };
            let name_w = (fonts.measure_width(&quota.agent_name, &heading).ceil() + 1.0).min(width);
            fonts.draw_text_centered_y(canvas, &quota.agent_name, x, cy, name_w, &heading);
            if width - name_w >= 36.0 {
                fonts.draw_text_centered_y(canvas, label, x + name_w + 8.0, cy, width - name_w - 8.0, &caption);
            }
            return;
        }
        let reset = quota.reset_text.trim();
        let note = if detailed && !quota.is_reset && !reset.is_empty() && reset != "等待读取最新额度" {
            format!("{period} · {reset}")
        } else if period.ends_with("额度") {
            format!("{}{}", period.trim_end_matches("额度"), status)
        } else {
            format!("{period} · {status}")
        };
        fonts.draw_text_centered_y(canvas, &quota.agent_name, x, cy - 9.0, width, &heading);
        fonts.draw_text_centered_y(canvas, &note, x, cy + 10.0, width, &caption);
    }

    fn render_quota_card(&mut self, canvas: &Canvas, rect: Rect, item: &ActivityItem, quota: &QuotaNotice, interactive: bool) {
        if interactive && !item.unavailable { self.record_viewed_quota(item); }
        let action = ClickTarget::JumpQuotaApp(item.id.clone(), item.epoch);
        let row = rect.with_inset((NOTICE_INSET, NOTICE_INSET));
        let radius = notice_row_radius(row, NOTICE_INSET);
        if self.hovered.as_ref() == Some(&action) {
            theme::draw_surface(canvas, row, radius, SurfaceRole::HoverSurface);
        }
        self.draw_quota_row(canvas, row, quota, item.accent, self.detailed_notifications, false);
        self.register_visible_row(rect, rect, NOTICE_RADIUS, action, interactive);
    }

    fn render_resource_row(&mut self, canvas: &Canvas, rect: Rect, item: &ActivityItem, interactive: bool) {
        let design_ctx = StyleContext::current();
        let row = rect.with_inset((16.0, 13.0));
        let network = item.kind == ActivityKind::Network;
        let title = if network { &item.summary } else { &item.title };
        let note = if item.unavailable { "数据暂不可用" }
            else if network && item.details.is_empty() { "等待网络重新连接" }
            else if network && !self.detailed_notifications { &item.title }
            else if item.details.is_empty() { &item.summary } else { &item.details };
        let ack = matches!(item.kind, ActivityKind::Network | ActivityKind::DiskLowSpace);
        self.draw_notification_icon(canvas, &item.id, item.kind, &item.payload, &item.summary, row.left + 18.0, row.center_y(), 36.0, item.accent);
        let x = row.left + 49.0;
        let w = row.right - x - if ack { 83.0 } else { 0.0 };
        self.assets.fonts.draw_text_centered_y(canvas, title, x, row.center_y() - 9.0, w, &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));
        self.assets.fonts.draw_text_centered_y(canvas, note, x, row.center_y() + 10.0, w, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
        if ack {
            let button = Rect::from_xywh(row.right - 70.0, row.center_y() - 15.0, 70.0, 30.0);
            self.ack_button(canvas, button, ClickTarget::AckNotice(item.id.clone(), item.epoch), interactive);
        }
    }

    fn ack_button(&mut self, canvas: &Canvas, rect: Rect, action: ClickTarget, interactive: bool) {
        let design_ctx = StyleContext::current();
        let hover = self.hovered.as_ref() == Some(&action);
        let assets = self.assets.clone();
        self.liquid.button_with(
            canvas,
            action.clone(),
            rect,
            15.0,
            ButtonStyle::themed(ButtonRole::Glass),
            hover,
            interactive,
            |c, r| {
                assets.fonts.draw_text_centered_y(
                    c,
                    "知道了",
                    r.left,
                    r.center_y(),
                    r.width(),
                    &design_ctx.text(TextScale::Label, TextInk::Role(if hover { TextRole::Primary } else { TextRole::Secondary }))
                        .align(TextAlign::Center),
                );
            },
        );
        if interactive { self.register_btn(rect, 15.0, action); }
    }

    pub(super) fn render_warning_zone(&mut self, canvas: &Canvas, y: f32, engine: &ActivityEngine, ids: &[String], material: crate::config::ShellMaterial) {
        let design_ctx = StyleContext::current();
        let width = 400.0;
        let count = ids.len().min(2);
        let row_h = 62.0;
        let height = 16.0 + count as f32 * row_h;
        let rect = Rect::from_xywh(CENTER_X - width * 0.5, y, width, height);
        let shell = outline(rect, 26.0);
        draw_panel_outline(canvas, &shell, Some((rect, 26.0)), 1.0, 0.0, material);
        let mut stroke = Paint::default();
        stroke.set_anti_alias(true).set_color(colors::with_alpha(theme::accent(AccentRole::Red), 0.26))
            .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(0.5);
        canvas.draw_path(&shell, &stroke);
        self.register_shell(&shell, None);
        let hover = ids.iter().position(|id| match &self.hovered {
            Some(ClickTarget::WarningRow(row) | ClickTarget::AckWarning(row)) => row == id,
            _ => false,
        });
        for (i, id) in ids.iter().take(count).enumerate() {
            let Some(item) = engine.get(id) else { continue; };
            let row = Rect::from_xywh(rect.left + 8.0, rect.top + 8.0 + i as f32 * row_h, width - 16.0, row_h);
            self.paint_attention_pulse(canvas, id, &outline(row, 18.0));
            if Some(i) == hover { draw_surface(canvas, row, 18.0, colors::with_alpha(theme::accent(AccentRole::Red), 0.08), 0.0); }
            if i > 0 && hover != Some(i) && hover != Some(i - 1) { hairline(canvas, row, 60.0, colors::with_alpha(theme::accent(AccentRole::Red), 0.14)); }
            self.draw_notification_icon(canvas, &item.id, item.kind, &item.payload, &item.summary, row.left + 30.0, row.center_y(), 36.0, theme::accent(AccentRole::Red));
            let fonts = &self.assets.fonts;
            let x = row.left + 60.0;
            let width = row.width() - 144.0;
            fonts.draw_text(canvas, &item.title, x, row.top + 5.0, width, &design_ctx.text(TextScale::Heading, TextInk::Accent(AccentRole::Red)));
            fonts.draw_text(canvas, &item.summary, x, row.top + 23.0, width, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)));
            let detail = if item.unavailable { "数据暂不可用，保留上次警告" } else { item.details.as_str() };
            fonts.draw_text(canvas, detail, x, row.top + 42.0, width, &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            self.register_btn(row, 18.0, ClickTarget::WarningRow(id.clone()));
            let ack = Rect::from_xywh(row.right - 76.0, row.center_y() - 15.0, 65.0, 30.0);
            self.ack_button(canvas, ack, ClickTarget::AckWarning(id.clone()), true);
        }
    }

    pub(super) fn notice_list(&mut self, canvas: &Canvas, visible: Rect, total: f32, interactive: bool, draw: impl FnOnce(&mut Self, Rect)) {
        self.notice_scroll_max = (total - visible.height()).max(0.0);
        self.notice_scroll = self.notice_scroll.clamp(0.0, self.notice_scroll_max);
        canvas.save();
        canvas.clip_rect(visible, ClipOp::Intersect, true);
        let optics = crate::graphics::liquidglass::clip_rect(canvas, visible, ClipOp::Intersect, true);
        draw(self, visible);
        drop(optics);
        canvas.restore();
        self.scrollbars.draw(canvas, super::ScrollArea::Notice, visible, total, self.notice_scroll, interactive);
    }

    pub(super) fn register_visible_row(&mut self, row: Rect, visible: Rect, radius: f32, action: ClickTarget, interactive: bool) {
        if interactive { self.register_btn_in(row, radius, action, visible); }
    }
}

struct AgentFileChip {
    label: String,
    rect: Rect,
    toggle: bool,
}

fn agent_file_chip_spec(toggle: bool) -> TextSpec {
    let design_ctx = StyleContext::current();
    if toggle { design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)) }
    else { design_ctx.text(TextScale::Code, TextInk::Role(TextRole::Secondary)) }
}

fn agent_file_label(file: &str) -> &str {
    if file.starts_with(['/', '\\']) || file.starts_with("file:") || file.as_bytes().get(1) == Some(&b':') {
        file.rsplit(['/', '\\']).next().unwrap_or(file)
    } else {
        file
    }
}

fn agent_file_chips(fonts: &crate::assets::fonts::FontSystem, files: &[String], expanded: bool, width: f32)
    -> (Vec<AgentFileChip>, f32)
{
    if files.is_empty() || width < 15.0 { return (Vec::new(), 0.0); }
    let overflow = files.len().saturating_sub(3);
    let count = if expanded { crate::agent_hub::RESULT_FILE_LIMIT } else { 3 };
    let action = if expanded { "收起".into() } else { format!("+{overflow}") };
    let labels = files.iter().take(count).map(|file| (agent_file_label(file).to_owned(), false))
        .chain((overflow > 0).then_some((action, true)));
    let mut left = 0.0;
    let mut top = 0.0;
    let mut chips = Vec::new();
    for (mut label, toggle) in labels {
        let spec = agent_file_chip_spec(toggle);
        if !toggle && fonts.measure_width(&label, &spec) + 16.0 > width {
            // Keep the filename and as much of its parent path as the card can show.
            let mut shortened = None;
            for (index, _) in label.match_indices('/') {
                let suffix = format!("…/{}", &label[index + 1..]);
                let fits = fonts.measure_width(&suffix, &spec) + 16.0 <= width;
                shortened = Some(suffix);
                if fits { break; }
            }
            if let Some(shortened) = shortened { label = shortened; }
        }
        let w = (fonts.measure_width(&label, &spec).ceil() + 16.0).min(width);
        if left > 0.0 && left + w > width {
            left = 0.0;
            top += 28.0;
        }
        chips.push(AgentFileChip { label, rect: Rect::from_xywh(left, top, w, 22.0), toggle });
        left += w + 6.0;
    }
    (chips, top + 22.0)
}

fn quota_tone_and_status(quota: &QuotaNotice, accent: Color) -> (AccentRole, &'static str) {
    if quota.is_reset {
        (AccentRole::Green, "额度已重置")
    } else if quota.remaining.is_some_and(|r| r <= 0.0) {
        (AccentRole::Red, "额度已用尽")
    } else if crate::activity_engine::signals_error(accent) {
        (AccentRole::Red, "额度即将用尽")
    } else {
        (AccentRole::Orange, "额度过低")
    }
}

fn agent_tone(row: &AgentReceipt) -> Color {
    match row.status.as_str() {
        "待批准" => theme::accent(AccentRole::Orange),
        "待审查" => theme::accent(AccentRole::Blue),
        _ if crate::activity_engine::signals_error(row.accent) => theme::accent(AccentRole::Red),
        _ => theme::accent(AccentRole::Green),
    }
}

fn todo_notice_priority(rows: &[TodoDueEntry]) -> TodoPriority {
    rows.iter().map(|row| row.priority).max().unwrap_or_default()
}

pub(super) fn group_separator_visible(index: usize, hover: Option<usize>) -> bool {
    index > 0 && hover != Some(index) && hover != Some(index - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{compact_direction, FocusDirection};

    #[test]
    fn notice_corners_follow_insets_and_fit_collapsing_rows() {
        let row = Rect::from_wh(408.0, MESSAGE_ROW);
        assert_eq!(notice_row_radius(row, NOTICE_INSET), 24.0);
        assert_eq!(notice_row_radius(row, MAIL_INSET), 22.0);
        assert_eq!(notice_row_radius(Rect::from_wh(408.0, 15.0), NOTICE_INSET), 7.5);
        assert_eq!(notice_row_radius(Rect::from_wh(28.0, 60.0), NOTICE_INSET), 14.0);
        assert_eq!(notice_row_radius(row, 40.0), 0.0);
    }

    #[test]
    fn scrolling_clips_the_painted_row_without_rounding_the_cut_edge() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let action = ClickTarget::OpenQqConversation("sample".into());
        for scale in [1., 1.25, 1.5, 2.] {
            let row = Rect::from_xywh(0., 0., 160. * scale, 60. * scale);
            let visible = Rect::from_xywh(0., 30. * scale, row.width(), row.height());
            view.overview_clip = Some(Rect::from_xywh(0., 0., 140. * scale, row.height()));
            view.buttons.clear();
            view.register_visible_row(row, visible, 24. * scale, action.clone(), true);
            let hit = &view.buttons.last().unwrap().hit;
            assert!(hit.contains(1. * scale, 31. * scale), "cut edge lost at {scale}");
            assert!(!hit.contains(80. * scale, 29. * scale), "above scroll clip");
            assert!(!hit.contains(150. * scale, 35. * scale), "outside parent clip");
            assert!(!hit.contains(2. * scale, 58. * scale), "original transparent corner");
        }
    }

    #[test]
    fn full_receipts_size_success_and_error_from_the_same_content_used_to_draw() {
        let assets = crate::assets::AssetLibrary::load();
        let mut row = AgentReceipt {
            id: "receipt".into(), epoch: 123, agent: "codex".into(), name: "Codex".into(),
            project: "群岛".into(), status: "已完成".into(), elapsed: "00:23".into(),
            summary: "先改 **排版**，再用 `cargo test` 验证。\n\n第二段。".into(), error: None,
            accent: colors::GREEN, context: Default::default(), usage: None,
        };
        assert_eq!(row.heading(), "Codex · 群岛");
        row.context.files = vec!["src/main.rs".into(), "D:/outside/example.rs".into()];
        let success = AgentCardLayout::new(&assets.fonts, &row, 280.0, false);
        assert_eq!(success.chips.len(), 2);
        assert!(success.footer_top > success.body.height);
        row.error = Some("连接失败".into());
        row.context.steps = [("检查连接".into(), true), ("重试".into(), false)].to_vec();
        let error = AgentCardLayout::new(&assets.fonts, &row, 280.0, false);
        assert!(error.reply_top > error.headline_height);
        assert_eq!(error.files_top - error.footer_top, 8.0 + 2.0 * 19.0 + 6.0);
        assert_eq!(error.chips.len(), 2);
        row.summary = "长段落可以继续滚动。\n\n".repeat(30);
        let long = AgentCardLayout::new(&assets.fonts, &row, 280.0, false);
        assert_eq!(long.height(), MAX_LIST_HEIGHT);
        assert!(long.content_height > long.height());
    }

    #[test]
    fn receipt_usage_keeps_the_card_height_and_file_toggle() {
        let assets = crate::assets::AssetLibrary::load();
        let files = ["notice.rs", "settings.rs", "preview.rs", "primitives.rs"].map(str::to_owned).to_vec();
        let mut row = AgentReceipt {
            id: "fixture".into(), epoch: 1, agent: "codex".into(), name: "Codex".into(),
            project: String::new(), status: "已完成".into(), elapsed: "01:42".into(),
            summary: "已更新通知。".into(), error: None, accent: colors::GREEN,
            context: crate::agent_hub::ResultContext { files, steps: Vec::new() }, usage: None,
        };
        for width in [302.0, 180.0] {
            for expanded in [false, true] {
                row.usage = None;
                let before = AgentCardLayout::new(&assets.fonts, &row, width, expanded);
                row.usage = Some(crate::token_usage::ReceiptUsage { tokens: 18_432, usd: Some(0.084) });
                let after = AgentCardLayout::new(&assets.fonts, &row, width, expanded);
                assert_eq!(before.height(), after.height());
                assert_eq!(before.chips.last().unwrap().rect, after.chips.last().unwrap().rect);
                assert_eq!(after.usage_label.as_deref(), Some("本次 18,432 Token · 约 $0.084"));
                if width == 302.0 && !expanded { assert!(after.usage_beside_files); }
            }
        }
    }

    #[test]
    fn group_hairlines_disappear_on_both_edges_of_the_hovered_row() {
        assert!(!group_separator_visible(0, None));
        assert!(group_separator_visible(1, None));
        assert!(!group_separator_visible(2, Some(2)));
        assert!(!group_separator_visible(3, Some(2)));
        assert!(group_separator_visible(4, Some(2)));
    }

    #[test]
    fn completion_file_labels_do_not_expose_absolute_directories() {
        assert_eq!(agent_file_label("D:/work/notes.rs"), "notes.rs");
        assert_eq!(agent_file_label(r"\\server\docs\preview.rs"), "preview.rs");
        assert_eq!(agent_file_label("/tmp/details.rs"), "details.rs");
        assert_eq!(agent_file_label("src/island_view/notifications.rs"), "src/island_view/notifications.rs");
    }

    fn activity(kind: ActivityKind) -> CompactNotice {
        CompactNotice::Activity(MainBanner {
            id: format!("{kind:?}"), epoch: 1, kind, title: String::new(),
            summary: String::new(), details: String::new(), accent: Color::WHITE,
            progress: None, payload: NoticePayload::None, remaining_s: 3.0, will_split_to_side: false,
        })
    }

    fn event_fixture(kind: ActivityKind, summary: &str, progress: Option<f32>) -> ActivityItem {
        let charging = kind == ActivityKind::DeviceCharging;
        let mut item = crate::activity_sources::new_notice(&mut ActivityEngine::new(), "test-device", kind, Priority::P2,
            if kind == ActivityKind::DeviceBrief { Presentation::Brief } else { Presentation::Ongoing },
            if charging { "Wireless Mouse" } else { "AKG N9" }.into(), summary.into(), String::new(),
            if kind == ActivityKind::DeviceLow { colors::RED } else { colors::APPLE_GREEN }, progress, 2.4);
        item.payload = NoticePayload::Device { kind: if charging { "mouse" } else { "headphones" }.into(), transport: "蓝牙".into() };
        item
    }

    #[test]
    fn device_details_preserve_connection_events_and_clear_stale_battery() {
        for (summary, expected, battery) in [("已连接 · 18%", "已连接", Some(0.18)), ("已断开", "已断开", None),
            ("已停止充电", "已停止充电", Some(0.18))] {
            let item = event_fixture(ActivityKind::DeviceBrief, summary, Some(0.18));
            let (reading, status) = device_detail_reading(&item);
            assert_eq!((reading.value, status), (battery, expected));
        }
        let mut low = event_fixture(ActivityKind::DeviceLow, "18%", Some(0.18));
        assert_eq!(device_detail_reading(&low).1, "电量过低");
        low.progress = Some(0.03);
        assert_eq!(device_detail_reading(&low).1, "电量严重不足");
        low.unavailable = true;
        let (reading, status) = device_detail_reading(&low);
        assert_eq!((reading.value, status), (None, "状态待更新"));
    }

    #[test]
    fn message_banners_share_the_qq_shell_and_keep_icons_unframed() {
        use crate::graphics::surface::with_material;
        let view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        for width in [264.0, 415.0] {
            let qq = IslandView::banner_pose(Some(&activity(ActivityKind::QqNotice)), width);
            for kind in [ActivityKind::WeChatAttention, ActivityKind::QuotaLow, ActivityKind::QuotaReset,
                ActivityKind::MailNotice, ActivityKind::AgentResult, ActivityKind::AgentGroup,
                ActivityKind::Download, ActivityKind::Network, ActivityKind::DiskLowSpace] {
                let pose = IslandView::banner_pose(Some(&activity(kind)), width);
                assert_eq!((pose.w, pose.h, pose.r), (qq.w, qq.h, qq.r), "{kind:?}");
            }
        }
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                for wechat in [false, true] {
                    let mut surface = skia_safe::surfaces::raster_n32_premul((48, 48)).unwrap();
                    surface.canvas().clear(Color::TRANSPARENT);
                    view.draw_message_avatar(surface.canvas(), 24., 24., wechat, None);
                    let pixels = surface.peek_pixels().unwrap();
                    for point in [(7, 24), (40, 24), (34, 14)] {
                        assert_eq!(pixels.get_color(point).a(), 0, "{material:?} icon well at {point:?}");
                    }
                }
            });
        }
    }

    #[test]
    fn preview_notification_artwork_across_materials() {
        let Some(path) = std::env::var_os("CIALLO_NOTICE_ICON_PREVIEW") else { return };
        use crate::graphics::surface::{draw_rounded_panel_shell, with_material};
        let view = IslandView::new(crate::assets::AssetLibrary::load(), 264.);
        let mut image = skia_safe::surfaces::raster_n32_premul((1296, 654)).unwrap();
        let canvas = image.canvas();
        canvas.clear(Color::from_rgb(98, 115, 142)).scale((3., 3.));
        for (index, (material, name)) in [(ShellMaterial::Plain, "纯黑"),
            (ShellMaterial::DarkGlass, "深色玻璃"), (ShellMaterial::LiquidGlass, "液态玻璃")].into_iter().enumerate() {
            with_material(material, || {
                let y = 43. + 66. * index as f32;
                let rect = Rect::from_xywh(12., y - 28., 408., 56.);
                draw_rounded_panel_shell(canvas, rect, 28., 0.7, 0.085, material);
                let spec = StyleContext::current().text(TextScale::Label, TextInk::Role(TextRole::Primary));
                view.assets.fonts.draw_text_centered_y(canvas, name, 34., y, 76., &spec);
                for (x, kind) in [(126., ActivityKind::QqNotice), (190., ActivityKind::MailNotice),
                    (254., ActivityKind::WeChatAttention)] {
                    view.draw_notification_icon(canvas, "", kind, &NoticePayload::None,
                        "", x, y, 34., theme::accent(AccentRole::Blue));
                }
                view.assets.icons.draw_agent(canvas, "zcode", 318., y, 26., crate::quota_data::agent_style("zcode").1);
                draw_device_badge(canvas, 379., y, 38., "headphones",
                    BatteryReading { value: Some(0.68), charging: true }, false);
            });
        }
        let png = image.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
        std::fs::write(path, png.as_bytes()).unwrap();
    }

    #[test]
    fn notification_icons_have_transparent_negative_space() {
        use crate::graphics::surface::with_material;
        let view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                for (kind, point) in [
                    (ActivityKind::QqNotice, (13, 13)),
                    (ActivityKind::MailNotice, (24, 30)),
                    (ActivityKind::WeChatAttention, (16, 19)),
                ] {
                    let mut surface = skia_safe::surfaces::raster_n32_premul((96, 96)).unwrap();
                    surface.canvas().clear(Color::TRANSPARENT).scale((2.0, 2.0));
                    view.draw_notification_icon(surface.canvas(), "", kind, &NoticePayload::None,
                        "", 24., 24., 36., theme::accent(AccentRole::Blue));
                    let pixels = surface.peek_pixels().unwrap();
                    assert_eq!(pixels.get_color((point.0 * 2, point.1 * 2)).a(), 0, "{material:?} {kind:?}");
                    assert!((0..96).any(|x| pixels.get_color((x, 48)).a() > 100), "{kind:?}");
                }
            });
        }
    }

    #[test]
    fn grouped_context_jump_targets_the_clicked_epoch_before_opening_detail() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut item = event_fixture(ActivityKind::AgentGroup, "", None);
        let row = |id: &str, epoch| AgentReceipt {
            id: id.into(), epoch, agent: "codex".into(), name: "Codex".into(),
            project: "Ciallo".into(), status: "已完成".into(), elapsed: "00:23".into(),
            summary: String::new(), error: None, accent: colors::GREEN, context: Default::default(), usage: None,
        };
        item.payload = NoticePayload::Agents(vec![row("a", 1), row("b", 2)]);
        assert!(view.receipt_target(&item, "b", 2));
        assert!(!view.receipt_target(&item, "b", 1));
        assert!(!view.receipt_target(&item, "missing", 2));
        view.notice_agent = Some(("a".into(), 1));
        assert!(!view.receipt_target(&item, "b", 2));
        assert!(view.receipt_target(&item, "a", 1));
    }

    #[test]
    fn private_agent_notices_hide_projects_and_reply_text() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        view.detailed_notifications = false;
        let mut surface = skia_safe::surfaces::raster_n32_premul((424, 140)).unwrap();
        let mut render = |project: &str, summary: &str| {
            let receipt = AgentReceipt {
                id: "1".into(), epoch: 123, agent: "codex".into(), name: "Codex".into(),
                project: project.into(), status: "已完成".into(), elapsed: "00:23".into(),
                summary: summary.into(), error: None, accent: colors::GREEN, context: Default::default(), usage: None,
            };
            let CompactNotice::Activity(mut banner) = activity(ActivityKind::AgentResult) else { unreachable!() };
            banner.title = receipt.heading();
            banner.payload = NoticePayload::Agents(vec![receipt.clone()]);
            surface.canvas().clear(Color::TRANSPARENT);
            view.render_notification_banner(surface.canvas(), Rect::from_xywh(0., 0., 348., 58.), &banner, false);
            view.render_agent_group(surface.canvas(), Rect::from_xywh(0., 60., 424., 16. + AGENT_ROW), &[receipt], false);
            surface.peek_pixels().unwrap().bytes().unwrap().to_vec()
        };
        let a = render("Project A", "first reply");
        let b = render("Other project", "second reply");
        assert!(a.iter().any(|byte| *byte != 0));
        assert!(a == b, "private preview or grouped row leaked project or reply");
    }

    #[test]
    fn notification_glyphs_and_file_labels_have_no_static_backplates() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((200, 90)).unwrap();
        let visible = Rect::from_xywh(0., 0., 200., 90.);
        let toggle = ClickTarget::ToggleAgentResultFiles("id".into(), 1);
        let (files, _) = agent_file_chips(&view.assets.fonts, &["main.rs".into()], false, 180.0);
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            crate::graphics::surface::with_material(material, || {
                surface.canvas().clear(Color::TRANSPARENT);
                for (i, kind) in [ActivityKind::DiskLowSpace, ActivityKind::FocusTimer, ActivityKind::Network]
                    .into_iter().enumerate() {
                    let x = 25. + i as f32 * 50.;
                    view.draw_notification_icon(surface.canvas(), "test", kind, &NoticePayload::None, "", x, 25., 36., Color::WHITE);
                }
                view.render_agent_files(surface.canvas(), &files, visible, 56., &toggle, false);
                let pixels = surface.peek_pixels().unwrap();
                // Probe above the monospace glyphs, away from the file label's left edge.
                for point in [(8, 25), (58, 25), (108, 25), (6, 57)] {
                    assert_eq!(pixels.get_color(point).a(), 0, "{material:?} static frame at {point:?}");
                }
            });
        }
    }

    #[test]
    fn opening_the_inbox_retires_only_visible_letters_without_marking_them_read() {
        let (mut app, mut surface) = crate::island_view::transition_tests::test_host();
        let letter = |account: &str| crate::mail_store::MailEntry {
            uid: 1, account_id: account.into(), ..Default::default()
        };
        app.mail.entries = std::sync::Arc::new(vec![letter("visible"), letter("other")]);
        app.mail.arrivals = app.mail.entries.as_ref().clone();
        app.sources.sync_mail(&mut app.engine, &mut app.mail, &app.store.cfg);
        app.island.snap_mode(IslandMode::Workspace, 264.);
        app.island.overview_sub = OverviewSubView::MailInbox;
        app.island.render_overview_mail_inbox(surface.canvas(), Rect::from_wh(424., 106.), &app.mail, true);
        app.island.finish_viewed_notice(&mut app.engine, &mut app.sources, &app.hub);
        app.sources.sync_mail(&mut app.engine, &mut app.mail, &app.store.cfg);
        let NoticePayload::Mail(pending) = &app.engine.get("mail:unread").unwrap().payload else { panic!() };
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].account_id, "other");
        assert!(app.mail.entries.iter().all(|mail| !mail.seen));
    }

    #[test]
    fn reading_mail_consumes_only_visible_rows_and_preserves_later_arrivals_and_inbox_state() {
        use crate::mail_store::MailEntry;
        for (interactive, jump, expected) in [
            (false, false, vec![3, 2, 1]), (true, false, vec![3, 1]), (true, true, vec![3, 1]),
        ] {
            let (mut app, mut surface) = crate::island_view::transition_tests::test_host();
            let letter = |uid| MailEntry { uid, account_id: "sample".into(), date_ms: uid, ..Default::default() };
            app.mail.entries = std::sync::Arc::new(vec![letter(2), letter(1)]);
            app.mail.arrivals = app.mail.entries.as_ref().clone();
            app.sources.sync_mail(&mut app.engine, &mut app.mail, &app.store.cfg);
            let item = app.engine.get("mail:unread").unwrap().clone();
            app.island.drawer_detail = Some(DrawerSelection { item, viewed: false });
            app.island.snap_mode(IslandMode::Drawer, 264.);
            let rows = if jump { 2. } else { 1. };
            app.island.render_activity_card(surface.canvas(),
                Rect::from_wh(424., 2. * MAIL_INSET + rows * MAIL_ROW), interactive);
            if jump {
                app.island.notice_source_requested();
                assert!(app.island.finish_mail_notice(&mut app.engine, &mut app.sources, "sample", 2));
            }
            app.mail.entries = std::sync::Arc::new(vec![letter(3), letter(2), letter(1)]);
            app.mail.arrivals = vec![letter(3)];
            app.sources.sync_mail(&mut app.engine, &mut app.mail, &app.store.cfg);
            app.island.close_drawer_detail(264.);
            app.island.finish_viewed_notice(&mut app.engine, &mut app.sources, &app.hub);
            app.sources.sync_mail(&mut app.engine, &mut app.mail, &app.store.cfg);
            let NoticePayload::Mail(pending) = &app.engine.get("mail:unread").unwrap().payload else { panic!() };
            assert_eq!(pending.iter().map(|m| m.uid).collect::<Vec<_>>(), expected);
            assert!(app.mail.entries.iter().all(|mail| !mail.seen));
        }
    }

    #[test]
    fn mail_code_keeps_its_hit_target_and_respects_hidden_details() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((424, 160)).unwrap();
        let mail = crate::mail_store::MailEntry {
            account_id: "test".into(), uid: 42, from_name: "测试".into(), subject: "验证码".into(),
            otp: Some("840215".into()), ..Default::default()
        };
        let rows = [mail];
        let mut item = event_fixture(ActivityKind::MailNotice, "1 封", None);
        item.payload = NoticePayload::Mail(rows.to_vec());
        view.detailed_notifications = false;
        let hidden = view.notice_pose(Some(&item));
        assert_eq!(hidden.h, 20.0 + MAIL_ROW);
        view.detailed_notifications = true;
        let pose = view.notice_pose(Some(&item));
        assert_eq!(pose.h, hidden.h + OTP_ROW);
        view.render_mail_card(surface.canvas(), Rect::from_xywh(0., 0., pose.w, pose.h), &item, &rows, true);
        assert_eq!(view.hit_test_buttons(100., 42.), Some(ClickTarget::OpenNoticeMail("test".into(), 42)));
        assert_eq!(view.hit_test_buttons(2., 42.), Some(ClickTarget::OpenNoticeMail("test".into(), 42)));
        assert_eq!(view.hit_test_buttons(100., 10. + MAIL_ROW + 10.), Some(ClickTarget::MailCopyOtp("840215".into())));
    }

    #[test]
    fn quota_banner_is_one_line_with_a_stable_reading_and_no_meter() {
        use crate::{activity_engine::ActivityTone, config::ShellMaterial, graphics::surface::with_material};
        let view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((348, 58)).unwrap();
        let mut quota = QuotaNotice {
            agent_id: "codex".into(), agent_name: "Codex".into(), account_key: String::new(),
            account_label: "private@example.com".into(), window_label: "每周".into(),
            remaining: None, reset_text: "40 分钟后重置".into(), is_reset: false,
        };
        for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
            with_material(material, || {
                let mut sample = |remaining, reset: &str, preview, detailed| {
                    quota.remaining = remaining;
                    quota.reset_text = reset.into();
                    let canvas = surface.canvas();
                    canvas.clear(Color::TRANSPARENT);
                    view.draw_quota_row(canvas, Rect::from_xywh(0., 0., 348., 58.), &quota,
                        ActivityTone::Warning.marker(), detailed, preview);
                    let pixels = surface.peek_pixels().unwrap();
                    if preview {
                        let reading = (0..58).filter(|&y| (278..338).any(|x| pixels.get_color((x, y)).a() != 0));
                        if remaining.is_some() { assert!(reading.count() >= 14, "{material:?}: reading too small"); }
                        assert!((41..54).all(|y| (56..257).all(|x| pixels.get_color((x, y)).a() == 0)),
                            "{material:?}: compact quota must not add a second row or a progress bar");
                    }
                    pixels.bytes().unwrap().to_vec()
                };
                let soon = "即将重置";
                let later = "40 分钟后重置";
                assert!(sample(Some(0.18), soon, true, true) == sample(Some(0.18), later, true, true));
                assert!(sample(Some(0.18), soon, false, true) != sample(Some(0.18), later, false, true));
                assert!(sample(Some(0.18), soon, false, false) == sample(Some(0.18), later, false, false));
                assert!(sample(Some(0.003), soon, true, true) != sample(Some(0.0), soon, true, true));
                assert!(sample(None, soon, true, true) != sample(Some(1.0), soon, true, true));
            });
        }
    }

    #[test]
    fn quota_notification_states_and_actions() {
        use crate::{activity_engine::ActivityTone, config::ShellMaterial, graphics::surface::with_material};
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((1290, 1296)).unwrap();
        let canvas = surface.canvas();
        canvas.clear(Color::from_rgb(24, 24, 36));
        canvas.scale((1.5, 1.5));
        let material = ShellMaterial::LiquidGlass;
        with_material(material, || {
            let panel = |x, top, w, h, r| {
                let rect = Rect::from_xywh(x, top, w, h);
                crate::graphics::surface::draw_rounded_panel_shell(canvas, rect, r, 0.7, 0.085, material);
                rect
            };
            view.detailed_notifications = true;
            for (i, (kind, source, title, body)) in [
                (ActivityKind::QqNotice, "qq", "设计讨论组", "下午一起核对通知样式。"),
                (ActivityKind::WeChatAttention, "wechat", "微信", "有新消息待查看"),
            ].into_iter().enumerate() {
                let y = 13.0 + i as f32 * 142.0;
                let messages = vec![crate::messenger::preview_message("1", source, title, body, 1_800_000_000_000, None)];
                let CompactNotice::Activity(mut banner) = activity(kind) else { unreachable!() };
                banner.payload = NoticePayload::Messages(messages.clone());
                let mut item = event_fixture(kind, "1 条", None);
                item.payload = banner.payload.clone();
                view.render_notification_banner(canvas, panel(30., y, 348., 58., 29.), &banner, true);
                view.draw_side_content(canvas, &item, panel(125., y+70., 36., 36., 18.), 0., 1, None);
                view.draw_side_content(canvas, &item, panel(175., y+70., 92., 36., 18.), 1., 1, None);
                view.render_message_card(canvas, panel(412., y+16., 424., 16.0 + MESSAGE_ROW, 32.), &messages, false);
            }
            for (i, (id, pct, summary, tone, state)) in [
                ("claude", 18, "18%", ActivityTone::Warning, "额度过低"),
                ("codex", 4, "4%", ActivityTone::Error, "额度即将用尽"),
                ("agy", 0, "已用尽", ActivityTone::Error, "额度已用尽"),
                ("claude", 100, "已重置", ActivityTone::Charging, "额度已重置"),
            ].into_iter().enumerate() {
                let reset = i == 3;
                view.detailed_notifications = i != 2;
                let kind = if reset { ActivityKind::QuotaReset } else { ActivityKind::QuotaLow };
                let name = crate::quota_data::agent_style(id).0;
                let value = Some(pct as f32 / 100.0);
                let quota = QuotaNotice {
                    agent_id: id.into(), agent_name: name.into(), account_key: "example".into(),
                    account_label: "pro@example.com".into(), window_label: "每周".into(),
                    remaining: value, reset_text: "40 分钟后重置".into(), is_reset: reset,
                };
                assert_eq!(quota_tone_and_status(&quota, tone.marker()).1, state);
                if pct == 0 {
                    let mut partial = quota.clone();
                    partial.remaining = Some(0.003);
                    assert_eq!(quota_tone_and_status(&partial, tone.marker()).1, "额度即将用尽");
                }
                let mut item = crate::activity_sources::new_notice(&mut ActivityEngine::new(), id, kind,
                    Priority::P2, Presentation::Pending, name.into(), summary.into(), String::new(), tone.marker(), value, 3.5);
                item.payload = NoticePayload::Quota(quota.clone());
                let banner = MainBanner {
                    id: item.id.clone(), epoch: item.epoch, kind, title: name.into(), summary: summary.into(),
                    accent: item.accent, progress: value, payload: item.payload.clone(), details: String::new(),
                    remaining_s: 2.4, will_split_to_side: true,
                };
                let y = 13.0 + (i + 2) as f32 * 142.0;
                let compact = IslandView::banner_pose(Some(&CompactNotice::Activity(banner.clone())), 264.0);
                let expanded = view.notice_pose(Some(&item));
                assert_eq!((compact.w, compact.h, compact.r), (348.0, 58.0, 29.0));
                assert_eq!((expanded.w, expanded.h, expanded.r), (424.0, 16.0 + MESSAGE_ROW, 32.0));
                view.render_notification_banner(canvas, panel(30., y, compact.w, compact.h, compact.r), &banner, view.detailed_notifications);
                let mut engine = ActivityEngine::new();
                engine.upsert(item.clone());
                let layout = ArchipelagoLayout { right_visible: vec![item.id.clone()], ..Default::default() };
                let mut seats = seats::arrange(Rect::from_xywh(0., y+70., 117., 36.), (0., 400.), &layout, &engine, &view.assets.fonts);
                let side = seats[0].compact;
                assert_eq!((side.width(), side.height()), (36., 36.));
                view.draw_side_content(canvas, &item, panel(125., y+70., side.width(), side.height(), 18.), 0., 1, None);
                seats::expand_peek(&mut seats, &item, 1., (0., 400.), &view.assets.fonts);
                let peek = seats[0].painted;
                assert_eq!(peek.height(), 36.);
                view.draw_side_content(canvas, &item, panel(175., y+70., peek.width(), peek.height(), 18.), 1., 1, None);
                let card = panel(412., y+16., expanded.w, expanded.h, expanded.r);
                view.render_quota_card(canvas, card, &item, &quota, true);
                for x in [card.left + 2., 448., 530., card.right - 2.] {
                    assert_eq!(view.hit_test_buttons(x, card.center_y()), Some(ClickTarget::JumpQuotaApp(item.id.clone(), item.epoch)));
                }
            }
        });
        if let Some(path) = std::env::var_os("CIALLO_QUOTA_PREVIEW") {
            let data = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
            std::fs::write(path, data.as_bytes()).unwrap();
        }
    }

    #[test]
    fn device_notification_pixels_on_light_taskbar_and_ide() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        fn luminance(c: Color) -> f32 {
            let linear = |v: u8| {
                let x = f32::from(v) / 255.0;
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            linear(c.r()) * 0.2126 + linear(c.g()) * 0.7152 + linear(c.b()) * 0.0722
        }
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let fixtures = [
            event_fixture(ActivityKind::DeviceBrief, "已连接 · 18%", Some(0.18)),
            event_fixture(ActivityKind::DeviceCharging, "58%", Some(0.58)),
            event_fixture(ActivityKind::DeviceLow, "电量严重不足", Some(0.10)),
        ];
        const W: i32 = 320;
        const H: i32 = 490;
        let mut surface = skia_safe::surfaces::raster_n32_premul((W * 2, H * 3)).unwrap();
        let info = skia_safe::ImageInfo::new((W, H), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
        for (column, material) in [ShellMaterial::Legacy, ShellMaterial::LiquidGlass].into_iter().enumerate() {
            for (row, (label, background)) in [("白色桌面", Color::WHITE), ("深色任务栏", Color::from_rgb(19,19,20)),
                ("IDE", Color::from_rgb(38,46,59))].into_iter().enumerate() {
                let frame = |canvas: &Canvas, rect: Rect, r: f32| {
                    with_shell_profile(ShellProfile::Auto.device_notice(true), ||
                        crate::graphics::surface::draw_rounded_panel_shell(canvas, rect, r, 0.7, 0.085, material));
                };
                let [bare, content] = crate::graphics::liquid_shell::tests::render_fixture(material, W, H, background, |canvas, draw| {
                    for (i, item) in fixtures.iter().enumerate() {
                        let rect = Rect::from_xywh(10.0, 28.0 + 80.0 * i as f32, 300.0, 72.0);
                        frame(canvas, rect, 36.0);
                        if draw {
                            let banner = MainBanner {
                                id: item.id.clone(), epoch: item.epoch, kind: item.kind, title: item.title.clone(),
                                summary: item.summary.clone(), accent: item.accent, progress: item.progress, payload: item.payload.clone(),
                                details: String::new(), remaining_s: 2.4, will_split_to_side: item.kind != ActivityKind::DeviceBrief,
                            };
                            view.render_notification_banner(canvas, rect, &banner, true);
                        }
                    }
                    for (x,w,item) in [(12.,114.,&fixtures[1]), (152.,156.,&fixtures[2])] {
                        let rect = Rect::from_xywh(x,272.,w,36.);
                        frame(canvas, rect, 18.);
                        if draw { view.draw_side_content(canvas,item,rect,0.,1,None); }
                    }
                    let detail = Rect::from_xywh(10.,318.,300.,108.);
                    frame(canvas, detail, 30.);
                    if draw { view.render_device_card(canvas, detail, &fixtures[0]); }
                    let list = Rect::from_xywh(10.,436.,300.,46.);
                    frame(canvas, list, 20.);
                    if draw { view.draw_device_rows(canvas, list.with_inset((4.,4.)), 0.,
                        [DeviceListRow { name: "Wireless Mouse", kind: "mouse", reading: BatteryReading { value: Some(0.58), charging: true },
                            disconnected: false }], false); }
                });
                let sample = |img: &[u8], x:i32,y:i32| {
                    let i = (4 * (y*W + x)) as usize;
                    Color::from_argb(img[i+3],img[i+2],img[i+1],img[i])
                };
                let count = |x0:i32,y0:i32,x1:i32,y1:i32,target:f32| {
                    (x0..x1).flat_map(|x| (y0..y1).map(move |y| (x,y))).filter(|&(x,y)| {
                        let a = luminance(sample(&bare,x,y))+0.05;
                        let b = luminance(sample(&content,x,y))+0.05;
                        a.max(b)/a.min(b) >= target
                    }).count()
                };
                for y in [64,144,224] {
                    // Probe the old icon well, text plate and meter face, inside the outer capsule.
                    for (x,dy) in [(47,-16),(30,0),(64,0),(77,0),(85,-18),(98,18),(271,-13),(263,11)] {
                        assert_eq!(sample(&bare,x,y+dy),sample(&content,x,y+dy),"{material:?} · {label}, interior frame at {x},{}",y+dy);
                    }
                    let glyph = count(34,y-13,60,y+13,3.0);
                    let title = count(80,y-16,120,y-4,4.5);
                    let state = count(80,y+3,119,y+15,4.5);
                    let digits = count(255,y-9,286,y+9,4.5);
                    if material == ShellMaterial::LiquidGlass && background == Color::WHITE {
                        assert!(sample(&bare, 77, y).r() >= 250, "Liquid Glass tinted its white backdrop");
                    } else {
                        assert!(glyph>=8 && title>=8 && state>=10 && digits>=6,
                            "{material:?} · {label} · {y}: glyph {glyph}, name {title}, state {state}, digits {digits}");
                    }
                }
                for (x,y) in [(36,360),(54,339),(74,377),(83,341),(132,375),(245,379),(35,282),(159,289),(174,280)] {
                    assert_eq!(sample(&bare,x,y),sample(&content,x,y),"{material:?} · {label}, detail/side frame at {x},{y}");
                }
                if material != ShellMaterial::LiquidGlass || background != Color::WHITE {
                    assert!(count(20,450,38,469,3.0)>=6, "{material:?} · {label}: device list glyph");
                }
                let dx = (column as i32 * W) as f32;
                let dy = (row as i32 * H) as f32;
                let canvas = surface.canvas();
                let mut wall = Paint::default();
                wall.set_color(background);
                canvas.draw_rect(Rect::from_xywh(dx,dy,W as f32,H as f32),&wall);
                let image = skia_safe::images::raster_from_data(&info,skia_safe::Data::new_copy(&content), W as usize*4).unwrap();
                canvas.draw_image(&image,(dx,dy),None);
                let header = format!("{}  ·  {label}", if column==0 {"迁移前"} else {"液态玻璃"});
                with_material(material, || view.assets.fonts.draw_text_centered_y(canvas,&header,dx+12.,dy+13.,280.,
                    &TextSpec::resolved_ui(12.0,550,if row==0 {Color::BLACK} else {Color::WHITE})));
            }
        }
        if let Some(path) = std::env::var_os("CIALLO_DEVICE_COLOR_PREVIEW") {
            let data = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
            std::fs::write(path, data.as_bytes()).unwrap();
        }
    }

    #[test]
    fn charging_card_filters_ended_and_unknown_devices_and_sizes_the_remaining_list() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut engine = ActivityEngine::new();
        let mut device = |id: &str, kind, unavailable| {
            let mut item = crate::activity_sources::new_notice(
                &mut engine, id, kind, Priority::P2, Presentation::Ongoing,
                id.into(), String::new(), String::new(), Color::WHITE, Some(0.8), 2.4,
            );
            item.payload = NoticePayload::Device { kind: "mouse".into(), transport: String::new() };
            item.unavailable = unavailable;
            item
        };
        let selected = device("selected", ActivityKind::DeviceCharging, false);
        let charging = device("charging", ActivityKind::DeviceCharging, false);
        let unknown = device("unknown", ActivityKind::DeviceCharging, true);
        let idle = device("idle", ActivityKind::DeviceBrief, false);
        view.charging_rows = vec![selected.clone(), charging, unknown, idle];
        let ids: Vec<_> = view.active_charging_rows(&selected).map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["selected", "charging"]);
        assert_eq!(view.notice_pose(Some(&selected)).h, 46.0 + 2.0 * DEVICE_ROW_H);

        let mut ended = selected;
        ended.unavailable = true;
        let ids: Vec<_> = view.active_charging_rows(&ended).map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["charging"]);
        assert_eq!(view.notice_pose(Some(&ended)).h, 46.0 + DEVICE_ROW_H);
    }

    #[test]
    fn messenger_cards_share_geometry_and_keep_wechat_attention_grouped() {
        let mut view = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((848, 560)).unwrap();
        surface.canvas().scale((2.0, 2.0));
        surface.canvas().clear(Color::BLACK);
        for (i, (kind, source, title, body)) in [
            (ActivityKind::QqNotice, "qq", "设计讨论组", "下午一起核对通知样式。"),
            (ActivityKind::WeChatAttention, "wechat", "微信有新提醒", "有新消息待查看"),
        ].into_iter().enumerate() {
            let messages: Vec<_> = ["1", "2"].into_iter().map(|id| crate::messenger::preview_message(
                id, source, title, body, 1_800_000_000_000, (source == "qq").then_some("group"))).collect();
            let groups = conversations(&messages);
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].count, 2);
            let mut item = event_fixture(kind, "", None);
            item.payload = NoticePayload::Messages(messages.clone());
            let pose = view.notice_pose(Some(&item));
            assert_eq!((pose.w, pose.h), (424.0, 16.0 + MESSAGE_ROW));
            let CompactNotice::Activity(mut banner) = activity(kind) else { unreachable!() };
            banner.payload = item.payload.clone();
            let y = 140.0 * i as f32;
            view.render_notification_banner(surface.canvas(), Rect::from_xywh(0.0, y, 348.0, 58.0), &banner, true);
            view.detailed_notifications = true;
            view.render_message_card(surface.canvas(), Rect::from_xywh(0.0, y + 60.0, pose.w, pose.h), &messages, true);
            let target = if source == "wechat" { ClickTarget::OpenActivitySource }
                else { ClickTarget::OpenQqConversation("1".into()) };
            assert_eq!(view.hit_test_buttons(100.0, y + 98.0), Some(target.clone()));
            assert_eq!(view.hit_test_buttons(2.0, y + 98.0), Some(target));
        }
        if let Some(path) = std::env::var_os("CIALLO_MESSAGE_PREVIEW") {
            let data = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap();
            std::fs::write(path, data.as_bytes()).unwrap();
        }
    }

    #[test]
    fn compact_notice_geometry_provides_the_reference_targets() {
        let base = 232.0;
        let idle = IslandView::banner_pose(None, base);
        let volume = IslandView::banner_pose(Some(&activity(ActivityKind::Volume)), base);
        let device = IslandView::banner_pose(Some(&activity(ActivityKind::DeviceCharging)), base);
        let mail = IslandView::banner_pose(Some(&activity(ActivityKind::MailNotice)), base);
        let qq = IslandView::banner_pose(Some(&activity(ActivityKind::QqNotice)), base);
        assert_eq!((volume.w, volume.h, volume.r), (300.0, idle.h, idle.r));
        assert_eq!((device.w, device.h, device.r), (300.0, 72.0, 36.0));
        assert_eq!((mail.w, mail.h, mail.r), (348.0, 58.0, 29.0));
        assert_eq!((qq.w, qq.h, qq.r), (mail.w, mail.h, mail.r));
        assert_eq!(compact_direction(device, mail, true), FocusDirection::Close);
        assert_eq!(compact_direction(idle, volume, true), FocusDirection::Open);
    }

    #[test]
    fn link_and_code_are_notified_with_their_own_stable_identity() {
        let mut link = LinkNotice {
            seq: 1, url: "https://example.org/a".into(), domain: "example.org".into(),
            title: String::new(), client: None, favicon: None, remaining_s: 5.0,
        };
        let otp = MailOtpNotice { key: "message-a".into(), code: "642163".into(),
            sender: String::new(), subject: String::new(), remaining_s: 5.0 };
        let before = CompactNotice::select(None, Some(&link), Some(&otp)).unwrap();
        assert!(matches!(before, CompactNotice::Link(_)));
        link.title = "Resolved metadata".into();
        assert!(before.same_as(&CompactNotice::Link(link.clone())));
        link.seq += 1;
        assert!(!before.same_as(&CompactNotice::Link(link)));
        let code = CompactNotice::select(None, None, Some(&otp)).unwrap();
        let idle = IslandView::banner_pose(None, 232.0);
        let link = IslandView::banner_pose(Some(&before), 300.0);
        assert_eq!((link.w, link.h), (240.0, idle.h));
        let code = IslandView::banner_pose(Some(&code), 232.0);
        assert_eq!((code.w, code.h), (240.0, idle.h));
        assert_eq!(compact_direction(idle, code, true), FocusDirection::Open);
        assert_eq!(compact_direction(code, idle, false), FocusDirection::Close);
    }


}
