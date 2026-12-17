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

impl SettingsPanel {
    pub(super) fn scroll_to_tracking(&mut self) {
        if self.in_plugin_detail() { self.plugin_detail_scroll = 0.0; }
        else { self.scroll_y[AGENTS_TAB] = 0.0; }
    }

    pub(crate) fn tracking_form_for_preview(&mut self, manual: bool) {
        self.track_checked = Some(Instant::now());
        self.track_rows.clear();
        self.track_composer = true;
        self.track_credentials = manual;
        self.track_selected = MANUAL_PROVIDERS.iter().position(|p| manual && p.0 == "moonshot");
    }

    pub(super) fn draw_tracked_accounts(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32,
        w: f32, store: &ConfigStore) -> f32 {
        let ctx = StyleContext::current();
        let left = x + 14.0;
        let right = x + w - 14.0;
        let rows = self.track_rows.clone();
        let manual_height = if self.track_credentials {
            MANUAL_PROVIDERS.len().div_ceil(5) as f32 * 32.0 + 42.0
        } else { 0.0 };
        let form_h = if self.track_composer { 80.0 + manual_height } else { 0.0 };
        let feedback_h = if self.track_feedback.is_empty() { 0.0 } else { 23.0 };
        let row_h = |row: &Row| 88.0 + if row.code.is_empty() { 0.0 } else { 25.0 };
        let full = 65.0 + form_h + feedback_h + rows.iter().map(row_h).sum::<f32>();
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, full), 18.0, SurfaceRole::GroupCard);
        assets.fonts.draw_text(canvas, "账号追踪", left, y + 11.0, w - 200.0,
            &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let subtitle = if self.track_composer && self.track_credentials {
            "下方选择服务，按提示复制对应的凭据。"
        } else if self.track_composer {
            "点选服务后在浏览器登录，完成验证后返回这里。"
        } else if !crate::quota_enabled(store) {
            "额度读取已关闭。请先开启 Agent 额度插件。"
        } else { "添加账号后自动读取额度，不会切换本机登录。" };
        let caption = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        assets.fonts.draw_text(canvas, subtitle, left, y + 33.0, right - left - 162.0, &caption);
        if !self.track_composer {
            if !crate::quota_enabled(store) {
                self.track_button(canvas, assets, Rect::from_xywh(right - 161.0, y + 16.0, 69.0, 29.0),
                    "开启读取", SettingsAction::TogglePlugin("codex-quota".into()));
            } else if !rows.is_empty() {
                self.track_button(canvas, assets, Rect::from_xywh(right - 151.0, y + 16.0, 59.0, 29.0),
                    "刷新", SettingsAction::RefreshTracked);
            }
        }
        self.track_button(canvas, assets, Rect::from_xywh(right - 85.0, y + 16.0, 85.0, 29.0),
            if self.track_composer { "收起" } else { "添加账号" }, SettingsAction::ToggleTrackComposer);
        let mut cy = y + 58.0;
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
            cy += row_h(row);
        }
        y + full + 16.0
    }

    fn draw_tracking_form(&mut self, canvas: &Canvas, assets: &AssetLibrary, left: f32, right: f32, y: f32) {
        let width = right - left;
        let col = (width + 6.0) / BROWSER_PROVIDERS.len() as f32;
        for (i, (id, label)) in BROWSER_PROVIDERS.into_iter().enumerate() {
            self.track_button(canvas, assets, Rect::from_xywh(left + i as f32 * col, y, col - 6.0, 30.0),
                label, SettingsAction::Track(TrackAction::NewBrowser(id)));
        }
        let second = y + 37.0;
        self.track_button(canvas, assets, Rect::from_xywh(left, second, 130.0, 27.0),
            "Codex 设备码登录", SettingsAction::Track(TrackAction::CodexDevice));
        self.track_button(canvas, assets, Rect::from_xywh(left + 137.0, second, 172.0, 27.0),
            if self.track_credentials { "收起其他服务" } else { "其他服务 · 用凭据添加" }, SettingsAction::ToggleTrackCredentials);
        self.track_button(canvas, assets, Rect::from_xywh(right - 144.0, second, 144.0, 27.0),
            if self.track_realm_ai { "服务地区 · 国际" } else { "服务地区 · 中国大陆" }, SettingsAction::ToggleTrackRealm);
        if !self.track_credentials { return; }

        let start = y + 78.0;
        let col = (width + 6.0) / 5.0;
        for (i, &(_, label, _)) in MANUAL_PROVIDERS.iter().enumerate() {
            let r = Rect::from_xywh(left + (i % 5) as f32 * col, start + (i / 5) as f32 * 32.0, col - 6.0, 26.0);
            self.track_button(canvas, assets, r, label, SettingsAction::ChooseTrackCredential(i));
        }
        let foot = start + MANUAL_PROVIDERS.len().div_ceil(5) as f32 * 32.0 + 3.0;
        let hint = StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        if let Some(&(provider, _, method)) = self.track_selected.and_then(|i| MANUAL_PROVIDERS.get(i)) {
            let text = format!("请先复制{}", credential_hint(provider, method));
            assets.fonts.draw_text_centered_y(canvas, &text, left, foot + 14.0, width - 134.0, &hint);
            self.track_button(canvas, assets, Rect::from_xywh(right - 124.0, foot, 124.0, 28.0),
                "从剪贴板添加", SettingsAction::Track(TrackAction::NewManual(provider, method)));
        } else {
            assets.fonts.draw_text_centered_y(canvas, "先选服务查看所需凭据。确认添加时才会读取剪贴板。", left,
                foot + 14.0, width, &hint);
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
        assets.icons.draw_agent(canvas, &row.provider, left + 9.0, y + 21.0, 17.0, theme::status_icon(brand));
        let identity = if row.label.is_empty() { tracked_accounts::account_label(&row.id) } else { row.label.clone() };
        assets.fonts.draw_text(canvas, &format!("{name}  ·  {identity}"), left + 25.0, y + 10.0, right - left - 170.0,
            &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let browser = uses_browser(&row.method);
        let (status, color) = match row.status.as_str() {
            "pending" if !browser => ("正在添加", theme::text(TextRole::Secondary)),
            "pending" => ("等待验证", theme::accent(AccentRole::Orange)),
            "live" => ("追踪中", theme::accent(AccentRole::Green)),
            "cached" => ("上次读数", theme::text(TextRole::Secondary)),
            "checking" => ("已保存", theme::text(TextRole::Secondary)),
            "authentication" => ("授权已失效", theme::accent(AccentRole::Orange)),
            "failed" => ("添加未完成", theme::accent(AccentRole::Orange)),
            _ => ("读取失败", theme::accent(AccentRole::Orange)),
        };
        assets.fonts.draw_text(canvas, status, right - 140.0, y + 12.0, 140.0,
            &ctx.text(TextScale::Label, TextInk::Color(color)).align(TextAlign::Right));
        let hint = if !row.error.is_empty() { row.error.clone() }
            else if !row.hint.is_empty() { row.hint.clone() }
            else if !crate::quota_enabled(store) { "开启 Agent 额度插件后即可读取。".into() }
            else { match row.status.as_str() {
                "checking" => "正在读取额度，请稍候。".into(),
                "live" | "cached" if !store.has_agent_panel(&row.provider) => "已连接，可将该服务添加到主岛额度板。".into(),
                "live" => "可在主岛额度板查看。".into(),
                "cached" => "当前显示上次读数，请稍后刷新。".into(),
                "organization_required" => "该账号需指定组织，暂时无法读取。".into(),
                "authentication" | "failed" if browser => "请重新登录并在浏览器确认授权。".into(),
                "authentication" | "failed" => format!("请重新复制{}", credential_hint(&row.provider, &row.method)),
                _ => "请检查网络和服务地区，刷新后仍失败可更新凭据。".into(),
            }};
        assets.fonts.draw_text(canvas, &hint, left, y + 33.0, right - left,
            &ctx.text(TextScale::Caption, if row.error.is_empty() { TextInk::Role(TextRole::Secondary) } else { TextInk::Color(color) }));
        let mut ay = y + 54.0;
        if !row.code.is_empty() {
            assets.fonts.draw_text(canvas, &format!("设备码  {}", row.code), left, ay, right - left,
                &ctx.text(TextScale::Reading, TextInk::Role(TextRole::Primary)));
            ay += 25.0;
        }
        let action = |f: fn(String, String) -> TrackAction| SettingsAction::Track(f(row.provider.clone(), row.id.clone()));
        let button = |dx, width| Rect::from_xywh(left + dx, ay, width, 26.0);
        if row.pending && !row.url.is_empty() {
            self.track_button(canvas, assets, button(0.0, 84.0), "打开授权", action(TrackAction::Open));
            self.track_button(canvas, assets, button(91.0, 84.0), "复制链接", action(TrackAction::CopyLink));
            if !row.code.is_empty() {
                self.track_button(canvas, assets, button(182.0, 97.0), "复制设备码", action(TrackAction::CopyCode));
            }
        } else if !row.pending && !matches!(row.status.as_str(), "checking" | "live" | "cached") {
            self.track_button(canvas, assets, button(0.0, 119.0), if browser { "重新授权" } else { "从剪贴板更新" },
                action(TrackAction::Retry));
            if row.provider == "codex" {
                self.track_button(canvas, assets, button(126.0, 117.0),
                    if row.method == "device" { "用浏览器登录" } else { "用设备码登录" },
                    SettingsAction::Track(TrackAction::AlternateCodexLogin(row.id.clone())));
            }
        } else if let Some(service) = service.filter(|s| !row.pending && !store.has_agent_panel(s.id)) {
            self.track_button(canvas, assets, button(0.0, 119.0), "显示在主岛", SettingsAction::ToggleAgentPanel(service.id));
        }
        self.track_button(canvas, assets, Rect::from_xywh(right - 87.0, ay, 87.0, 26.0),
            if row.pending { "取消验证" } else { "取消追踪" }, action(TrackAction::Stop));
    }
}
