#![windows_subsystem = "windows"]

mod activity_engine;
mod activity_sources;
mod system_feedback;
mod messenger;
mod agent_connection;
mod agent_hook_cli;
mod agent_hub;
mod agent_tasks;
mod agent_progress;
mod agent_result;
mod antigravity;
mod archipelago;
mod assets;
mod clipboard_store;
mod config;
mod design;
mod download_store;
mod transfers;
mod file_drop;
mod translation;
mod file_shelf_store;
mod file_shelf_drag;
mod file_shelf_icons;
mod controls;
#[path = "controls/ciallo.rs"]
mod control_widgets;
mod graphics;
use graphics::liquid_optics;
mod frame_data;
mod greeting;
mod general_services;
mod updater;
mod single_instance;
mod shortcuts;
mod hw_sensors;
mod proc_monitor;
mod island_view;
mod jump_native;
mod link_activity;
mod live_sources;
mod weather_api;
mod weather_icons;
mod music_source;
mod music_controls;
mod music_visuals;
mod local_server;
mod mail;
mod mail_rich;
mod mail_store;
mod motion;
mod pet_catalog;
mod pet_sprite;
mod preview;
mod primitives;
mod selectable_text;
mod quota_data;
mod settings_view;
mod sysmon;
mod tasklet_monitor;
mod token_usage;
mod token_prefs;
mod token_statistics_view;
mod account_quota_view;
mod token_zstd;
mod tracked_accounts;
mod tasklet_view;
mod todo;
mod ui;
mod user_plugins;
mod window;

use activity_engine::{ActivityEngine, ArchipelagoLayout};
use activity_sources::ActivitySourcesBridge;
use agent_hub::AgentHub;
use assets::tokens::colors;
use assets::AssetLibrary;
use clipboard_store::ClipboardStore;
use config::ConfigStore;
use download_store::DownloadStore;
use file_shelf_store::FileShelfStore;
use frame_data::FrameData;
use hw_sensors::{HardwareSensors, HardwareSnapshot};
use island_view::{IslandMode, IslandView, OverviewSubView, ISLAND_CANVAS_H, ISLAND_CANVAS_W};
use link_activity::LinkActivityStore;
use live_sources::LiveSources;
use local_server::LocalServerHandle;
use mail_store::MailStore;
use quota_data::QuotaStore;
use skia_safe::{
    gradient_shader, surfaces, AlphaType, Canvas, ColorType, EncodedImageFormat, ImageInfo, Paint,
    Point, Rect, TileMode,
};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use sysmon::SystemMonitor;
use tasklet_view::TaskletView;
use window::{DualHost, HitShape, InputEvent, IslandAlign, TaskbarPlacement};
use windows::Win32::Foundation::HWND;

struct AppHost {
    store: ConfigStore,
    quota: QuotaStore,
    clipboard: ClipboardStore,
    shelf: FileShelfStore,
    live: LiveSources,
    mail: MailStore,
    hw: HardwareSensors,
    hw_snap: HardwareSnapshot,
    engine: ActivityEngine,
    layout: ArchipelagoLayout,
    links: LinkActivityStore,
    sources: ActivitySourcesBridge,
    messenger: Option<messenger::Monitor>,
    hub: AgentHub,
    original_agent_progress: agent_progress::OriginalProgress,
    downloads: DownloadStore,
    transfers: Option<transfers::Monitor>,
    server: LocalServerHandle,
    sysmon: SystemMonitor,
    island: IslandView,
    tasklet: TaskletView,
    last_frame_data: Option<FrameData>,
    next_frame_sample: Instant,
    island_dirty: bool,
    tasklet_dirty: bool,
    reduced_motion: bool,
    island_under: Option<HWND>,
    window_avoid_override: Option<HWND>,
    island_edge_called: bool,
    island_attention: bool,
    pet_overlay: Option<window::pet::Overlay>,
    instance: Option<single_instance::Instance>,
}

impl AppHost {
    fn new(start_http: bool) -> Self {
        Self::with_store(start_http, ConfigStore::load())
    }

    fn with_store(start_http: bool, store: ConfigStore) -> Self {
        if start_http { general_services::sync_network(&store.cfg.mail_settings.net_proxy); }
        let mut quota = QuotaStore::new(store.paths.legacy_multi_data.clone());
        let clipboard = ClipboardStore::load(
            &store.paths.native_dir,
            store.paths.legacy_multi_data.as_deref(),
        );
        let shelf = FileShelfStore::load(
            &store.paths.native_dir,
            store.paths.legacy_multi_data.as_deref(),
        );
        let w_city = store
            .cfg
            .plugins
            .get("weather")
            .and_then(|p| p.city.as_deref())
            .unwrap_or("昆明");
        let w_at = store
            .cfg
            .plugins
            .get("weather")
            .and_then(|p| p.at.as_deref())
            .unwrap_or("25.0389,102.7183");
        let hw = HardwareSensors::start(store.paths.legacy_multi_data.clone());
        let hw_snap = hw.snapshot();

        let links = LinkActivityStore::new(&store.paths.native_dir);
        let mut engine = ActivityEngine::new();
        let mut sources = ActivitySourcesBridge::new();
        let sysmon = SystemMonitor::new();
        let port = local_server::resolve_port(&store.paths.native_dir);
        let hub = AgentHub::new(port);
        let original_agent_progress = agent_progress::OriginalProgress::default();
        if start_http {
            if let Some(path) = store.paths.legacy_multi_data.as_deref() {
                original_agent_progress.watch(path, port);
            }
        }
        let downloads = DownloadStore::new();
        let transfers = start_http.then(|| transfers::Monitor::start(&store.paths.program_dir, &store.cfg, &downloads));
        let server = if start_http {
            local_server::start(port, hub.clone(), downloads.clone(), hw.clone())
        } else {
            LocalServerHandle {
                port,
                bound: false,
                quit_flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                tasklet_agent_visible: Default::default(),
            }
        };

        let mail = MailStore::new(start_http.then(|| mail::MailEngine::start(&store, port)));
        hub.set_listener_ready(server.bound);
        if start_http && server.bound {
            agent_connection::repair_stale_hooks(server.port);
        }
        quota.configure_reader(server.bound.then(|| (store.paths.native_dir.clone(), port)), quota_enabled(&store));
        quota.configure_tokens(&store);

        if start_http { let _ = std::fs::create_dir_all(&store.paths.user_plugins); }
        let mut live = LiveSources::new(&store.paths, start_http, &store.cfg.pet, w_city, w_at);
        live.configure_music(music_source::MusicPrefs::from_config(&store));
        live.configure_devices(start_http && store.plugin_on("device-battery"));
        live.set_weather_enabled(start_http && store.plugin_on("weather"));
        let messenger = start_http.then(|| messenger::start(store.cfg.qq_notifications));
        if start_http { sources.start_feedback(); }

        // 启动首帧登记基线，绝不回放旧状态
        sources.sync(&store.cfg, &sysmon, &live, &mut engine);
        sources.sync_timer(&live, &mut engine, &store.cfg, 0.0, None, [false; 2]);
        sources.sync_agent_and_downloads(&hub, &quota.usage.receipt_rounds, &downloads, &mut engine, 0.0, false);
        sources.sync_quota(&quota, &store.cfg, &hub, &mut engine);
        sources.sync_hardware_warnings(&hw_snap, &mut engine);
        sources.sync_todos(&mut engine, &store.cfg, &store.todos, todo::now_ms());
        let layout = engine.tick(0.0, false, false, false, false);

        let assets = AssetLibrary::load();
        let main_w = store.main_island_width_dip();
        let mut island = IslandView::new(assets.clone(), main_w);
        island.set_process_icons(hw.icon_cache());
        island.sync_compact_widget(&store, &quota, &live, &engine);
        island.snap_mode(IslandMode::Archipelago, main_w);
        island.sync_monitor_geometry(&store, &sysmon, &hw_snap, main_w);
        island.sync_todo_geometry(&store, main_w);
        island.sync_timer_geometry(&store, &live, main_w);
        let tasklet = TaskletView::new(assets);
        Self {
            store,
            quota,
            clipboard,
            shelf,
            live,
            mail,
            hw,
            hw_snap,
            engine,
            layout,
            links,
            sources,
            messenger,
            hub,
            original_agent_progress,
            downloads,
            transfers,
            server,
            sysmon,
            island,
            tasklet,
            last_frame_data: None,
            next_frame_sample: Instant::now(),
            island_dirty: true,
            tasklet_dirty: true,
            reduced_motion: false,
            island_under: None,
            window_avoid_override: None,
            island_edge_called: false,
            island_attention: false,
            pet_overlay: None,
            instance: None,
        }
    }

    fn handle_todo_request(&mut self) {
        if self.instance.as_ref().is_some_and(single_instance::Instance::take_open_todo)
            && self.store.cfg.todo_overview_visible()
        {
            let width = self.store.main_island_width_dip();
            self.island.sync_todo_geometry(&self.store, width);
            self.island.select_tab(0);
            self.island.open_todo(&self.store, width);
            self.island.snap_mode(IslandMode::Workspace, width);
            self.island_dirty = true;
        }
    }

    fn export_preview(&mut self, out_dir: &Path) {
        let _ = std::fs::create_dir_all(out_dir);
        let scale = 2.0_f32;
        let main_w = self.store.main_island_width_dip();

        // 等待 2.5s 让 PDH GPU 计数器完成两次采样，拿到真实 GPU 占用
        std::thread::sleep(std::time::Duration::from_millis(2600));
        self.hw_snap = self.hw.snapshot();
        if self.hw_snap.gpu_pct.is_none() {
            self.hw_snap.gpu_pct = Some(18);
        }

        let draw_bg = |canvas: &Canvas, w: f32, h: f32| {
            let mut bg = Paint::default();
            bg.set_shader(gradient_shader::linear(
                (Point::new(0.0, 0.0), Point::new(w, h)),
                [
                    colors::rgb(0x1b, 0x22, 0x34),
                    colors::rgb(0x36, 0x2b, 0x4b),
                    colors::rgb(0x23, 0x36, 0x46),
                ]
                .as_ref(),
                Some([0.0_f32, 0.5, 1.0].as_ref()),
                TileMode::Clamp,
                None,
                None,
            ));
            canvas.draw_rect(Rect::from_xywh(0.0, 0.0, w, h), &bg);
        };

        // 1. 原生邮件收件箱预览
        {
            let lw = 640.0_f32;
            let lh = 464.0_f32;
            let info = ImageInfo::new(
                ((lw * scale) as i32, (lh * scale) as i32),
                ColorType::RGBA8888,
                AlphaType::Premul,
                None,
            );
            let mut surf = surfaces::raster(&info, None, None).unwrap();
            self.island.overview_sub = OverviewSubView::MailInbox;
            self.island.snap_mode(IslandMode::Workspace, main_w);
            {
                let c = surf.canvas();
                draw_bg(c, lw * scale, lh * scale);
                c.save();
                c.scale((scale, scale));
                c.translate(((lw - ISLAND_CANVAS_W) * 0.5, 8.0));
                self.island.render(
                    c,
                    scale,
                    &self.store,
                    &self.sysmon,
                    &self.quota,
                    &self.clipboard,
                    &self.shelf,
                    &self.live,
                    &self.engine,
                    &self.layout,
                    &self.links,
                    &self.hub,
                    &self.downloads,
                    &self.mail,
                    &self.hw_snap,
                );
                c.restore();
            }
            if let Some(data) = surf
                .image_snapshot()
                .encode(None, EncodedImageFormat::PNG, 100)
            {
                let _ = std::fs::write(out_dir.join("01_m5_mail_inbox.png"), data.as_bytes());
            }
        }

        // 2. M5 主岛新邮件验证码一键复制提示
        {
            let lw = 420.0_f32;
            let lh = 84.0_f32;
            let info = ImageInfo::new(
                ((lw * scale) as i32, (lh * scale) as i32),
                ColorType::RGBA8888,
                AlphaType::Premul,
                None,
            );
            let mut surf = surfaces::raster(&info, None, None).unwrap();
            self.mail.seed_preview_otp();
            self.island.snap_mode(IslandMode::Archipelago, 240.0);
            {
                let c = surf.canvas();
                draw_bg(c, lw * scale, lh * scale);
                c.save();
                c.scale((scale, scale));
                c.translate(((lw - ISLAND_CANVAS_W) * 0.5, 10.0));
                self.island.render(
                    c,
                    scale,
                    &self.store,
                    &self.sysmon,
                    &self.quota,
                    &self.clipboard,
                    &self.shelf,
                    &self.live,
                    &self.engine,
                    &self.layout,
                    &self.links,
                    &self.hub,
                    &self.downloads,
                    &self.mail,
                    &self.hw_snap,
                );
                c.restore();
            }
            if let Some(data) = surf
                .image_snapshot()
                .encode(None, EncodedImageFormat::PNG, 100)
            {
                let _ = std::fs::write(out_dir.join("02_m5_main_otp_banner.png"), data.as_bytes());
            }
        }

        // 3. M5 任务栏胶囊（完整对齐截图 3：头像 + CPU + MEM + GPU + 天气 + Codex 额度）
        {
            let lw = 460.0_f32;
            let lh = 84.0_f32;
            let info = ImageInfo::new(
                ((lw * scale) as i32, (lh * scale) as i32),
                ColorType::RGBA8888,
                AlphaType::Premul,
                None,
            );
            let mut surf = surfaces::raster(&info, None, None).unwrap();
            self.tasklet.set_placement(TaskbarPlacement {
                canvas_pos: (0, 0),
                canvas_size: (lw as u32, lh as u32),
                logical_w: lw,
                logical_h: lh,
                bar_h_dip: 48.0,
                available_dip: 448.0,
                dpi_scale: scale,
            });
            self.store.cfg.tasklet_width = 440.0;
            self.store.cfg.monitor.cpu = true;
            self.store.cfg.monitor.mem = true;
            self.store.cfg.monitor.gpu = true;
            self.store.cfg.monitor.net = false;
            self.tasklet.tick(0.016, &self.store.cfg, &self.quota, false);
            {
                let c = surf.canvas();
                draw_bg(c, lw * scale, lh * scale);
                c.save();
                c.scale((scale, scale));
                c.translate((12.0, -14.0));
                self.tasklet.render(
                    c,
                    scale,
                    &self.store.cfg,
                    &self.sysmon,
                    &self.quota,
                    &self.live,
                    &self.hub,
                    &self.hw_snap,
                );
                c.restore();
            }
            if let Some(data) = surf
                .image_snapshot()
                .encode(None, EncodedImageFormat::PNG, 100)
            {
                let _ = std::fs::write(out_dir.join("03_m5_tasklet_with_gpu.png"), data.as_bytes());
            }
        }
    }
}

impl DualHost for AppHost {
    fn island_logical_size(&self) -> (f32, f32) {
        (ISLAND_CANVAS_W, ISLAND_CANVAS_H)
    }

    fn island_align(&self) -> IslandAlign {
        IslandAlign::from_str(&self.store.cfg.island_pos)
    }

    fn sync_island_viewport(&mut self, bounds: (f32, f32)) {
        self.island_dirty |= self.island.set_viewport(bounds);
    }

    fn sync_island_focus(&mut self, focused: bool) {
        self.island.set_window_focus(focused && self.island_visible());
    }

    fn island_visibility(&self) -> motion::IslandVisibility {
        use motion::IslandVisibility::*;
        if self.store.cfg.hide_in_fullscreen && self.sysmon.is_fullscreen { return Offscreen; }
        let covered = self.store.cfg.island_hide_under
            && self.island_under.is_some() && self.island_under != self.window_avoid_override;
        if (self.store.cfg.island_hidden || covered) && !self.island_edge_called && self.pet_overlay.is_none()
            && !self.island_attention && self.island.can_avoid_window() { Edge } else { Shown }
    }

    fn island_stow_bounds(&self) -> Rect { self.island.stow_bounds(self.store.main_island_width_dip()) }

    fn sync_island_stow(&mut self, under: Option<HWND>, called: bool) {
        self.island_under = under;
        self.island_edge_called = called;
        if self.window_avoid_override != under { self.window_avoid_override = None; }
    }

    fn island_shell_radius(&self) -> f32 { self.island.shell_radius() }

    fn menu_assets(&self) -> std::rc::Rc<AssetLibrary> { self.island.assets() }

    fn menu_island_hidden(&self) -> bool {
        self.store.cfg.island_hidden || self.island_visibility() == motion::IslandVisibility::Edge
    }

    fn menu_action(&mut self, action: window::menu::Action) {
        use window::menu::Action;
        match action {
            Action::OpenAppearance => {
                self.island.settings.open_appearance();
                self.island.set_mode(IslandMode::Settings, self.store.main_island_width_dip());
                self.island_dirty = true;
                return;
            }
            Action::ShowIsland(show) => {
                self.store.cfg.island_hidden = !show;
                self.island_edge_called = false;
                self.window_avoid_override = show.then_some(self.island_under).flatten();
                if !show { self.island.set_mode(IslandMode::Archipelago, self.store.main_island_width_dip()); }
            }
            Action::ToggleTasklet => self.store.cfg.tasklet_enabled = !self.store.cfg.tasklet_enabled,
            Action::ToggleAvoidance => {
                self.store.cfg.island_hide_under = !self.store.cfg.island_hide_under;
                self.window_avoid_override = None;
            }
            Action::ToggleFullscreen => self.store.cfg.hide_in_fullscreen = !self.store.cfg.hide_in_fullscreen,
            Action::ToggleDnd => self.store.cfg.dnd = !self.store.cfg.dnd,
            Action::ToggleSound => self.store.cfg.sound = !self.store.cfg.sound,
            Action::Quit => {
                self.island.quit_requested = true;
                return;
            }
            _ => return,
        }
        self.store.save();
        self.island_dirty = true;
        self.tasklet_dirty = true;
    }

    fn pet_config(&self) -> &config::AppConfig { &self.store.cfg }

    fn glass_profiles(&self) -> config::GlassConfigTable {
        let mut profiles = self.store.cfg.glass_config();
        if self.island.mode == IslandMode::Settings {
            self.island.settings.preview_glass_profiles(&self.store.cfg, &mut profiles);
        }
        profiles
    }

    fn pet_avatar_rect(&self) -> Option<Rect> { self.island.pet_avatar_rect() }
    fn pet_avatar_at(&self, x: f32, y: f32) -> Option<Rect> { self.island.pet_avatar_at(x, y) }

    fn pet_home_rect(&self) -> Rect { self.island.pet_home_rect() }

    fn pet_sheet(&self) -> Option<&pet_sprite::Sheet> { self.live.desktop_pet.as_ref() }

    fn pet_sync_sheet(&mut self, active: bool) { self.live.sync_pet_sheet(active); }

    fn pet_signals(&self) -> window::pet::Signals {
        use agent_hub::SessionPhase;
        use pet_sprite::Clip;
        let summary = self.hub.summary();
        let progress = agent_progress::display_progress(&summary, self.island.original_progress(), &self.quota.usage);
        let result = summary.unseen_results.iter().filter_map(|session| {
            let clip = if session.phase == SessionPhase::Error { Clip::Failed } else { Clip::Wave };
            Some((session, session.result_at?, clip))
        }).max_by_key(|(_, stamp, _)| *stamp);
        let mood = if summary.top_ask.is_some() || summary.waiting_count > 0
            || progress.as_ref().is_some_and(|row| row.waiting) { Clip::Waiting }
            else if progress.is_some() { Clip::Running }
            else { Clip::Idle };
        let target = summary.top_ask.as_ref().map(|ask| ask.session_id.clone())
            .or(summary.primary_session_id).or_else(|| result.map(|(session, _, _)| session.id.clone()));
        window::pet::Signals { mood, target,
            result: result.map(|(session, stamp, clip)| (session.id.clone(), stamp, clip)) }
    }

    fn pet_action(&mut self, action: window::pet::Action) {
        use window::pet::Action;
        match action {
            Action::SetOut(out) => self.store.cfg.out = out,
            Action::SavePosition(x, y) => {
                if self.store.cfg.x == Some(x) && self.store.cfg.y == Some(y) { return; }
                self.store.cfg.x = Some(x);
                self.store.cfg.y = Some(y);
                self.store.save();
                return;
            }
            Action::Scale(index) => self.store.cfg.scale = pet_sprite::SCALES[index],
            Action::ToggleWalk => self.store.cfg.walk = !self.store.cfg.walk,
            Action::ToggleLook => self.store.cfg.look = !self.store.cfg.look,
            Action::OpenSettings => {
                self.island.settings.open_pet_settings();
                self.island.set_mode(IslandMode::Settings, self.store.main_island_width_dip());
                self.island_dirty = true;
                return;
            }
            Action::JumpTo(session) => { self.hub.jump_to_session(&session); return; }
        }
        self.store.save();
        self.island_dirty = true;
    }

    fn pet_overlay(&mut self, overlay: Option<window::pet::Overlay>) {
        if self.pet_overlay != overlay {
            self.pet_overlay = overlay;
            self.island_dirty = true;
        }
    }

    fn tasklet_visible(&self) -> bool {
        self.store.cfg.tasklet_enabled
            && !(self.store.cfg.hide_in_fullscreen && self.sysmon.is_fullscreen)
    }

    fn tasklet_fullscreen_transition(&self) -> bool {
        self.store.cfg.hide_in_fullscreen && self.sysmon.is_fullscreen
    }

    fn tasklet_max_width(&self) -> f32 {
        self.store.cfg.tasklet_width
    }

    fn on_island_input(&mut self, event: InputEvent) {
        if let InputEvent::GlobalShortcut(action) = event {
            let approval = matches!(action, shortcuts::Action::Approve | shortcuts::Action::Deny);
            let fullscreen = self.store.cfg.hide_in_fullscreen && self.sysmon.is_fullscreen;
            if self.recording_shortcut() || !self.store.cfg.shortcuts.shortcuts_enabled
                || (approval && self.store.cfg.dnd) || (fullscreen && action != shortcuts::Action::Stay) { return; }
            if self.store.cfg.island_hidden && matches!(action, shortcuts::Action::Island | shortcuts::Action::Clipboard) {
                self.menu_action(window::menu::Action::ShowIsland(true));
            }
        }
        self.island_dirty = true;
        if self.island.mode == IslandMode::Settings && matches!(event, InputEvent::MouseUp(..)) {
            self.tasklet_dirty = true;
        }
        let token_settings_click = self.island.mode == IslandMode::Settings && matches!(event, InputEvent::MouseUp(..));
        self.island.on_input(
            event,
            &mut self.store,
            &mut self.quota,
            &mut self.clipboard,
            &mut self.shelf,
            &mut self.live,
            &mut self.engine,
            &mut self.links,
            &mut self.sources,
            &self.hub,
            &self.downloads,
            &mut self.mail,
        );
        if token_settings_click { self.quota.configure_tokens(&self.store); }
    }

    fn on_tasklet_input(&mut self, event: InputEvent) {
        if matches!(event, InputEvent::MouseUp(..) | InputEvent::MouseWheel(_) | InputEvent::KeyEscape) {
            self.tasklet_dirty = true;
        }
        if self.tasklet.scrollbar_under_input(&event) { self.tasklet_dirty = true; }
        self.tasklet.on_input(event, &self.quota, &self.hub);
        if let Some(pomodoro) = self.tasklet.take_timer_detail() {
            if self.store.plugin_on(if pomodoro { "pomodoro" } else { "countdown" }) {
                self.island.open_timer(pomodoro, self.store.main_island_width_dip());
                self.island_dirty = true;
            }
        }
    }

    fn sync_tasklet_placement(&mut self, placement: TaskbarPlacement) {
        self.tasklet_dirty |= self.tasklet.set_placement(placement);
    }

    fn sync_tasklet_global_cursor(&mut self, local_pos: Option<(f32, f32)>) {
        self.tasklet.set_global_cursor(local_pos);
    }

    fn tick(&mut self, dt: f32, own_hwnds: &[HWND]) {
        self.handle_todo_request();
        self.hw.set_process_sampling(self.island.monitor_detail_visible());
        self.hw_snap = self.hw.snapshot();
        self.sysmon.disk_read_bps = self.hw_snap.disk_read_bps;
        self.sysmon.disk_write_bps = self.hw_snap.disk_write_bps;
        self.sysmon.poll_if_due(own_hwnds, self.hw_snap.gpu_pct);
        self.quota.set_enabled(quota_enabled(&self.store));
        self.quota.poll_if_due(self.hub.antigravity_running());
        self.clipboard.observe_foreground(own_hwnds);
        self.island_dirty |= self.clipboard.tick(dt);
        self.island_dirty |= self.shelf.tick(dt) && self.island.shelf_feedback_visible();
        self.live.configure_music(music_source::MusicPrefs::from_config(&self.store));
        self.live.configure_devices(self.store.plugin_on("device-battery"));
        if let Some(weather) = self.store.cfg.plugins.get("weather") {
            self.live.configure_weather(weather.city.as_deref().unwrap_or(""), weather.at.as_deref().unwrap_or(""));
        }
        for (focus, id) in [(true, "pomodoro"), (false, "countdown")] {
            if self.live.timer_for(focus).is_some() && !self.store.plugin_on(id) {
                self.live.cancel_timer_for(focus);
            }
        }
        self.live.tick(dt);
        if messenger::poll_authorization() && !self.store.cfg.qq_notifications {
            self.store.cfg.qq_notifications = true;
            self.store.save();
        }
        messenger::configure(self.store.cfg.qq_notifications);
        if self.store.refresh_mail() {
            general_services::sync_network(&self.store.cfg.mail_settings.net_proxy);
            self.island_dirty = true;
        }
        if let Some(mail) = self.mail.engine() {
            mail.set_language(&self.store.cfg.lang);
        }
        self.mail.tick(dt);
        self.island_dirty |= self.island.poll_mail_read();
        self.live.mail_unread = self.mail.unread_count;
        let fullscreen_hidden = self.store.cfg.hide_in_fullscreen && self.sysmon.is_fullscreen;
        // 手动关闭/隐藏主岛时不接管审批；窗口避让自动隐藏时仍接管并自动弹出完整审批卡
        self.hub.set_approval_visible(
            !self.store.cfg.dnd && !fullscreen_hidden && (!self.store.cfg.island_hidden || self.island_edge_called),
        );
        self.hub.sync_codex_delegated(&self.quota.usage.codex_delegated);
        if let Some(exe) = self.hub.tick().filter(|_| self.messenger.is_some()) {
            messenger::foreground(messenger::Foreground::from_exe(&exe));
        }
        self.hub.observe_desktop_results(&self.quota.usage.desktop_results);
        self.hub.observe_desktop_aborts(&self.quota.usage.desktop_aborts);
        self.hub.observe_questions(&self.quota.usage.desktop_questions);

        self.island.sync_quota_height(&self.store, &self.quota);
        let busy = self.island.is_busy();
        self.links.tick(dt, self.island.mode == IslandMode::LinkCard);
        if !self.store.cfg.clipboard_links { self.links.banner = None; }
        self.sources
            .sync(&self.store.cfg, &self.sysmon, &self.live, &mut self.engine);
        self.sources.sync_shelf(self.shelf.entries.len(), &mut self.engine);
        let viewing_timer = [(true, "activity:pomodoro"), (false, "activity:timer")]
            .into_iter().find_map(|(focus, id)| self.island.viewing_timer(focus).then_some(id));
        self.sources.sync_timer(&self.live, &mut self.engine, &self.store.cfg, dt, viewing_timer,
            self.island.pinned_timers(&self.store.cfg));
        let suppressed = (self.store.cfg.hide_in_fullscreen && self.sysmon.is_fullscreen)
            || self.store.cfg.dnd;
        let has_special_banner = self.links.banner.is_some() || self.mail.active_otp.is_some();
        if let Some(monitor) = &self.transfers { monitor.configure(&self.store.cfg); }
        self.sources.transfer_policy(&self.store.cfg, busy || has_special_banner, suppressed);
        self.island.finish_viewed_notice(&mut self.engine, &mut self.sources, &self.hub);
        self.sources.sync_agent_and_downloads(&self.hub, &self.quota.usage.receipt_rounds, &self.downloads, &mut self.engine, dt,
            self.island.viewing(IslandMode::DownloadCard));
        self.sources.sync_quota(&self.quota, &self.store.cfg, &self.hub, &mut self.engine);
        self.island.finish_viewed_quota(&mut self.engine);
        self.sources
            .sync_hardware_warnings(&self.hw_snap, &mut self.engine);
        self.sources.sync_feedback(&mut self.engine);
        self.sources.sync_messages(&mut self.engine, &self.store.cfg);
        self.sources.sync_mail(&mut self.engine, &mut self.mail, &self.store.cfg);
        let todo_now = todo::now_ms();
        if Instant::now() >= self.next_frame_sample {
            self.store.clean_todos(todo_now);
        }
        self.sources.sync_todos(&mut self.engine, &self.store.cfg, &self.store.todos, todo_now);
        self.engine.set_todo_preview_blocked(self.island.awaiting_home_arrival());
        self.engine.set_notice_policy(self.store.cfg.hold, self.store.cfg.sound && !suppressed && !self.sysmon.is_fullscreen);
        let layout = self.engine.tick(dt, busy, has_special_banner, suppressed, self.island.holds_seats());
        self.island_dirty |= self.layout != layout;
        self.layout = layout;
        let dt = dt.clamp(0.001, 0.05);

        self.island_dirty |= self.island.tick(
            dt,
            &self.store,
            &mut self.clipboard,
            &mut self.shelf,
            &self.live,
            &self.quota,
            &self.engine,
            &self.links,
            &self.hub,
            &self.mail,
            self.reduced_motion,
            &self.layout,
            &self.sources.ended_charges,
            suppressed,
            &self.sysmon,
            &self.hw_snap,
        );
        let original_progress = self.original_agent_progress.snapshot();
        // 手动隐藏主岛（island_hidden）时不自动弹出；仅在自动避让（island_hide_under）且确有主岛可见内容时唤醒
        let old_attention = self.island_attention;
        self.island_attention = !self.store.cfg.island_hidden && self.store.cfg.island_hide_under && {
            let music = &self.live.music;
            !self.layout.active_warnings.is_empty()
                || self.hub.has_pending_ask()
                || (self.island.music_compact_visible() && music.player == music_controls::Player::Local
                    && music.compact_available() && !music.current_lyric.trim().is_empty())
        };
        if self.island_attention != old_attention {
            self.island_dirty = true;
        }
        let island_visible = self.island_visible();
        if !self.reduced_motion {
            self.island_dirty |= island_visible && self.island.countdown_animating();
            self.tasklet_dirty |= self.tasklet_visible() && self.tasklet.countdown_art.animating();
        }
        let compact_music = island_visible && self.island.music_compact_visible();
        let detail_music = island_visible && self.island.music_detail_visible();
        let artwork_visible = compact_music || island_visible && self.island.music_artwork_visible();
        self.island_dirty |= self.live.tick_music_media(artwork_visible, detail_music) && artwork_visible;
        let music = &self.live.music;
        let tint = &self.store.cfg.music_tint;
        let accent = tint.accent(self.live.music_media.artwork());
        let sample = self.live.music_meter.tick(compact_music && music.playing && !self.reduced_motion);
        let sample = if self.sources.audio_muted() { [0.0; 5] } else { sample };
        let visual_change = self.live.music_visuals.tick(sample, accent, tint, dt, music.playing,
            music.player == music_controls::Player::Local, compact_music, self.reduced_motion);
        self.island_dirty |= compact_music && (visual_change || music.playing && (!self.reduced_motion || !music.words.is_empty()));
        self.island_dirty |= self.island.sync_original_progress(original_progress.clone());
        self.tasklet_dirty |= self.tasklet.sync_original_progress(original_progress);
        self.tasklet_dirty |= self.tasklet.tick(dt, &self.store.cfg, &self.quota, self.reduced_motion);

        let now = Instant::now();
        if now >= self.next_frame_sample {
            self.next_frame_sample = now + Duration::from_millis(60);
            let current = FrameData::capture(self);
            let (island, tasklet) = current.changed(self.last_frame_data.as_ref());
            self.island_dirty |= island;
            self.tasklet_dirty |= tasklet;
            self.last_frame_data = Some(current);
        }
    }

    fn sync_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.island_dirty = true;
            self.tasklet_dirty = true;
        }
    }

    fn shortcut_settings(&self) -> &shortcuts::Settings {
        &self.store.cfg.shortcuts
    }

    fn recording_shortcut(&self) -> bool {
        self.island.mode == IslandMode::Settings && self.island.settings.recording_shortcut()
    }

    fn shortcut_status(&mut self, occupied: u8) {
        self.island_dirty |= self.island.settings.shortcut_status(occupied);
    }

    fn take_redraw(&mut self) -> (bool, bool) {
        (std::mem::take(&mut self.island_dirty), std::mem::take(&mut self.tasklet_dirty))
    }

    fn render_island(&mut self, canvas: &Canvas, dpi_scale: f32) {
        self.island.render(
            canvas,
            dpi_scale,
            &self.store,
            &self.sysmon,
            &self.quota,
            &self.clipboard,
            &self.shelf,
            &self.live,
            &self.engine,
            &self.layout,
            &self.links,
            &self.hub,
            &self.downloads,
            &self.mail,
            &self.hw_snap,
        );
        if let Some(overlay) = self.pet_overlay { overlay.draw(canvas, self.pet_sheet()); }
    }

    fn render_tasklet(&mut self, canvas: &Canvas, dpi_scale: f32) {
        self.tasklet.render(
            canvas,
            dpi_scale,
            &self.store.cfg,
            &self.sysmon,
            &self.quota,
            &self.live,
            &self.hub,
            &self.hw_snap,
        );
    }

    fn tasklet_presented(&self, window_visible: bool) {
        self.server.tasklet_agent_visible.store(
            window_visible && self.tasklet.agent_progress_visible(),
            Ordering::Relaxed,
        );
    }

    fn island_hits(&self) -> &[HitShape] {
        self.island.hit_shapes()
    }

    fn island_cursor(&self) -> window::PointerIcon {
        self.island.pointer_icon()
    }

    fn island_dismisses_on_outside_click(&self) -> bool { self.island.dismisses_on_outside_click() }
    fn island_notice_preview_hits(&self) -> Vec<HitShape> { self.island.notice_preview_hits() }
    fn take_notice_focus_request(&mut self) -> bool { self.island.take_notice_focus_request() }

    fn island_ime_anchor(&self) -> Option<(f32, f32)> {
        self.island.ime_anchor()
    }

    fn island_drop_targets(&self) -> &window::FileDropTargets {
        self.island.file_drop_targets()
    }

    fn wants_pointer_capture(&self) -> bool { self.island.wants_pointer_capture() }
    fn tasklet_pointer_capture(&self) -> bool { self.tasklet.dragging_scrollbar() }
    fn tasklet_popup_above(&self) -> Option<f32> { self.tasklet.popup_above() }
    fn liquid_control_optics(&self) -> bool {
        self.store.cfg.control_optics(self.reduced_motion) && self.island.optics_stable()
    }

    fn clear_hold_active(&self) -> bool { self.island.clear_hold_active() }

    fn shelf_drag_return(&mut self, over: bool) { self.island.shelf_drag_return(over); }

    fn take_shelf_drag(&mut self) -> Option<(Vec<String>, HitShape)> {
        self.island.take_shelf_drag()
    }

    fn tasklet_hits(&self) -> &[HitShape] {
        self.tasklet.hit_shapes()
    }

    fn tasklet_hand(&self) -> bool {
        self.tasklet.cursor_is_hand()
    }

    fn should_quit(&self) -> bool {
        updater::restarting() || self.island.quit_requested || self.server.quit_flag.load(Ordering::Relaxed)
    }
}

fn quota_enabled(store: &ConfigStore) -> bool {
    store.plugin_on("codex-quota")
        || store.cfg.tasklet_enabled && !store.cfg.tasklet_quota_agents.is_empty()
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let log_path = config::DataPaths::discover().log_path("crash.log");
        let _ = std::fs::write(&log_path, format!("PANIC: {info}\n"));
    }));

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == agent_connection::HOOK_FLAG) {
        let Some(client) = args.get(2).and_then(|value| agent_connection::Client::by_id(value)) else { return };
        if let Some(port) = args.get(3).and_then(|arg| arg.parse::<u16>().ok()).filter(|port| *port >= 1024) {
            agent_hook_cli::forward(client, port, args.get(4).map(String::as_str));
        }
        return;
    }

    if args.get(1).is_some_and(|arg| arg == "--design-baseline-preview") {
        let Some(out) = args.get(2) else {
            eprintln!("usage: Ciallo --design-baseline-preview <output-directory>");
            std::process::exit(2);
        };
        if let Err(error) = preview::export_design_baseline(Path::new(out)) {
            eprintln!("design baseline preview: {error}");
            std::process::exit(1);
        }
        return;
    }
    let is_preview = args.len() >= 3 && args[1] == "--preview";
    let foundation_preview = args.len() >= 3 && args[1] == "--foundation-preview";
    let group_preview = args.len() >= 3 && args[1] == "--archipelago-preview";
    let transfers_preview = args.len() >= 3 && args[1] == "--transfers-preview";
    let drawer_preview = args.len() >= 3 && args[1] == "--drawer-preview";
    let agent_preview = args.len() >= 3 && args[1] == "--agent-preview";
    let monitor_preview = args.len() >= 3 && args[1] == "--token-monitor-preview";
    let notifications_preview = args.len() >= 3 && args[1] == "--notifications-preview";
    let feature_preview = args.len() >= 3 && args[1] == "--features-preview";
    let mail_preview = args.len() >= 3 && args[1] == "--mail-preview";
    let power_weather_preview = args.len() >= 3 && args[1] == "--power-weather-preview";
    let weather_location_preview = args.len() >= 3 && args[1] == "--weather-location-preview";
    let performance_preview = args.len() >= 3 && args[1] == "--performance-monitor-preview";
    let greeting_preview = args.len() >= 3 && args[1] == "--greeting-preview";
    let general_preview = args.len() >= 3 && args[1] == "--general-preview";
    let pet_preview = args.len() >= 3 && args[1] == "--pet-preview";
    let todo_preview = args.len() >= 3 && args[1] == "--todo-preview";
    let preview_only = is_preview || foundation_preview || group_preview || drawer_preview || transfers_preview
        || agent_preview || feature_preview || monitor_preview || notifications_preview
        || mail_preview || power_weather_preview || performance_preview || weather_location_preview
        || greeting_preview || general_preview || pet_preview || todo_preview;
    // Claim before OLE, profile IO, hooks, HTTP listeners, tray icons or windows.
    let instance = if preview_only {
        None
    } else {
        let open_todo = args.get(1).is_some_and(|arg| arg == "--open-todo");
        match single_instance::Instance::claim(open_todo) {
            Ok(Some(owner)) => Some(owner),
            Ok(None) => return,
            Err(err) => {
                let log = config::DataPaths::discover().log_path("startup.log");
                let _ = std::fs::write(log, format!("Unable to claim Ciallo desktop instance: {err}\n"));
                return;
            }
        }
    };
    // The window thread owns OLE for the lifetime of the overlay and its drop target.
    let _ole = file_drop::OleApartment::enter().inspect_err(|error|
        file_drop::log_failure("UI OleInitialize (STA)", error)).ok();
    if todo_preview {
        if let Err(error) = preview::export_todo(Path::new(&args[2])) {
            eprintln!("todo preview: {error}");
            std::process::exit(1);
        }
        return;
    }
    let mut host = AppHost::new(!preview_only);
    if transfers_preview {
        let out = Path::new(&args[2]);
        if let Err(error) = preview::export_transfers(&mut host, out) {
            let _ = std::fs::write(out.join("preview-error.txt"), error.to_string());
            std::process::exit(1);
        }
        return;
    }
    host.instance = instance;
    if pet_preview {
        preview::export_pet(&mut host, Path::new(&args[2])).expect("save desktop pet previews");
        return;
    }
    if general_preview {
        preview::export_general(&mut host, Path::new(&args[2])).expect("save general settings previews");
        return;
    }
    if greeting_preview {
        preview::export_greeting(&mut host, Path::new(&args[2])).expect("save greeting previews");
        return;
    }
    if performance_preview {
        preview::export_performance_monitor(&mut host, Path::new(&args[2])).expect("save performance monitor previews");
        return;
    }
    if weather_location_preview {
        preview::export_weather_location(&mut host, Path::new(&args[2])).expect("save weather location previews");
        return;
    }
    if power_weather_preview {
        preview::export_power_weather(&mut host, Path::new(&args[2])).expect("save power and weather previews");
        return;
    }
    if mail_preview {
        preview::export_mail(&mut host, Path::new(&args[2])).expect("save mail previews");
        return;
    }
    if monitor_preview {
        let out = Path::new(&args[2]);
        if let Err(error) = preview::export_token_monitor(&mut host, out) {
            let _ = std::fs::write(out.join("preview-error.txt"), error.to_string());
            std::process::exit(1);
        }
        return;
    }
    if notifications_preview {
        let out = Path::new(&args[2]);
        preview::export_notifications(&mut host, out).expect("save notification previews");
        preview::export_notice_motion(&mut AppHost::new(false), &out.join("motion")).expect("save motion previews");
        return;
    }
    if feature_preview {
        preview::export_features(&mut host, Path::new(&args[2])).expect("save feature previews");
        return;
    }
    if agent_preview {
        preview::export_agent(&mut host, Path::new(&args[2])).expect("save Agent preview");
        return;
    }
    if drawer_preview {
        preview::export_drawer(&mut host, Path::new(&args[2])).expect("save drawer preview");
        return;
    }
    if group_preview {
        preview::export_archipelago(&mut host, Path::new(&args[2])).expect("save archipelago preview");
        return;
    }
    if foundation_preview {
        preview::export_foundation(&mut host, Path::new(&args[2])).expect("save foundation preview");
        return;
    }
    if is_preview {
        host.export_preview(Path::new(&args[2]));
        return;
    }
    host.handle_todo_request();
    if let Err(err) = window::run_dual_overlay(host) {
        let log_path = config::DataPaths::discover().log_path("crash.log");
        let _ = std::fs::write(&log_path, format!("ERR: {err:?}\n"));
    }
}
