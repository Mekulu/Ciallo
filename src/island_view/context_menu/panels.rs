use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelCommand {
    Workspace,
    Settings,
    RefreshStatus,
    Quit,
    RefreshQuota,
    Plugins,
    Plugin(&'static str),
    Notifications,
    CloseDownload,
}

impl PanelCommand {
    fn row(self, label: &'static str) -> MenuRow {
        MenuRow::command(label, ContextAction::Panel(self))
    }
}

impl IslandView {
    pub(crate) fn clipboard_preview_row(&self, id: &str) -> Option<Rect> {
        self.context_rows.iter().chain(&self.buttons).find(|row| matches!(&row.target,
            ClickTarget::ClipRowCopy(key) if key == id)).map(|row| row.hit.bounds())
    }

    pub(super) fn run_panel_command(&mut self, command: PanelCommand, store: &ConfigStore,
        quota: &mut QuotaStore, shelf: &mut FileShelfStore,
    ) {
        use PanelCommand::*;
        let width = store.main_island_width_dip();
        match command {
            Workspace => {
                self.workspace_opened_by_hover = false;
                self.set_mode(IslandMode::Workspace, width);
            }
            Settings => self.set_mode(IslandMode::Settings, width),
            RefreshStatus => { quota.poll_now(); shelf.refresh(); }
            Quit => self.quit_requested = true,
            RefreshQuota => quota.poll_now(),
            Plugin(id) => {
                self.settings.open_plugin_settings(id);
                self.side_focus = None;
                self.drawer_detail = None;
                self.set_mode(IslandMode::Settings, width);
            }
            CloseDownload if self.mode == IslandMode::Drawer => self.close_drawer_detail(width),
            CloseDownload => self.set_mode(IslandMode::Archipelago, width),
            Plugins | Notifications => {
                let tab = if command == Plugins { crate::settings_view::PLUGINS_TAB }
                    else { crate::settings_view::NOTIFICATIONS_TAB };
                self.settings.select_tab(tab);
                if command == Plugins { self.settings.back_from_plugin(); }
                self.side_focus = None;
                self.drawer_detail = None;
                self.set_mode(IslandMode::Settings, width);
            }
        }
    }

    pub(super) fn panel_rows(&self, target: Option<&ClickTarget>, store: &ConfigStore,
        live: &LiveSources, engine: &ActivityEngine, downloads: &DownloadStore, hub: &AgentHub,
    ) -> Vec<MenuRow> {
        use ClickTarget as C;
        if self.mode == IslandMode::Settings { return vec![]; }
        match target {
            Some(C::SideActivity(id) | C::OpenDrawerItem(id, _) | C::SetActivityHidden(id, _, _)) => {
                let Some(item) = engine.get(id) else { return vec![] };
                let open = match target {
                    Some(C::SideActivity(_)) => C::OpenSideRun(id.clone(), item.epoch),
                    Some(C::OpenDrawerItem(_, epoch) | C::SetActivityHidden(_, epoch, _)) if item.epoch == *epoch =>
                        C::OpenDrawerItem(id.clone(), *epoch),
                    _ => return vec![],
                };
                let mut rows = vec![MenuRow::click("打开活动详情", open)];
                if item.can_hide() {
                    rows.push(MenuRow::click(if item.hidden_manual { "恢复显示活动" } else { "隐藏活动" },
                        C::SetActivityHidden(id.clone(), item.epoch, !item.hidden_manual)));
                }
                return rows;
            }
            Some(C::WarningRow(id) | C::AckWarning(id)) => return engine.get(id).map_or_else(Vec::new, |item| {
                let mut rows = vec![MenuRow::click("知道了", C::AckWarning(id.clone()))];
                push_copy(&mut rows, "复制警告摘要", &item.summary);
                rows
            }),
            Some(C::ActivityDrawer | C::ReopenWarnings) => {
                let mut rows = vec![MenuRow::click("查看活动列表", C::ActivityDrawer)];
                if target == Some(&C::ReopenWarnings) {
                    rows.push(MenuRow::click("展开警告", C::ReopenWarnings));
                }
                rows.push(PanelCommand::Notifications.row("通知设置"));
                return rows;
            }
            _ => {}
        }
        if self.mode == IslandMode::Workspace {
            return match self.active_tab {
                0 => self.overview_panel_rows(target, live),
                3 => self.quota_panel_rows(target),
                _ => vec![],
            };
        }
        let detail = self.activity_detail();
        let mode = if self.mode == IslandMode::Drawer {
            detail.map_or(IslandMode::Drawer, |item| Self::activity_mode(item.kind))
        } else { self.mode };
        match mode {
            IslandMode::Archipelago => {
                let widget = match target {
                    Some(C::CompactTile(widget)) => Some(*widget),
                    Some(C::MainIsland) => self.compact.single(),
                    _ => None,
                };
                let mut rows = match (&self.compact_notice, widget) {
                    (None, Some(CompactWidget::Timer(pomo))) =>
                        Self::timer_menu_rows(pomo, live, true),
                    _ => Vec::new(),
                };
                let workspace = PanelCommand::Workspace.row("展开工作区");
                rows.push(if rows.is_empty() { workspace } else { workspace.separated() });
                rows.extend([
                    PanelCommand::Settings.row("打开设置"),
                    PanelCommand::RefreshStatus.row("刷新状态"),
                    MenuRow::danger("退出 Ciallo", ContextAction::Panel(PanelCommand::Quit)).separated(),
                ]);
                rows
            }
            IslandMode::FocusTimer if detail.is_none_or(|item| !item.unavailable)
                && store.plugin_on(timers::plugin(self.selected_timer())) =>
                Self::timer_menu_rows(self.selected_timer(), live, false),
            IslandMode::AgentAsk => self.active_ask(hub)
                .map_or_else(Vec::new, |ask| if !ask.questions.is_empty() {
                    let mut rows = vec![];
                    if ask.can_skip() {
                        rows.push(MenuRow::click("跳过", C::Question(ask.key(), super::super::questions::Action::Skip)));
                    }
                    rows.push(MenuRow::click("打开原窗口", C::Question(ask.key(), super::super::questions::Action::Open)));
                    rows.push(MenuRow::click("收起", C::Question(ask.key(), super::super::questions::Action::Collapse)));
                    rows
                } else if !ask.can_decide { vec![
                    MenuRow::click(if ask.question { "前往回答" } else { "前往批准" }, C::AgentAskDecision(ask.key(), "answer")),
                    MenuRow::click("忽略", C::AgentAskDecision(ask.key(), "dismiss")),
                ] } else { vec![
                    MenuRow::click("打开原窗口", C::AgentAskDecision(ask.key(), "answer")),
                    MenuRow::click("允许执行", C::AgentAskDecision(ask.key(), "allow")),
                    MenuRow::danger("拒绝", ContextAction::Click(Box::new(C::AgentAskDecision(ask.key(), "deny")))),
                ] }),
            IslandMode::DownloadCard => self.download_panel_rows(target, downloads),
            IslandMode::ActivityCard => detail.map_or_else(Vec::new, |item| {
                let mut rows = vec![];
                if let Some(clicked @ C::OpenQqConversation(_)) = target {
                    rows.push(MenuRow::click("打开对应会话", clicked.clone()));
                } else if matches!(item.kind, ActivityKind::QqNotice | ActivityKind::WeChatAttention) {
                    rows.push(MenuRow::click(if item.kind == ActivityKind::QqNotice { "打开 QQ" } else { "打开微信" }, C::OpenActivitySource));
                }
                if let NoticePayload::Quota(quota) = &item.payload {
                    rows.push(MenuRow::click("查看额度", C::OpenQuotaNotice(item.id.clone(), item.epoch, quota.account_key.clone())));
                }
                if matches!(item.kind, ActivityKind::DiskLowSpace | ActivityKind::Network | ActivityKind::QuotaLow | ActivityKind::QuotaReset) && !item.acknowledged {
                    rows.push(MenuRow::click("知道了", C::AckNotice(item.id.clone(), item.epoch)));
                }
                push_copy(&mut rows, "复制通知摘要", &item.summary);
                rows.push(PanelCommand::Notifications.row("通知设置"));
                rows
            }),
            IslandMode::Drawer => vec![
                PanelCommand::Notifications.row("通知设置"), MenuRow::click("收起活动列表", C::CloseDrawer),
            ],
            _ => vec![],
        }
    }

    fn overview_panel_rows(&self, target: Option<&ClickTarget>, live: &LiveSources) -> Vec<MenuRow> {
        use ClickTarget as C;
        use OverviewSubView as V;
        let sub = match target {
            Some(C::OverviewTimerRow(pomo) | C::Timer(pomo, _)) if self.overview_sub == V::Main =>
                return Self::timer_menu_rows(*pomo, live, true),
            Some(C::OverviewMusicRow) => &V::Music,
            Some(C::OverviewTokenRow) => &V::TodayTokens,
            Some(C::OverviewWeatherRow) => &V::Weather,
            Some(C::OverviewMonitorRow) => &V::Monitor,
            Some(C::OverviewDeviceRow) => &V::Devices,
            Some(C::OverviewMailRow) => return vec![
                MenuRow::click("打开收件箱", C::OverviewMailRow),
                MenuRow::click("邮箱设置", C::MailOpenSettings(None)),
            ],
            Some(clicked @ C::AgentJumpSession(_)) => return vec![
                MenuRow::click("跳转到对应会话", clicked.clone()),
                MenuRow::click("Agent 设置", C::OpenSettingsAgentTab),
            ],
            _ => &self.overview_sub,
        };
        let on_overview = self.overview_sub == V::Main;
        let mut rows = vec![];
        match sub {
            V::Timer(pomo) => rows = Self::timer_menu_rows(*pomo, live, false),
            V::Main => {
                rows.push(PanelCommand::Plugins.row("管理概览插件"));
                if !self.drawer_rows.is_empty() {
                    rows.push(MenuRow::click("查看活动列表", C::ActivityDrawer));
                }
                rows.push(PanelCommand::Notifications.row("通知设置"));
            }
            V::Weather => {
                if on_overview { rows.push(MenuRow::click("查看天气预报", C::OverviewWeatherRow)); }
                rows.push(MenuRow::click("刷新天气", C::WeatherRefresh));
                rows.push(MenuRow::click("天气设置", C::WeatherSettings));
            }
            V::Monitor => {
                if on_overview { rows.push(MenuRow::click("查看性能监控", C::OverviewMonitorRow)); }
                if let Some(clicked @ C::MonitorProcess(_, pids)) = target.filter(|_| !on_overview) {
                    if !pids.is_empty() { rows.push(MenuRow::click("切换到应用窗口", clicked.clone())); }
                }
                if !on_overview && self.monitor_scroll_max > 1.0 {
                    rows.push(MenuRow::click(if self.monitor_scroll > 4.0 { "回到顶部" } else { "查看存储详情" }, C::MonitorToggleStorage));
                }
                rows.push(MenuRow::click("监控设置", C::MonitorSettings));
            }
            V::Devices => {
                if on_overview { rows.push(MenuRow::click("查看设备电量", C::OverviewDeviceRow)); }
                let mut readings = Vec::new();
                if let Some((pct, _)) = self.host_battery { readings.push(format!("本机电池 {pct}%")); }
                for device in live.connected_devices() {
                    readings.push(match device.battery {
                        Some(pct) => format!("{} {pct}%", device.name),
                        None => device.name.clone(),
                    });
                }
                push_copy(&mut rows, "复制设备状态", &readings.join("\n"));
                rows.push(PanelCommand::Plugins.row("管理设备插件"));
            }
            V::TodayTokens => {
                if on_overview { rows.push(MenuRow::click("查看今日用量", C::OverviewTokenRow)); }
                if let Some(clicked @ C::TodayProject(id)) = target {
                    let expanded = self.today_project.as_ref() == Some(id);
                    rows.push(MenuRow::click(if expanded { "收起项目" } else { "展开项目" }, clicked.clone()));
                }
                if let Some(clicked @ C::TodaySession(id)) = target {
                    let expanded = self.today_session.as_ref() == Some(id) && self.today_disclosure.target > 0.0;
                    rows.push(MenuRow::click(if expanded { "收起会话详情" } else { "展开会话详情" }, clicked.clone()));
                }
                rows.push(PanelCommand::RefreshQuota.row("刷新用量"));
                rows.push(MenuRow::click("查看额度与用量", C::WorkspaceTab(3)));
            }
            V::Music => {
                if on_overview { rows.push(MenuRow::click("打开播放详情", C::OverviewMusicRow)); }
                if live.music.active && !live.music_media.busy {
                    for (action, label) in [
                        (MusicAction::Toggle, if live.music.playing { "暂停播放" } else { "继续播放" }),
                        (MusicAction::Previous, "上一曲"), (MusicAction::Next, "下一曲"),
                    ] {
                        if live.music_media.caps.allows(action) { rows.push(MenuRow::click(label, C::MusicTransport(action))); }
                    }
                }
                if rows.len() < 3 {
                    let plugin = if live.music.player == crate::music_controls::Player::Local { "local-lyrics" } else { "netease-lyrics" };
                    rows.push(PanelCommand::Plugin(plugin).row("音乐设置"));
                }
            }
            _ => return rows,
        }
        if !on_overview && rows.len() < 4 { rows.push(MenuRow::click("返回概览", C::OverviewBack)); }
        rows
    }

    fn timer_menu_rows(pomo: bool, live: &LiveSources, open: bool) -> Vec<MenuRow> {
        let t = live.timer_for(pomo);
        let (action, label) = timers::primary(pomo, t);
        let mut rows = Vec::new();
        if open { rows.push(MenuRow::click("打开计时详情", ClickTarget::OverviewTimerRow(pomo))); }
        rows.push(MenuRow::click(label, ClickTarget::Timer(pomo, action)));
        if let Some(t) = t {
            if t.can_skip_break() {
                rows.push(MenuRow::click("跳过休息，开始下一轮", ClickTarget::Timer(true, timers::Action::SkipBreak(t.run))));
            }
            for (seconds, label) in [(60, "加 1 分钟"), (300, "加 5 分钟")] {
                if t.can_extend(seconds) {
                    rows.push(MenuRow::click(label, ClickTarget::Timer(false, timers::Action::Extend(t.run, seconds))));
                }
            }
            rows.push(MenuRow::click(if t.finished { "完成" } else { "结束计时" }, ClickTarget::Timer(pomo, timers::Action::End(t.run))));
        }
        rows.push(MenuRow::click("计时设置", ClickTarget::TimerSettings(pomo)));
        rows
    }

    fn quota_panel_rows(&self, target: Option<&ClickTarget>) -> Vec<MenuRow> {
        use ClickTarget as C;
        let mut rows = vec![];
        if let Some(clicked @ C::QuotaAccount(_)) = target {
            rows.push(MenuRow::click("查看账号详情", clicked.clone()));
        } else if let Some(clicked @ C::QuotaSwitch(_)) = target {
            rows.push(MenuRow::click("切换到此账号", clicked.clone()));
        }
        if self.board_statistics || self.board_account.is_some() {
            rows.push(MenuRow::click("返回额度面板", C::BoardBack));
        } else {
            rows.push(MenuRow::click("查看用量统计", C::BoardStats));
            if rows.len() == 1 {
                rows.push(MenuRow::click(if self.board_rankings { "查看账号额度" } else { "查看用量排行" }, C::BoardMode(!self.board_rankings)));
            }
        }
        rows.push(PanelCommand::RefreshQuota.row("刷新额度与用量"));
        rows.push(MenuRow::click("Agent 设置", C::OpenSettingsAgentTab));
        rows
    }

    fn download_panel_rows(&self, target: Option<&ClickTarget>, downloads: &DownloadStore) -> Vec<MenuRow> {
        use ClickTarget as C;
        let snapshot = downloads.snapshot();
        let mut rows = vec![];
        if let Some(C::DownloadTaskAction(source, id, _) | C::DownloadTaskReveal(source, id)) = target {
            if let Some(task) = snapshot.tasks.iter().find(|task| task.source == *source && task.id == *id) {
                for (action, label) in [("pause", "暂停下载"), ("resume", "继续下载"), ("cancel", "取消下载")] {
                    if !task.unavailable && task.capabilities.iter().any(|cap| cap == action) {
                        let click = C::DownloadTaskAction(source.clone(), id.clone(), action);
                        rows.push(if action == "cancel" {
                            MenuRow::danger(label, ContextAction::Click(Box::new(click)))
                        } else { MenuRow::click(label, click) });
                    }
                }
                if task.path.is_some() { rows.push(MenuRow::click("在文件夹中显示", C::DownloadTaskReveal(source.clone(), id.clone()))); }
                if !task.file_op() { rows.push(MenuRow::click("打开下载来源", C::DownloadOpenManager(source.clone()))); }
                if rows.len() < 3 { push_copy(&mut rows, if task.file_op() { "复制项目名称" } else { "复制下载名称" }, &task.name); }
                return rows;
            }
        }
        if self.download_filter != "all" {
            if !matches!(self.download_filter.as_str(), "shell" | "web") {
                rows.push(MenuRow::click("打开下载来源", C::DownloadOpenManager(self.download_filter.clone())));
            }
            rows.push(MenuRow::click("查看全部来源", C::DownloadFilter("all".into())));
        } else {
            for source in ["edge", "chrome", "quark", "steam"] {
                if snapshot.tasks.iter().any(|task| task.source == source) {
                    let label = match source { "edge" => "查看 Edge 下载", "chrome" => "查看 Chrome 下载", "quark" => "查看夸克下载", _ => "查看 Steam 下载" };
                    rows.push(MenuRow::click(label, C::DownloadFilter(source.into())));
                }
            }
        }
        if rows.len() < 2 { rows.push(PanelCommand::CloseDownload.row("收起任务列表")); }
        rows
    }
}

fn push_copy(rows: &mut Vec<MenuRow>, label: &'static str, text: &str) {
    if !text.trim().is_empty() { rows.push(MenuRow::command(label, ContextAction::Copy(text.into()))); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppHost;
    use crate::window::DualHost;

    fn with_host(test: impl FnOnce(&mut AppHost)) {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ciallo-panel-menus-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let paths = crate::config::DataPaths::for_program(dir.clone(), Some(dir.clone()));
        let mut app = AppHost::with_store(false, ConfigStore::load_from(paths));
        test(&mut app);
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn labels(app: &AppHost, hit: Option<ClickTarget>) -> Vec<&'static str> {
        app.island.context_rows_at(hit.as_ref(), &app.store, &app.quota, &app.clipboard,
            &app.shelf, &app.live, &app.engine, &app.links, &app.hub, &app.downloads, &app.mail)
            .into_iter().map(|r| r.label).collect()
    }

    #[test]
    fn overview_rows_and_subpanels_offer_their_own_commands() {
        use ClickTarget as C;
        use OverviewSubView as V;
        with_host(|app| {
            app.island.mode = IslandMode::Workspace;
            for (target, detail, expected) in [
                (C::OverviewDeviceRow, V::Devices, "管理设备插件"),
                (C::OverviewWeatherRow, V::Weather, "刷新天气"),
                (C::OverviewMonitorRow, V::Monitor, "监控设置"),
                (C::OverviewMusicRow, V::Music, "音乐设置"),
                (C::OverviewTokenRow, V::TodayTokens, "刷新用量"),
            ] {
                app.island.overview_sub = V::Main;
                let row = labels(app, Some(target));
                assert!(row.contains(&expected) && !row.contains(&"返回概览"), "{row:?}");
                app.island.overview_sub = detail;
                let panel = labels(app, None);
                assert!(panel.contains(&expected) && panel.contains(&"返回概览"), "{panel:?}");
                assert!(!panel.contains(&"退出 Ciallo") && !panel.contains(&"展开工作区"));
            }
            app.island.overview_sub = V::Music;
            app.live.music.active = true;
            app.live.music.playing = true;
            app.live.music_media.caps.toggle = true;
            app.live.music_media.caps.next = true;
            app.live.music_media.caps.previous = false;
            let music = labels(app, None);
            assert!(music.contains(&"暂停播放") && music.contains(&"下一曲") && !music.contains(&"上一曲"));
            app.island.active_tab = 3;
            assert!(labels(app, None).contains(&"查看用量统计"));
            assert!(labels(app, Some(C::QuotaAccount("agent".into()))).contains(&"查看账号详情"));
            app.island.board_statistics = true;
            assert!(labels(app, None).contains(&"返回额度面板"));
            app.island.mode = IslandMode::Settings;
            assert!(labels(app, None).is_empty());
        });
    }

    #[test]
    fn drawer_timer_commands_follow_the_selected_run() {
        with_host(|app| {
            for id in ["countdown", "pomodoro"] { app.store.set_plugin_on(id, true); }
            app.live.start_countdown(60, "倒计时");
            app.live.start_pomodoro(25);
            app.tick(0.016, &[]);
            let item = app.engine.get(timers::activity(true)).unwrap().clone();
            app.island.mode = IslandMode::Drawer;
            app.island.drawer_detail = Some(DrawerSelection { item, viewed: true });
            let command = app.island.panel_rows(None, &app.store, &app.live, &app.engine, &app.downloads, &app.hub)
                .into_iter().find(|row| row.label == "暂停计时").unwrap();
            let RowControl::Command(ContextAction::Click(hit)) = command.control else { panic!("missing pause command") };
            let ClickTarget::Timer(pomo, action) = *hit else { panic!("wrong timer command") };
            assert!(pomo);
            app.island.timer_action(pomo, action, &app.store, &mut app.live);
            assert!(app.live.timer_for(true).unwrap().paused);
            assert!(!app.live.timer_for(false).unwrap().paused);
            app.live.start_pomodoro(15);
            app.island.timer_action(pomo, action, &app.store, &mut app.live);
            assert!(!app.live.timer_for(true).unwrap().paused);
        });
    }

    #[test]
    fn collapsed_capsule_side_seat_and_drawer_keep_distinct_commands() {
        use ClickTarget as C;
        with_host(|app| {
            let id = "activity:timer";
            app.store.set_plugin_on("countdown", true);
            app.live.start_countdown(90, "测试");
            app.tick(0.016, &[]);
            let mut surface = skia_safe::surfaces::raster_n32_premul((1, 1)).unwrap();
            app.render_island(surface.canvas(), 1.0);
            assert_eq!(labels(app, Some(C::MainIsland)), ["展开工作区", "打开设置", "刷新状态", "退出 Ciallo"]);
            let side = labels(app, Some(C::SideActivity(id.into())));
            assert_eq!(side, ["打开活动详情", "隐藏活动"]);
            let epoch = app.engine.get(id).unwrap().epoch;
            assert!(app.engine.set_hidden(id, epoch, true));
            app.island.mode = IslandMode::Drawer;
            let hidden = labels(app, Some(C::OpenDrawerItem(id.into(), epoch)));
            assert_eq!(hidden, ["打开活动详情", "恢复显示活动"]);
            assert!(labels(app, Some(C::OpenDrawerItem(id.into(), epoch + 1))).is_empty());
            assert_eq!(labels(app, None), ["通知设置", "收起活动列表"]);
            app.island.mode = IslandMode::FocusTimer;
            assert!(labels(app, None).contains(&"暂停计时"));
            app.live.toggle_timer_pause();
            assert!(labels(app, None).contains(&"继续计时"));

            app.island.mode = IslandMode::Archipelago;
            app.live.start_countdown(60, "另一轮倒计时");
            app.tick(0.016, &[]);
            app.render_island(surface.canvas(), 1.0);
            let new_epoch = app.engine.get(id).unwrap().epoch;
            assert_ne!(new_epoch, epoch);
            for (captured, expected) in [(epoch, IslandMode::Archipelago), (new_epoch, IslandMode::FocusTimer)] {
                app.island.handle_click(C::OpenSideRun(id.into(), captured), &mut app.store, &mut app.quota,
                    &mut app.clipboard, &mut app.shelf, &mut app.live, &mut app.engine, &mut app.links,
                    &mut app.sources, &app.hub, &app.downloads, &mut app.mail);
                assert_eq!(app.island.mode, expected);
            }
        });
    }

    #[test]
    fn download_rows_use_capabilities_reported_by_the_source() {
        use ClickTarget as C;
        with_host(|app| {
            app.downloads.seed_preview_sample();
            app.island.mode = IslandMode::DownloadCard;
            let row = |id: &str| Some(C::DownloadTaskReveal("edge".into(), id.into()));
            let active = labels(app, row("dl-1"));
            assert_eq!(active, ["暂停下载", "取消下载", "打开下载来源"]);
            let done = labels(app, row("dl-2"));
            assert_eq!(done, ["打开下载来源", "复制下载名称"]);
            assert_eq!(labels(app, None), ["查看 Edge 下载", "查看 Steam 下载"]);
        });
    }
}
