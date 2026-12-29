use super::*;
use tracked_accounts::{uses_browser, Row, BROWSER_PROVIDERS, MANUAL_PROVIDERS};

fn credential_hint(provider: &str, method: &str) -> &'static str {
    match (provider, method) {
        ("claude", _) => "Claude 网页的 sessionKey Cookie",
        ("cursor", _) => "Cursor 的 WorkosCursorSessionToken",
        ("opencode", "cookie") => "OpenCode 控制台的 Cookie",
        ("opencode", _) => "OpenCode Go API Key",
        ("copilot", _) => "GitHub Copilot Token",
        ("kilo", _) => "Kilo 个人 API Token（仅查个人余额）",
        ("moonshot", _) => "Kimi 开放平台 API Key（查询余额）",
        ("kimi", _) => "Kimi Code 订阅的 API Key",
        ("grok", _) => "Grok Build Token",
        ("factory", _) => "Factory Droid API Key",
        ("minimax", _) => "MiniMax Coding Plan API Key",
        ("zcode", _) => "智谱 / Z.ai Coding Plan API Key",
        ("synthetic", _) => "Synthetic API Key（查询订阅额度）",
        ("openrouter", _) => "OpenRouter API Key",
        ("dsh", _) => "DeepSeek API Key",
        _ => "对应服务的凭据",
    }
}

fn row_actionable_hint(row: &Row, store: &ConfigStore) -> Option<String> {
    if !row.error.is_empty() { return Some(row.error.clone()); }
    if !row.hint.is_empty() { return Some(row.hint.clone()); }
    if !crate::quota_enabled(store) { return Some("开启 Agent 额度插件后即可读取".into()); }
    let browser = uses_browser(&row.method);
    match row.status.as_str() {
        "live" | "cached" | "checking" | "pending" => None,
        "organization_required" => Some("该账号需指定组织，暂时无法读取".into()),
        "authentication" | "failed" if browser => Some("请重新登录并在浏览器确认授权".into()),
        "authentication" | "failed" => Some(format!("请重新复制{}", credential_hint(&row.provider, &row.method))),
        _ => Some("读取失败，请检查网络或更新凭据".into()),
    }
}

fn row_has_secondary_actions(row: &Row) -> bool {
    (row.pending && !row.url.is_empty())
        || (!row.pending && !matches!(row.status.as_str(), "checking" | "live" | "cached"))
}

fn tracked_row_height(row: &Row, store: &ConfigStore) -> f32 {
    let has_hint = row_actionable_hint(row, store).is_some();
    let has_code = !row.code.is_empty();
    let has_actions = row_has_secondary_actions(row);
    if !has_hint && !has_code && !has_actions {
        return 46.0;
    }
    let mut h = 40.0;
    if has_hint { h += 20.0; }
    if has_code { h += 22.0; }
    if has_actions { h += 32.0; }
    h + 6.0
}

const CREDENTIAL_COLUMNS: usize = 5;
const CHOICE_PITCH: f32 = 34.0;
const METHOD_HEIGHT: f32 = 40.0;

fn credential_grid_height() -> f32 {
    MANUAL_PROVIDERS.len().div_ceil(CREDENTIAL_COLUMNS) as f32 * CHOICE_PITCH
}

impl SettingsPanel {
    pub(super) fn scroll_to_tracking(&mut self) {
        if self.in_plugin_detail() { self.plugin_detail_scroll = 0.0; }
        else { self.scroll_y[AGENTS_TAB] = 0.0; }
    }

    pub(crate) fn tracking_form_for_preview(&mut self, manual: bool) {
        self.track_checked = Some(Instant::now());
        self.track_rows.clear();
        self.track_composer = true;
        self.track_method = if manual { TrackMethod::Credential } else { TrackMethod::Browser };
        self.track_selected = MANUAL_PROVIDERS.iter().position(|p| manual && p.0 == "moonshot");
    }

    pub(super) fn draw_tracked_accounts(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32,
        w: f32, store: &ConfigStore) -> f32 {
        let ctx = StyleContext::current();
        let left = x + 14.0;
        let right = x + w - 14.0;
        let rows = self.track_rows.clone();
        let subtitle = (!self.track_composer && !crate::quota_enabled(store)).then_some("Agent 额度插件已关闭");
        let header_h = if subtitle.is_some() { 54.0 } else { 46.0 };
        let form_h = if self.track_composer {
            METHOD_HEIGHT + match self.track_method {
                TrackMethod::Credential => credential_grid_height() + 54.0,
                TrackMethod::Browser | TrackMethod::DeviceCode => 42.0,
            }
        } else { 0.0 };
        let feedback_h = if self.track_feedback.is_empty() { 0.0 } else { 22.0 };
        let rows_h: f32 = rows.iter().map(|row| tracked_row_height(row, store)).sum();
        let bottom_pad = if rows.is_empty() && !self.track_composer && feedback_h == 0.0 { 0.0 } else { 4.0 };
        let full = header_h + form_h + feedback_h + rows_h + bottom_pad;

        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, full), 16.0, SurfaceRole::GroupCard);
        let title_spec = ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let caption = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        if let Some(sub) = subtitle {
            assets.fonts.draw_text(canvas, "账号追踪", left, y + 10.0, w - 200.0, &title_spec);
            assets.fonts.draw_text(canvas, sub, left, y + 31.0, right - left - 160.0, &caption);
        } else {
            let cy = y + header_h * 0.5;
            let title = if self.track_composer { "添加账号" } else { "账号追踪" };
            let title_w = assets.fonts.measure_width(title, &title_spec).ceil();
            assets.fonts.draw_text_centered_y(canvas, title, left, cy, title_w + 2.0, &title_spec);
            if !self.track_composer && !rows.is_empty() {
                let count = format!("·  {}", rows.len());
                assets.fonts.draw_text_centered_y(canvas, &count, left + title_w + 8.0, cy, 48.0,
                    &ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
            }
        }

        let btn_y = y + (header_h - 26.0) * 0.5;
        if !self.track_composer {
            if !crate::quota_enabled(store) {
                self.track_button(canvas, assets, Rect::from_xywh(right - 152.0, btn_y, 68.0, 26.0),
                    "开启读取", SettingsAction::TogglePlugin("codex-quota".into()));
            } else if !rows.is_empty() {
                self.track_button(canvas, assets, Rect::from_xywh(right - 138.0, btn_y, 54.0, 26.0),
                    "刷新", SettingsAction::RefreshTracked);
            }
            self.track_button(canvas, assets, Rect::from_xywh(right - 78.0, btn_y, 78.0, 26.0),
                "添加账号", SettingsAction::ToggleTrackComposer);
        } else {
            let region = if self.track_realm_ai { "国际" } else { "中国大陆" };
            let rect = Rect::from_xywh(right - 148.0, btn_y, 90.0, 26.0);
            let act = SettingsAction::ToggleTrackRealm;
            self.draw_liquid_btn(canvas, rect, 13.0, ButtonStyle::themed(ButtonRole::Ghost), &act, |c, r| {
                let label = ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right);
                assets.fonts.draw_text_centered_y(c, region, r.left, r.center_y(), r.width() - 24.0, &label);
                draw_chevron(c, r.right - 12.0, r.center_y(), 12.0, 0.0, theme::text(TextRole::Secondary));
            });
            self.push_viewport_btn(rect, act);
            self.track_button(canvas, assets, Rect::from_xywh(right - 50.0, btn_y, 50.0, 26.0),
                "收起", SettingsAction::ToggleTrackComposer);
        }

        let mut cy = y + header_h;
        if self.track_composer {
            self.draw_tracking_form(canvas, assets, left, right, cy);
            cy += form_h;
        }
        if feedback_h > 0.0 {
            assets.fonts.draw_text(canvas, &self.track_feedback, left, cy, right - left, &caption);
            cy += feedback_h;
        }
        for row in &rows {
            self.draw_tracked_row(canvas, assets, row, left, right, cy, store);
            cy += tracked_row_height(row, store);
        }
        y + full + 14.0
    }

    fn draw_tracking_form(&mut self, canvas: &Canvas, assets: &AssetLibrary, left: f32, right: f32, y: f32) {
        let width = right - left;
        let methods = [TrackMethod::Browser, TrackMethod::DeviceCode, TrackMethod::Credential];
        let hovered = methods.iter().position(|m| self.hovered == Some(SettingsAction::SetTrackMethod(*m)));
        let hits = self.draw_seg_control(canvas, assets, "tracking.method", Rect::from_xywh(left, y, width, 32.0),
            &["浏览器", "设备码", "凭据"], self.track_method as usize, hovered);
        for (rect, method) in hits.into_iter().zip(methods) {
            self.push_viewport_btn(rect, SettingsAction::SetTrackMethod(method));
        }
        let start = y + METHOD_HEIGHT;
        match self.track_method {
            TrackMethod::Browser => {
                let col = (width + 6.0) / BROWSER_PROVIDERS.len() as f32;
                for (i, (id, label)) in BROWSER_PROVIDERS.into_iter().enumerate() {
                    self.track_button(canvas, assets, Rect::from_xywh(left + i as f32 * col, start, col - 6.0, 30.0),
                        label, SettingsAction::Track(TrackAction::NewBrowser(id)));
                }
            }
            TrackMethod::DeviceCode => {
                self.track_button(canvas, assets, Rect::from_xywh((left + right) * 0.5 - 82.0, start, 164.0, 32.0),
                    "Codex 设备码登录", SettingsAction::Track(TrackAction::CodexDevice));
            }
            TrackMethod::Credential => {
                let col = (width + 5.0) / CREDENTIAL_COLUMNS as f32;
                for (i, &(_, label, _)) in MANUAL_PROVIDERS.iter().enumerate() {
                    let r = Rect::from_xywh(left + (i % CREDENTIAL_COLUMNS) as f32 * col,
                        start + (i / CREDENTIAL_COLUMNS) as f32 * CHOICE_PITCH, col - 5.0, 28.0);
                    self.track_button(canvas, assets, r, label, SettingsAction::ChooseTrackCredential(i));
                }
                let line = start + credential_grid_height() + 2.0;
                let mut divider = Paint::default();
                divider.set_color(theme::divider());
                canvas.draw_line((left, line), (right, line), &divider);
                let hint = StyleContext::current().text(TextScale::Body, TextInk::Role(TextRole::Secondary));
                if let Some(&(provider, _, method)) = self.track_selected.and_then(|i| MANUAL_PROVIDERS.get(i)) {
                    assets.fonts.draw_text_centered_y(canvas, credential_hint(provider, method), left,
                        line + 26.0, width - 154.0, &hint);
                    self.track_button(canvas, assets, Rect::from_xywh(right - 142.0, line + 9.0, 142.0, 34.0),
                        "从剪贴板添加", SettingsAction::Track(TrackAction::NewManual(provider, method)));
                } else {
                    assets.fonts.draw_text_centered_y(canvas, "选择服务以查看所需凭据", left, line + 26.0, width, &hint);
                }
            }
        }
    }

    fn draw_tracked_row(&mut self, canvas: &Canvas, assets: &AssetLibrary, row: &Row,
        left: f32, right: f32, y: f32, store: &ConfigStore) {
        let ctx = StyleContext::current();
        let mut line = Paint::default();
        line.set_color(theme::divider());
        canvas.draw_line((left, y), (right, y), &line);

        let service = AGENT_CATALOG.iter().find(|s| s.id == row.provider);
        let name = service.map_or(row.provider.as_str(), |s| s.name);
        let brand = agent_brand_color(&row.provider);
        let browser = uses_browser(&row.method);
        let (status, color) = match row.status.as_str() {
            "pending" if !browser => ("正在添加", theme::text(TextRole::Secondary)),
            "pending" => ("等待验证", theme::accent(AccentRole::Orange)),
            "live" => ("追踪中", theme::accent(AccentRole::Green)),
            "cached" => ("上次读数", theme::text(TextRole::Secondary)),
            "checking" => ("已保存", theme::text(TextRole::Secondary)),
            "authentication" => ("授权失效", theme::accent(AccentRole::Orange)),
            "failed" => ("未完成", theme::accent(AccentRole::Orange)),
            _ => ("读取失败", theme::accent(AccentRole::Orange)),
        };

        let hint = row_actionable_hint(row, store);
        let has_secondary = row_has_secondary_actions(row);
        let compact = hint.is_none() && row.code.is_empty() && !has_secondary;
        let row_cy = y + if compact { 23.0 } else { 20.0 };

        // Right-aligned inline controls: [status dot+text] [optional 显示主岛] [取消追踪]
        let action = |f: fn(String, String) -> TrackAction| SettingsAction::Track(f(row.provider.clone(), row.id.clone()));
        let stop_w = 72.0;
        let mut cursor_r = right - stop_w;
        self.track_button(canvas, assets, Rect::from_xywh(cursor_r, row_cy - 12.0, stop_w, 24.0),
            if row.pending { "取消验证" } else { "取消追踪" }, action(TrackAction::Stop));

        if !has_secondary {
            if let Some(service) = service.filter(|s| !row.pending && !store.has_agent_panel(s.id)) {
                let pin_w = 74.0;
                cursor_r -= pin_w + 6.0;
                self.track_button(canvas, assets, Rect::from_xywh(cursor_r, row_cy - 12.0, pin_w, 24.0),
                    "显示主岛", SettingsAction::ToggleAgentPanel(service.id));
            }
        }

        let status_spec = ctx.text(TextScale::Caption, TextInk::Color(color)).align(TextAlign::Right);
        let status_w = assets.fonts.measure_width(status, &status_spec).ceil() + 2.0;
        let status_x = cursor_r - 10.0 - status_w;
        assets.fonts.draw_text_centered_y(canvas, status, status_x, row_cy, status_w, &status_spec);
        let mut dot = Paint::default();
        dot.set_anti_alias(true).set_color(color);
        canvas.draw_circle((status_x - 6.0, row_cy), 2.75, &dot);

        // Left: brand icon + service name + masked account identity on one crisp line
        assets.icons.draw_agent(canvas, &row.provider, left + 9.0, row_cy, 16.5, theme::status_icon(brand));
        let identity = if row.label.is_empty() { tracked_accounts::account_label(&row.id) } else { row.label.clone() };
        let identity_x = left + 24.0;
        let identity_w = (status_x - 16.0 - identity_x).max(40.0);
        assets.fonts.draw_text_centered_y(canvas, &format!("{name}  ·  {identity}"), identity_x, row_cy, identity_w,
            &ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary)));

        if compact { return; }

        let mut ay = y + 38.0;
        if let Some(text) = hint {
            assets.fonts.draw_text(canvas, &text, identity_x, ay, right - identity_x,
                &ctx.text(TextScale::Caption, if row.error.is_empty() { TextInk::Role(TextRole::Secondary) } else { TextInk::Color(color) }));
            ay += 20.0;
        }
        if !row.code.is_empty() {
            assets.fonts.draw_text(canvas, &format!("设备码  {}", row.code), identity_x, ay, right - identity_x,
                &ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary)));
            ay += 22.0;
        }
        if has_secondary {
            let button = |dx, width| Rect::from_xywh(identity_x + dx, ay + 2.0, width, 24.0);
            if row.pending && !row.url.is_empty() {
                self.track_button(canvas, assets, button(0.0, 80.0), "打开授权", action(TrackAction::Open));
                self.track_button(canvas, assets, button(86.0, 80.0), "复制链接", action(TrackAction::CopyLink));
                if !row.code.is_empty() {
                    self.track_button(canvas, assets, button(172.0, 92.0), "复制设备码", action(TrackAction::CopyCode));
                }
            } else if !row.pending && !matches!(row.status.as_str(), "checking" | "live" | "cached") {
                self.track_button(canvas, assets, button(0.0, 108.0), if browser { "重新授权" } else { "从剪贴板更新" },
                    action(TrackAction::Retry));
                if row.provider == "codex" {
                    self.track_button(canvas, assets, button(114.0, 108.0),
                        if row.method == "device" { "用浏览器登录" } else { "用设备码登录" },
                        SettingsAction::Track(TrackAction::AlternateCodexLogin(row.id.clone())));
                }
            }
        }
    }
}
