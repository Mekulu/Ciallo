use crate::design::colors::ColorRole;
use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::backdrop::{with_shell_profile, ShellProfile};
use crate::graphics::theme::{self, AccentRole, ButtonRole, SurfaceRole, TextRole};
use crate::control_widgets::{
    geometry as control_geometry, render_liquid_tabs, ButtonStyle, Controls, LiquidSlideConfirm,
    Release,
};
use crate::controls::motion::{mix as liquid_mix, smooth as liquid_smooth, Spring as LiquidSpring};
#[path = "island_usage_views.rs"]
mod usage_views;
mod notifications;
#[cfg(test)]
mod quota_view_tests;
pub(crate) mod compact;
mod questions;
mod context_menu;
mod devices;
mod weather;
mod monitor;
mod overview_sort;
mod timers;
mod timer_wheel;
pub(crate) mod text_field;
mod translation_card;
mod todo;
#[cfg(test)]
mod foreground_tests;
#[cfg(test)]
mod timer_arrival_tests;

use crate::graphics::{
    shape::outline,
    backdrop::with_layer_opacity as with_backdrop_opacity,
    surface::{draw_panel_outline, draw_panel_shell},
};
use crate::activity_engine::{
    ActivityEngine, ActivityItem, ActivityKind, ArchipelagoLayout, MainBanner, NoticePayload, Presentation, Priority, RunPhase, SideSlot,
};
use crate::activity_sources::ActivitySourcesBridge;
use crate::archipelago::{drawer::{self, DrawerSelection}, layout::{self as seats, Seat}, motion::{CompactMotion, CompactNotice, FocusFlight, SideFlow}};
use crate::design::context::{PluginSlot, Region, UiCtx};
use crate::agent_hub::AgentHub;
use crate::assets::fonts::TextSpec;
use crate::assets::icons::icon_sampling;
use crate::motion::{
    compact_direction, freeze_page, ContentMorph, FocusDirection, FrozenPage, LabelSwap, LaneSlide, LayerKind,
    side_exit_alpha, PageExchange, Peek, PressHold, TabSlider, draw_with_ink, lerp, InkFrame,
    ShellIntent, ShellMotion, ShellPose, SideArrival, SideArrivalFrame, Spring, Tween, EASE_OUT,
};
use crate::assets::tokens::{colors, concentric_radius, metrics};
use crate::assets::AssetLibrary;
use crate::clipboard_store::{ClipboardItem, ClipboardStore};
use crate::config::{ConfigStore, ShellMaterial, MONITOR_WIDGET};
use crate::download_store::DownloadStore;
use crate::file_shelf_store::FileShelfStore;
use crate::hw_sensors::HardwareSnapshot;
use crate::link_activity::{LinkActivityStore, LinkNotice};
use crate::live_sources::LiveSources;
use crate::mail_store::{MailOtpNotice, MailStore};
use crate::music_controls::{Action as MusicAction, Track as MusicTrack};
use crate::music_visuals::{draw_cover, CompactLyrics, ExpandedLyricsMotion, LyricsPainter};
use crate::primitives::{
    draw_code_chip, draw_progress_ring, draw_icon_back_chevron,
    draw_icon_battery, draw_icon_bolt, draw_icon_check, draw_icon_download,
    draw_icon_braces, draw_icon_chevron_right, draw_icon_close,
    draw_icon_expand_diag, draw_icon_folder_outline, draw_icon_mail, draw_icon_pause,
    draw_icon_play, draw_icon_refresh, draw_icon_search, draw_icon_trash,
    draw_surface,
};
use crate::mail_rich::{RichMailAction, RichMailView};
use crate::quota_data::QuotaStore;
use crate::selectable_text::SelectableText;
use crate::settings_view::{SettingsPanel, AGENTS_TAB, MAIL_TAB, SETTINGS_H, SETTINGS_W};
use crate::sysmon::SystemMonitor;
use crate::window::{FileDropTargets, HitShape, InputEvent};
use skia_safe::textlayout::TextAlign;
use skia_safe::{
    Canvas, ClipOp, Color, Contains, CubicResampler, Paint, PathBuilder, Point, RRect, Rect, SamplingOptions,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const ISLAND_CANVAS_W: f32 = 980.0;
pub const ISLAND_CANVAS_H: f32 = 520.0;
const TAB_PAD_Y: f32 = 14.0;
const TAB_HEIGHT: f32 = 34.0;
const WORKSPACE_BOTTOM: f32 = 16.0;
const OVERVIEW_ACTIVITY_HEIGHT: f32 = 46.0;
// Reserve one icon column for the avatar, plugin artwork and timer rings.
const OVERVIEW_TEXT_INSET: f32 = 38.0;
const OVERVIEW_FIXED_HEIGHT: f32 = TAB_PAD_Y * 2.0 + TAB_HEIGHT + WORKSPACE_BOTTOM;
const CENTER_X: f32 = ISLAND_CANVAS_W * 0.5;
const TOP_Y: f32 = 4.0;
const LINK_ROW_H: f32 = 60.0;
const LINK_CARD_H: f32 = LINK_ROW_H + 20.0;
const SHELF_CLEAR_HINT: &str = "长按以清空暂存列表（不删原文件）";

fn agent_result_kind(kind: ActivityKind) -> bool {
    matches!(kind, ActivityKind::AgentResult | ActivityKind::AgentGroup
        | ActivityKind::QuotaLow | ActivityKind::QuotaReset)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandMode {
    Archipelago,
    Translation,
    Workspace,
    Settings,
    FocusTimer,
    LinkCard,
    AgentAsk,
    DownloadCard,
    ActivityCard,
    Drawer,
}

fn main_transition(from: IslandMode, to: IslandMode, flight: Option<&FocusFlight>)
    -> (ShellIntent, FocusDirection, f32)
{
    const SETTINGS_SWITCH: f32 = 0.320;
    match (from, to) {
        (IslandMode::Workspace, IslandMode::Settings) =>
            (ShellIntent::Settle(SETTINGS_SWITCH), FocusDirection::Open, SETTINGS_SWITCH),
        (IslandMode::Settings, IslandMode::Workspace) =>
            (ShellIntent::Settle(SETTINGS_SWITCH), FocusDirection::Close, SETTINGS_SWITCH),
        (_, IslandMode::Archipelago)
            if matches!(from, IslandMode::Workspace | IslandMode::Settings | IslandMode::LinkCard | IslandMode::Translation)
               || flight.is_some_and(|flight| flight.from_main) =>
            (ShellIntent::HomeReturn, FocusDirection::Close, crate::motion::HOME_ARRIVAL),
        (_, IslandMode::Archipelago) => (ShellIntent::SideCollapse, FocusDirection::Close, 0.490),
        (_, _) if flight.is_some() => (ShellIntent::SideExpand, FocusDirection::Open, 0.410),
        _ => (ShellIntent::HomeOpen, FocusDirection::Open, 0.520),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverviewSubView {
    Main,
    TodayTokens,
    MailInbox,
    MailReader {
        account_id: String,
        uid: u64,
        subject: String,
        from: String,
        from_addr: String,
        date: String,
        otp: Option<String>,
        attachments_count: usize,
        body: String,
        html: String,
        inline_images: serde_json::Value,
    },
    Devices,
    Weather,
    Monitor,
    Timer(bool),
    Todo,
    Music,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClickTarget {
    MainIsland,
    CompactTile(CompactWidget),
    TranslationControl(usize),
    /// 顶部页签右侧空白头区（点击直接进入设置）
    WorkspaceHeaderToSettings,
    PassiveToolbarControl,
    SideActivity(String),
    OpenSideRun(String, u64),
    ActivityDrawer,
    OpenDrawerItem(String, u64),
    DrawerBack,
    CloseDrawer,
    SetActivityHidden(String, u64, bool),
    OpenActivitySource,
    OpenQqConversation(String),
    OpenAgentResult(String, u64),
    ViewAgentReceipt(String, u64),
    BackToAgentReceipts,
    ToggleAgentResultFiles(String, u64),
    OpenNoticeMail(String, u64),
    JumpQuotaApp(String, u64),
    OpenQuotaNotice(String, u64, String),
    AckWarning(String),
    WarningRow(String),
    AckNotice(String, u64),
    ReopenWarnings,
    LinkOpenViewing,
    LinkOpenClient,
    LinkOpenBrowser,
    AgentAskDecision(crate::agent_hub::AskKey, &'static str),
    Question(crate::agent_hub::AskKey, questions::Action),
    AgentJumpSession(String),
    DownloadFilter(String),
    DownloadTaskAction(String, String, &'static str),
    DownloadTaskReveal(String, String),
    DownloadOpenManager(String),
    WorkspaceTab(usize),
    // 概览平铺行与原生子视图
    OverviewTokenRow,
    OverviewMusicRow,
    MusicTransport(MusicAction),
    MusicLyricSeek(MusicTrack, u64),
    MusicSeek,
    QuotaPage(usize),
    BoardMode(bool),
    BoardStats,
    BoardBack,
    QuotaAccount(String),
    QuotaSwitch(String),
    TodayProject(String),
    TodaySession(String),
    TodayMore(String),
    OverviewWeatherRow,
    OverviewMonitorRow,
    OverviewTimerRow(bool),
    Timer(bool, timers::Action),
    TimerSettings(bool),
    OverviewTodoRow,
    Todo(todo::Action),
    TodoSettings,
    TodoNoticeRow(u64),
    TodoNoticeComplete(u64),
    TodoNoticeSnooze(u64, crate::todo::Snooze),
    MonitorChannel(monitor::MonitorChannel),
    MonitorProcSort(monitor::ProcSort),
    MonitorProcess(String, Vec<u32>),
    MonitorToggleStorage,
    MonitorSettings,
    WeatherRefresh,
    WeatherSettings,
    WeatherTogglePicker,
    WeatherDismissPicker,
    WeatherPickerSurface,
    WeatherPickerField,
    WeatherPickerClear,
    WeatherPickPlace(crate::weather_api::WeatherPlace),
    WeatherToggleFavorite(crate::weather_api::WeatherPlace),
    WeatherToggleDistricts(u32),
    OverviewDeviceRow,
    OverviewMailRow,
    OverviewBack,
    MailToggleUnreadOnly,
    MailOpenLetter(String, u64),
    MailCopyOtp(String),
    MailOpenSettings(Option<(String, u64)>),
    MailCopyAddr(String),
    MailCopySelected,
    OpenSettingsAgentTab,
    // 文件暂存交互
    ShelfAddFiles,
    ShelfCopySelected,
    ShelfRefresh,
    ShelfClear,
    ShelfRow(usize),
    ShelfContext(String),
    ShelfToggle(usize),
    ShelfCopyPath(usize),
    ShelfCopySelectedPaths,
    ShelfClearSelection,
    ShelfReveal(usize),
    ShelfCopyOne(usize),
    ShelfRemove(usize),
    // 剪贴板交互
    ClipSearchBox,
    ClipClearQuery,
    ClipToggleRecord,
    ClipClearAll,
    ClipRowCopy(String),
    ClipRowCopyBtn(String),
    ClipRowPaste(String),
    ClipRowExpand(String),
    ClipRowDelete(String),
    ClipRowImage(String),
    ClipImageBack,
    ClipImageCopy(String),
    ClipImageOpenExternal(String),
    ClipImageCanvas(String),
}

struct ButtonZone {
    hit: HitShape,
    target: ClickTarget,
}

impl ClickTarget {
    fn is_clear_button(&self) -> bool { matches!(self, Self::ShelfClear) }
}

#[derive(PartialEq, Eq)]
enum CompactKey {
    Notice,
    Widget(CompactWidget),
    TodoTitle(u64),
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompactWidget {
    Timer(bool),
    Music,
    Greeting,
    Monitor,
    Weather,
    Tokens,
    Battery,
    Inbox,
    Todo,
}

struct MusicSeek {
    track: MusicTrack,
    timeline: Rect,
    duration: f64,
    preview: u64,
}

impl MusicSeek {
    fn move_to(&mut self, x: f32) {
        let fraction = ((x - self.timeline.left) / self.timeline.width().max(1.0)).clamp(0.0, 1.0);
        self.preview = (self.duration * f64::from(fraction)).round() as u64;
    }
}

const SHELF_CLICK_SLOP: f32 = 6.0;

struct ShelfPress {
    path: String,
    at: (f32, f32),
    modifiers: (bool, bool, bool),
}

struct NoticePress {
    seat: Seat,
    item: ActivityItem,
    at: (f32, f32),
    from_main: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShelfDropTarget { Main, Side }

struct ShelfDropHint {
    fill: Tween,
    label: Tween,
    wait: f32,
}

impl ShelfDropHint {
    fn new() -> Self {
        Self { fill: Tween::new(0.0, 0.155, EASE_OUT),
            label: Tween::new(0.0, 0.170, [0.16, 1.0, 0.3, 1.0]), wait: 0.0 }
    }

    fn tick(&mut self, active: bool, dt: f32, reduced: bool) -> bool {
        let target = if active { 1.0 } else { 0.0 };
        if self.fill.target != target { self.wait = if active { 0.045 } else { 0.0 }; }
        let changed = self.fill.value != target || self.label.value != target || self.fill.target != target;
        if reduced {
            self.fill.snap(target);
            self.label.snap(target);
            self.wait = 0.0;
        } else {
            self.fill.set_target(target);
            self.fill.step(dt);
            let delay = self.wait.min(dt);
            self.wait -= delay;
            if self.wait == 0.0 {
                self.label.set_target(target);
                self.label.step(dt - delay);
            }
        }
        changed
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScrollArea {
    Overview, Todo, Monitor, Today, Mail, MailBody, Notice, Clipboard, ClipBody, Shelf, Drawer, Devices, Download, Quota, Account, WeatherPicker,
}

pub struct IslandView {
    scrollbars: crate::ui::PanelScrollbars<ScrollArea>,
    assets: Rc<AssetLibrary>,
    pub mode: IslandMode,
    prev_mode: IslandMode,
    active_tab: usize,
    pub quit_requested: bool,

    pub settings: SettingsPanel,

    mouse_pos: Option<(f32, f32)>,
    hovered: Option<ClickTarget>,
    pressed: Option<ClickTarget>,
    clear_hold: PressHold<ClickTarget>,
    buttons: Vec<ButtonZone>,
    hit_shapes: Vec<HitShape>,
    main_shell_rect: Rect,
    pet_avatar_rect: Option<Rect>,
    original_progress: Option<crate::agent_progress::AgentProgress>,
    context_menu: context_menu::ContextMenu,
    context_rows: Vec<ButtonZone>,

    hover_open_timer: f32,
    hover_close_timer: f32,
    shown_ask: Option<u64>,
    question_height: f32,
    question_status: (bool, &'static str),
    question_anchor: Option<(f32,f32)>,
    question_drafts: HashMap<u64, questions::Draft>,
    workspace_opened_by_hover: bool,
    hover_open_blocked_until_leave: bool,

    lyrics: std::cell::RefCell<LyricsPainter>,
    compact_lyrics: std::cell::RefCell<CompactLyrics>,
    music_lyrics: ExpandedLyricsMotion,
    music_timeline: Rect,
    music_seek: Option<MusicSeek>,
    liquid: Controls<ClickTarget>,
    liquid_seek: crate::controls::components::Slider,
    liquid_seek_track: Option<MusicTrack>,
    shelf_scroll: f32,
    shelf_press: Option<ShelfPress>,
    shelf_drag: Option<(Vec<String>, HitShape)>,
    shelf_return_hint: bool,
    drop_targets: FileDropTargets,
    translation: crate::translation::Translation,
    translation_card: translation_card::TranslationCard,
    text_hover: bool,
    text_hover_size: (f32, f32),
    translation_pointer_left: bool,
    file_hover: Option<(f32, f32)>,
    external_drag: bool,
    main_drop_hint: ShelfDropHint,
    side_drop_hint: ShelfDropHint,
    side_drop_size: Tween,
    shelf_drop_feedback: bool,
    quota_page: usize,
    quota_page_count: usize,
    quota_slider: TabSlider,
    quota_track: Rect,
    quota_drag: Option<(f32, f32)>,
    quota_height: f32,
    board_account_height: f32,
    quota_board_scroll: f32,
    quota_board_scroll_max: f32,
    board_rankings: bool,
    board_statistics: bool,
    board_account: Option<String>,
    board_detail_scroll: f32,
    board_detail_max: f32,
    statistics_view: crate::token_statistics_view::TokenStatisticsView,
    today_project: Option<String>,
    today_session: Option<String>,
    today_shown: usize,
    today_disclosure: Spring,
    token_rounds: std::collections::HashMap<String, std::sync::Arc<Result<serde_json::Value,String>>>,
    token_requests: std::collections::HashMap<String, std::sync::mpsc::Receiver<Result<serde_json::Value,String>>>,
    quota_usage_scroll: f32,
    quota_usage_scroll_max: f32,
    clip_scroll: f32,
    clip_scroll_max: f32,
    pub clip_search_focused: bool,
    pub clip_query: String,
    pub clip_ime_composing: String,
    clip_selected_idx: usize,
    clip_kbd_active: bool,
    clip_scroll_to_selected: bool,
    clip_expanded_id: Option<String>,
    clip_select_view: SelectableText,
    clip_expand_scroll: f32,
    clip_expand_scroll_max: f32,
    clip_image_preview: Option<String>,
    clip_thumb_last_click: Option<(String, Instant)>,
    clip_preview_last_click: Option<Instant>,
    clip_copied_feedback: Option<(String, f32)>,
    clip_search_rect: Rect,
    clip_search_open: LiquidSpring,
    clip_clear_slide: LiquidSlideConfirm,
    last_shelf_count: usize,
    overview_device_count: usize,
    overview_height: f32,
    timer_active: [bool; 2],
    countdown_art: crate::ui::CountdownArtwork,
    timer_drafts: [Option<u32>; 2],
    timer_defaults: [u32; 2],
    timer_wheel: timer_wheel::TimerWheel,
    timer_detail: timers::TimerDetailMotion,
    next_timer_run: Option<(bool, u64)>,
    overview_scroll: f32,
    overview_viewport: Rect,
    overview_drag: Option<overview_sort::Drag>,
    overview_scroll_max: f32,
    overview_clip: Option<Rect>,
    host_battery: Option<(u8, Option<bool>)>,
    devices_scroll: f32,
    devices_scroll_max: f32,
    monitor_row_visible: bool,
    todo: todo::TodoPanel,
    todo_notice_exits: Vec<notifications::TodoNoticeExit>,
    monitor_width: f32,
    monitor_height: f32,
    monitor_scroll: f32,
    monitor_scroll_max: f32,
    monitor_channel: monitor::MonitorChannel,
    monitor_proc_sort: monitor::ProcSort,
    monitor_proc_slider: TabSlider,
    proc_icons: crate::proc_monitor::ProcessIconCache,
    proc_icon_images: HashMap<String, Option<skia_safe::Image>>,
    download_filter: String,
    download_scroll: f32,
    download_scroll_max: f32,
    detailed_notifications: bool,
    notice_scroll: f32,
    notice_press: Option<NoticePress>,
    click_origin: Option<(f32, f32)>,
    notice_focus_request: bool,
    agent_card_layout: std::cell::RefCell<Option<Rc<notifications::AgentCardLayout>>>,
    notice_scroll_max: f32,
    notice_files_expanded: bool,
    notice_agent: Option<(String, u64)>,
    link_card_height: f32,
    charging_rows: Vec<ActivityItem>,
    reduced_motion: bool,
    notice_otp_copied: Option<String>,
    pub overview_sub: OverviewSubView,
    mail_unread_only: bool,
    mail_scroll: f32,
    mail_body_scroll: f32,
    mail_read_task: Option<crate::mail::MailTask<serde_json::Value>>,
    mail_one_pane: bool,
    mail_body_view: RichMailView,
    mail_otp_copied: Option<(String, f32)>,
    mail_copy_toast: Option<(String, f32)>,
    time_s: f32,
    caret_blink: text_field::CaretBlink,
    weather_time_s: f32,
    weather_picker: weather::WeatherPicker,
    window_focused: bool,

    // 资产库动效内核
    shell: ShellMotion,
    main_content: ContentMorph,
    main_outgoing_mode: IslandMode,
    side_alpha: Spring,
    side_peek: Peek,
    side_seats: Vec<Seat>,
    drawer_rows: Vec<ActivityItem>,
    drawer_home: Option<Rect>,
    drawer_detail: Option<DrawerSelection>,
    viewed_quota: Vec<(String, u64)>,
    viewed_notice: Option<notifications::ViewedNotice>,
    drawer_scroll: f32,
    drawer_scroll_max: f32,
    compact_effects: HashMap<String, CompactMotion>,
    side_focus: Option<FocusFlight>,
    viewport: (f32, f32),
    side_flow: Option<SideFlow>,
    split_waiting: Option<(String, u64)>,
    // Workspace starts reserve their first side entrance until the compact shell lands.
    pending_timer_seats: HashMap<&'static str, u64>,
    todo_list_entered: Option<u64>,
    side_arrivals: HashMap<String, (u64, SideArrival)>,
    side_exits: Vec<(Seat, ActivityItem, f32)>,
    side_rendered: HashMap<String, ActivityItem>,
    seat_offsets: HashMap<String, Tween>,
    attention_pulses: HashMap<String, (u64, Priority, f32)>,
    compact_notice: Option<CompactNotice>,
    device_shell_visible: bool,
    compact_content: ContentMorph,
    compact_key: Option<CompactKey>,
    compact: compact::Layout,
    compact_rotation: compact::Rotation,
    greeting: crate::greeting::Greeting,
    compact_lane: LaneSlide,
    tab_slider: TabSlider,
    board_slider: TabSlider,
    tab_press: [Tween; 4],
    render_context: Option<UiCtx>,
    workspace_picture: Option<FrozenPage>,
    workspace_push: Option<PageExchange>,
    board_mode_push: bool,
    board_content: ContentMorph,
}

impl IslandView {
    pub fn new(assets: Rc<AssetLibrary>, init_main_w: f32) -> Self {
        let greeting = crate::greeting::Greeting::default();
        let mut me = Self {
            scrollbars: Default::default(),
            assets,
            mode: IslandMode::Archipelago,
            prev_mode: IslandMode::Archipelago,
            active_tab: 0,
            quit_requested: false,
            settings: SettingsPanel::new(),
            mouse_pos: None,
            hovered: None,
            pressed: None,
            clear_hold: PressHold::default(),
            buttons: Vec::new(),
            hit_shapes: Vec::new(),
            main_shell_rect: Rect::from_xywh(
                CENTER_X - init_main_w * 0.5,
                TOP_Y,
                init_main_w,
                metrics::MAIN_ISLAND_H,
            ),
            context_menu: Default::default(),
            context_rows: Vec::new(),
            pet_avatar_rect: None,
            original_progress: None,
            hover_open_timer: 0.0,
            hover_close_timer: 0.0,
            shown_ask: None,
            question_height: 174.0, question_status: (false, ""), question_anchor: None, question_drafts: HashMap::new(),
            workspace_opened_by_hover: false,
            hover_open_blocked_until_leave: false,
            lyrics: Default::default(),
            compact_lyrics: Default::default(),
            music_lyrics: Default::default(),
            music_timeline: Rect::new_empty(),
            music_seek: None,
            liquid: Controls::default(),
            liquid_seek: Default::default(),
            liquid_seek_track: None,
            shelf_scroll: 0.0,
            shelf_press: None,
            shelf_drag: None,
            shelf_return_hint: false,
            drop_targets: FileDropTargets::default(),
            translation: Default::default(),
            translation_card: Default::default(),
            text_hover: false,
            text_hover_size: (202.0, 38.0),
            translation_pointer_left: false,
            file_hover: None,
            external_drag: false,
            main_drop_hint: ShelfDropHint::new(),
            side_drop_hint: ShelfDropHint::new(),
            side_drop_size: Tween::new(0.0, 0.250, [0.16, 1.0, 0.3, 1.0]),
            shelf_drop_feedback: false,
            quota_page: 0,
            quota_page_count: 0,
            quota_slider: TabSlider::new(0, Self::QUOTA_STEP, Self::QUOTA_MARK),
            quota_track: Rect::new_empty(),
            quota_drag: None,
            quota_height: 248.0,
            board_account_height: 240.0,
            quota_board_scroll: 0.0,
            quota_board_scroll_max: 0.0,
            board_rankings: false,
            board_statistics: false,
            board_account: None,
            board_detail_scroll: 0.0,
            board_detail_max: 0.0,
            statistics_view: crate::token_statistics_view::TokenStatisticsView::new(),
            today_project: None,
            today_session: None,
            today_shown: 8,
            today_disclosure: Spring::crisp(0.0),
            token_rounds: std::collections::HashMap::new(),
            token_requests: std::collections::HashMap::new(),
            quota_usage_scroll: 0.0,
            quota_usage_scroll_max: 0.0,
            clip_scroll: 0.0,
            clip_scroll_max: 0.0,
            clip_search_focused: false,
            clip_query: String::new(),
            clip_ime_composing: String::new(),
            clip_selected_idx: 0,
            clip_kbd_active: false,
            clip_scroll_to_selected: false,
            clip_expanded_id: None,
            clip_select_view: SelectableText::new(),
            clip_expand_scroll: 0.0,
            clip_expand_scroll_max: 0.0,
            clip_image_preview: None,
            clip_thumb_last_click: None,
            clip_preview_last_click: None,
            clip_copied_feedback: None,
            clip_search_rect: Rect::new_empty(),
            clip_search_open: LiquidSpring::at(0.0),
            clip_clear_slide: LiquidSlideConfirm::default(),
            last_shelf_count: 0,
            overview_device_count: 0,
            overview_height: OVERVIEW_FIXED_HEIGHT + OVERVIEW_ACTIVITY_HEIGHT,
            timer_active: [false; 2],
            countdown_art: Default::default(),
            timer_drafts: [None; 2],
            timer_defaults: [0; 2],
            timer_wheel: Default::default(),
            timer_detail: Default::default(),
            next_timer_run: None,
            overview_scroll: 0.0,
            overview_viewport: Rect::default(),
            overview_drag: None,
            overview_scroll_max: 0.0,
            overview_clip: None,
            host_battery: None,
            devices_scroll: 0.0,
            devices_scroll_max: 0.0,
            monitor_row_visible: false,
            todo: todo::TodoPanel::default(),
            todo_notice_exits: Vec::new(),
            monitor_width: monitor::MONITOR_COCKPIT_W,
            monitor_height: 456.0,
            monitor_scroll: 0.0,
            monitor_scroll_max: 0.0,
            monitor_channel: monitor::MonitorChannel::Cpu,
            monitor_proc_sort: monitor::ProcSort::Cpu,
            monitor_proc_slider: TabSlider::new(0, monitor::PROC_SEG_ITEM_W, monitor::PROC_SEG_ITEM_W),
            proc_icons: crate::proc_monitor::ProcessIconCache::default(),
            proc_icon_images: HashMap::new(),
            download_filter: "all".into(),
            download_scroll: 0.0,
            download_scroll_max: 0.0,
            detailed_notifications: true,
            notice_scroll: 0.0,
            notice_press: None,
            click_origin: None,
            notice_focus_request: false,
            agent_card_layout: std::cell::RefCell::new(None),
            notice_scroll_max: 0.0,
            notice_files_expanded: false,
            notice_agent: None,
            link_card_height: LINK_CARD_H,
            charging_rows: Vec::new(),
            reduced_motion: false,
            notice_otp_copied: None,
            overview_sub: OverviewSubView::Main,
            mail_unread_only: false,
            mail_scroll: 0.0,
            mail_body_scroll: 0.0,
            mail_read_task: None,
            mail_one_pane: false,
            mail_body_view: RichMailView::new(),
            mail_otp_copied: None,
            mail_copy_toast: None,
            time_s: 0.0,
            caret_blink: Default::default(),
            weather_time_s: 0.0,
            weather_picker: weather::WeatherPicker::default(),
            window_focused: false,
            shell: ShellMotion::new(ShellPose {
                w: init_main_w,
                h: metrics::MAIN_ISLAND_H,
                r: metrics::MAIN_ISLAND_H * 0.5,
            }),
            main_content: ContentMorph::new(),
            main_outgoing_mode: IslandMode::Archipelago,
            side_alpha: Spring::new(1.0, 240.0, 26.0),
            side_peek: Peek::new(),
            side_seats: Vec::new(),
            drawer_rows: Vec::new(),
            drawer_home: None,
            drawer_detail: None,
            viewed_quota: Vec::new(),
            viewed_notice: None,
            drawer_scroll: 0.0,
            drawer_scroll_max: 0.0,
            compact_effects: HashMap::new(),
            side_focus: None,
            viewport: (8.0, ISLAND_CANVAS_W - 8.0),
            side_flow: None,
            split_waiting: None,
            pending_timer_seats: HashMap::new(),
            todo_list_entered: None,
            side_arrivals: HashMap::new(),
            side_exits: Vec::new(),
            side_rendered: HashMap::new(),
            seat_offsets: HashMap::new(),
            attention_pulses: HashMap::new(),
            compact_notice: None,
            device_shell_visible: false,
            compact_content: ContentMorph::new(),
            compact_key: None,
            compact: compact::Layout::default(),
            compact_rotation: Default::default(),
            greeting,
            compact_lane: LaneSlide::default(),
            tab_slider: TabSlider::new(0, 46.0, 42.0),
            board_slider: TabSlider::new(0, 52.5, 52.5),
            tab_press: std::array::from_fn(|_| Tween::tab_press()),
            render_context: None,
            workspace_picture: None,
            workspace_push: None,
            board_mode_push: false,
            board_content: ContentMorph::new(),
        };
        me.snap_mode(IslandMode::Archipelago, init_main_w);
        me
    }

    pub fn set_process_icons(&mut self, cache: crate::proc_monitor::ProcessIconCache) {
        self.proc_icons = cache;
        self.proc_icon_images.clear();
    }

    fn workspace_width(&self) -> f32 {
        if let OverviewSubView::Timer(pomo) = self.overview_sub {
            if self.active_tab == 0 { return timers::detail_size(self.timer_active[pomo as usize]).0; }
        }
        if self.active_tab == 0 && self.overview_sub == OverviewSubView::Monitor {
            self.monitor_width
        } else if self.active_tab == 3 && self.board_statistics {
            680.0_f32.min((self.viewport.1 - self.viewport.0).max(1.0))
        } else {
            metrics::WORKSPACE_W
        }
    }

    fn workspace_height(&self) -> f32 {
        match self.active_tab {
            0 => match &self.overview_sub {
                OverviewSubView::Main => self.overview_height,
                OverviewSubView::Timer(pomo) => timers::detail_size(self.timer_active[*pomo as usize]).1,
                OverviewSubView::Todo => self.todo.height,
                OverviewSubView::TodayTokens | OverviewSubView::MailInbox | OverviewSubView::MailReader { .. } => 368.0,
                OverviewSubView::Devices => (64.0 + self.overview_device_count as f32 * devices::DEVICE_ROW_H).clamp(112.0, 414.0),
                OverviewSubView::Weather => weather::WEATHER_CARD_H,
                OverviewSubView::Monitor => self.monitor_height,
                OverviewSubView::Music => 264.0,
            },
            1 => {
                if self.last_shelf_count == 0 {
                    224.0 // 对齐截图 2 紧凑居中空态比例
                } else {
                    (86.0 + self.last_shelf_count as f32 * 52.0).clamp(224.0, 384.0)
                }
            }
            2 => if self.clip_image_preview.is_some() { 404.0 } else { 388.0 },
            _ if self.board_statistics => 508.0,
            _ if self.board_account.is_some() => self.board_account_height,
            _ if self.board_rankings => 430.0,
            _ => self.quota_height,
        }
    }

    fn pose_for_mode(&self, mode: IslandMode, main_w: f32) -> ShellPose {
        match mode {
            IslandMode::Archipelago => self.compact_base_pose(main_w),
            IslandMode::Translation => {
                if matches!(self.translation.phase, crate::translation::Phase::Loading) {
                    ShellPose { w: 202.0, h: 38.0, r: 19.0 }
                } else {
                    let ctx = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::MainCapsule);
                    let h = ctx.scope(|| self.translation_card.height(&self.assets.fonts, &self.translation));
                    ShellPose { w: translation_card::WIDTH, h, r: 27.0 }
                }
            }
            IslandMode::Workspace => ShellPose {
                w: self.workspace_width(),
                h: self.workspace_height(),
                r: metrics::WORKSPACE_R,
            },
            IslandMode::Settings => {
                let wide = self.settings.active_tab == MAIL_TAB && !self.mail_one_pane;
                ShellPose {
                    w: if wide { 932.0 } else { SETTINGS_W },
                    h: if wide { 486.0 } else { SETTINGS_H },
                    r: 32.0,
                }
            }
            IslandMode::FocusTimer => ShellPose {
                w: metrics::FOCUS_CARD_W,
                h: metrics::FOCUS_CARD_H,
                r: metrics::FOCUS_CARD_H * 0.5,
            },
            IslandMode::LinkCard => ShellPose {
                w: 340.0_f32.min((self.viewport.1 - self.viewport.0 - 16.0).max(1.0)),
                h: self.link_card_height,
                r: 32.0,
            },
            IslandMode::AgentAsk => ShellPose { w: 424.0, h: self.question_height, r: 32.0 },
            IslandMode::DownloadCard => ShellPose { w: metrics::DOWNLOAD_CARD_W, h: 268.0, r: metrics::DOWNLOAD_OUTER_R },
            IslandMode::ActivityCard => self.notice_pose(self.activity_detail()),
            IslandMode::Drawer => {
                let available = (self.viewport.1 - self.viewport.0).max(1.0);
                if let Some(detail) = &self.drawer_detail {
                    let inner = self.pose_for_mode(Self::activity_mode(detail.item.kind), main_w);
                    ShellPose { w: inner.w.max(360.0).min(available), h: inner.h + 42.0, r: 28.0 }
                } else {
                    ShellPose { w: 416.0_f32.min(available), h: (drawer::content_height(&self.drawer_rows) + 61.0).clamp(126.0, 292.0), r: 30.0 }
                }
            }
        }
    }

    pub fn holds_seats(&self) -> bool {
        self.is_busy() || matches!(self.hovered, Some(ClickTarget::SideActivity(_)))
            || self.side_flow.as_ref().is_some_and(|flow| !flow.transition.reverse && flow.seat.side == SideSlot::Left)
            || self.context_menu.holds_seat()
    }

    pub(super) fn returning_charge(&self) -> bool {
        self.side_flow.as_ref().is_some_and(|flow| flow.transition.reverse)
    }

    pub(super) fn splitting_side(&self, id: &str) -> bool {
        self.side_flow.as_ref().is_some_and(|flow| !flow.transition.reverse && flow.item.id == id)
    }

    pub(super) fn notice_in_motion(&self) -> bool { self.compact_content.active() }

    pub(super) fn awaiting_home_arrival(&self) -> bool {
        self.shell.active && !self.shell.accepts_compact_input()
    }

    pub(super) fn has_side_actions(&self) -> bool {
        self.buttons.iter().any(|button| matches!(button.target, ClickTarget::SideActivity(_)))
    }

    pub(super) fn notification_preview_bounds(&self) -> Rect { self.main_shell_rect }

    pub fn can_avoid_window(&self) -> bool {
        !self.is_busy() && self.compact_notice.is_none()
            && !self.context_menu.is_open() && self.hovered.is_none()
            && !self.external_drag && self.notice_press.is_none()
            && self.side_flow.is_none() && self.side_arrivals.is_empty() && self.pending_timer_seats.is_empty()
            && !self.attention_pulses.values().any(|(_, _, t)| *t < 0.9)
    }

    pub(crate) fn stow_bounds(&self, width: f32) -> Rect { self.compact_base_rect(width) }

    pub(super) fn result_files_preview_hit(&self) -> Option<Rect> {
        self.buttons.iter().find(|button| matches!(button.target, ClickTarget::ToggleAgentResultFiles(..)))
            .map(|button| button.hit.bounds())
    }

    pub(super) fn side_rect(&self, id: &str) -> Option<Rect> {
        self.side_seats.iter().find(|seat| seat.id == id).map(|seat| seat.painted)
    }

    pub(super) fn side_is_interactive(&self, id: &str) -> bool {
        self.side_rect(id).is_some_and(|rect|
            matches!(self.hit_test_buttons(rect.center_x(), rect.center_y()), Some(ClickTarget::SideActivity(key)) if key == id))
    }

    pub fn viewing(&self, mode: IslandMode) -> bool {
        self.mode == mode || (self.mode == IslandMode::Drawer && self.drawer_detail.as_ref().is_some_and(|d| Self::activity_mode(d.item.kind) == mode)) || (self.side_focus.as_ref().is_some_and(|flight| flight.returning) && self.prev_mode == mode)
    }

    pub fn is_busy(&self) -> bool {
        self.mode != IslandMode::Archipelago || self.side_focus.as_ref()
            .is_some_and(|flight| !(flight.from_main && flight.returning && self.shell.arrived()))
    }

    pub fn set_viewport(&mut self, bounds: (f32, f32)) -> bool {
        let changed = self.viewport != bounds;
        self.viewport = bounds;
        self.shell.set_viewport(bounds.1 - bounds.0 + 8.0, ISLAND_CANVAS_H - TOP_Y);
        if changed && self.mode == IslandMode::Drawer {
            self.shell.transition(self.pose_for_mode(IslandMode::Drawer, 264.0), ShellIntent::SideExpand);
        } else if changed && self.mode == IslandMode::Workspace && self.active_tab == 3 && self.board_statistics {
            self.shell.retarget(self.pose_for_mode(IslandMode::Workspace, 264.0));
        }
        changed
    }

    fn fits_side_seat(&self, seat: &Seat) -> bool {
        seat.compact.left >= self.viewport.0 && seat.compact.right <= self.viewport.1
    }

    fn activity_mode(kind: ActivityKind) -> IslandMode {
        match kind {
            ActivityKind::FocusTimer => IslandMode::FocusTimer,
            ActivityKind::Download => IslandMode::DownloadCard,
            ActivityKind::FileShelf | ActivityKind::TodoList => IslandMode::Workspace,
            ActivityKind::AgentAsk => IslandMode::AgentAsk,
            _ => IslandMode::ActivityCard,
        }
    }

    fn activity_detail(&self) -> Option<&ActivityItem> {
        self.side_focus.as_ref().map(|flight| &flight.item).or_else(|| self.drawer_detail.as_ref().map(|detail| &detail.item))
    }

    // Keep the live item while reading so a second click can still open its source.
    // A new warning for the same account has a different epoch and must survive.
    pub(super) fn finish_viewed_quota(&mut self, engine: &mut ActivityEngine) {
        if self.viewed_quota.is_empty() { return; }
        let reading = match self.mode {
            IslandMode::ActivityCard => self.side_focus.as_ref().filter(|f| !f.returning).map(|f| &f.item),
            IslandMode::Drawer => self.drawer_detail.as_ref().map(|d| &d.item),
            _ => None,
        };
        self.viewed_quota.retain(|(id, epoch)| {
            if !engine.get(id).is_some_and(|item| item.epoch == *epoch && matches!(item.payload, NoticePayload::Quota(_))) {
                return false;
            }
            if reading.is_some_and(|item| item.id == *id && item.epoch == *epoch) { return true; }
            engine.remove_ended(id);
            false
        });
    }

    fn record_viewed_quota(&mut self, item: &ActivityItem) {
        if !self.viewed_quota.iter().any(|(id, epoch)| *id == item.id && *epoch == item.epoch) {
            self.viewed_quota.push((item.id.clone(), item.epoch));
        }
    }

    fn record_quota_page(&mut self, engine: &ActivityEngine, store: &ConfigStore, quota: &QuotaStore) {
        if self.mode != IslandMode::Workspace || self.active_tab != 3 || self.board_rankings || self.board_statistics
            || self.workspace_opened_by_hover || self.workspace_push.is_some() || self.board_content.active()
            || self.quota_drag.is_some() || !self.quota_slider.is_settled() || self.context_menu.is_open() { return; }
        for item in &engine.items {
            let NoticePayload::Quota(notice) = &item.payload else { continue };
            let visible = if let Some(key) = &self.board_account {
                key == &notice.account_key && crate::account_quota_view::cards(store, quota).iter().any(|c| c.key() == *key)
            } else {
                // The rail registers only the clipped rows of the actual page.
                self.buttons.iter().any(|button| matches!(&button.target, ClickTarget::QuotaAccount(key)
                    if key == &notice.account_key && button.hit.bounds().height() >= 36.0))
            };
            if visible { self.record_viewed_quota(item); }
        }
    }

    fn close_drawer_detail(&mut self, main_w: f32) {
        self.context_menu.leave_view();
        self.drawer_detail = None;
        self.shell.transition(self.pose_for_mode(IslandMode::Drawer, main_w), ShellIntent::SideCollapse);
    }

    fn open_seated_activity(&mut self, item: Option<&ActivityItem>, store: &ConfigStore) {
        if self.side_focus.is_some() { return; }
        let Some(item) = item else { return };
        if let Some(seat) = self.side_seats.iter().find(|seat| seat.matches(item)).cloned() {
            self.open_side(item.clone(), seat, store, false);
        }
    }

    fn open_side(&mut self, item: ActivityItem, mut seat: Seat, store: &ConfigStore, from_main: bool) {
        if item.kind == ActivityKind::Download {
            self.download_scroll = 0.0;
            self.download_filter = "all".into();
        }
        // A click can land before a neighboring island has finished growing.
        if !from_main {
            if let Some((_, arrival)) = self.side_arrivals.get(&seat.id).filter(|(epoch, _)| *epoch == seat.epoch) {
                seat.painted = arrival.frame().map_rect(seat.painted);
            }
        }
        let main_w = store.main_island_width_dip();
        let mode = Self::activity_mode(item.kind);
        if mode == IslandMode::Workspace {
            if item.kind == ActivityKind::TodoList {
                self.select_tab(0);
                self.open_todo(store, main_w);
            } else {
                self.select_tab(1);
            }
            if self.mode == IslandMode::Workspace {
                self.workspace_opened_by_hover = false;
                return;
            }
            self.workspace_push = None;
            self.board_mode_push = false;
        }
        let home = self.compact_base_rect(main_w);
        if !from_main {
            self.shell.snap(ShellPose { w: seat.painted.width(), h: seat.painted.height(), r: seat.painted.height() * 0.5 });
        }
        let title_ink = self.side_peek.title(seat.peek);
        if !from_main {
            let _side = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::SideIsland).enter();
            if let Some(picture) = freeze_page(seat.painted, LayerKind::CompactPill, |c|
                self.draw_side_content(c, &item, seat.painted, seat.peek, seat.title_lines, Some(title_ink))) {
                self.main_content.remember(picture);
            }
        }
        self.side_peek.clear();
        self.compact_effects.clear();
        self.notice_files_expanded = false;
        self.notice_agent = None;
        let pose = if mode == IslandMode::ActivityCard { self.notice_pose(Some(&item)) } else { self.pose_for_mode(mode, main_w) };
        let width = pose.w.min((self.viewport.1 - self.viewport.0).max(1.0));
        self.notice_scroll = 0.0;
        self.notice_otp_copied = None;
        let center = CENTER_X.clamp(self.viewport.0 + width * 0.5, (self.viewport.1 - width * 0.5).max(self.viewport.0 + width * 0.5));
        self.side_focus = Some(FocusFlight::new(item, seat, home, center, width, from_main));
        self.set_mode(mode, main_w);
        if mode == IslandMode::Workspace {
            if let Some(flight) = &mut self.side_focus {
                flight.start_workspace_entry(&self.shell);
            }
        }
    }

    fn sync_control_mode(&mut self, enabled: bool, reduced: bool) -> bool {
        let switching = self.liquid.enabled() != enabled;
        self.settings.sync_liquid(enabled, reduced);
        self.statistics_view.sync_liquid(enabled, reduced);
        if !self.liquid.mode(enabled, reduced) || !(switching || enabled) { return false; }
        self.pressed = None;
        self.music_seek = None;
        self.liquid_seek = Default::default();
        self.liquid_seek_track = None;
        if switching {
            self.tab_slider = TabSlider::new(self.active_tab, 46.0, 42.0);
            self.board_slider = TabSlider::new(usize::from(self.board_rankings), 52.5, 52.5);
            for press in &mut self.tab_press { press.snap(1.0); }
        }
        true
    }

    pub(crate) fn optics_stable(&self) -> bool {
        self.shell.arrived()
            && !self.timer_detail.active()
            && !self.main_content.active()
            && !self.board_content.active()
            && !self.context_menu.is_open()
            && (self.mode != IslandMode::Settings || self.settings.optics_stable())
    }

    fn step_liquid_seek(&mut self, live: &LiveSources, dt: f32, reduced: bool) -> bool {
        if !self.liquid.enabled() || !self.music_detail_visible() || self.music_timeline.is_empty() {
            return false;
        }
        let Some(track) = MusicTrack::current(&live.music) else { return false; };
        let current = (live.music.position_ms / live.music.duration_ms.max(1.0)) as f32;
        let preview = self.music_seek.as_ref().filter(|seek| seek.track == track);
        let target = preview.map_or_else(|| {
            if live.music_media.busy && !self.liquid_seek.held() {
                self.liquid_seek.value
            } else { current }
        }, |seek| (seek.preview as f64 / seek.duration) as f32);
        if self.liquid_seek_track.as_ref() != Some(&track) {
            self.liquid_seek.snap(current);
            self.liquid_seek_track = Some(track);
        }
        let before = self.liquid_seek.signature();
        if reduced {
            self.liquid_seek.snap(target);
        } else {
            self.liquid_seek.follow(target);
            self.liquid_seek.step(dt.min(1.0 / 30.0), control_geometry(self.music_timeline));
        }
        before != self.liquid_seek.signature()
    }

    fn cancel_liquid_capture(&mut self) {
        self.scrollbars.0.cancel();
        if self.quota_drag.take().is_some() { self.pressed = None; }
        if self.liquid.captured() { self.pressed = None; }
        self.liquid.cancel();
        self.liquid_seek.release();
        self.settings.cancel_liquid();
        self.statistics_view.cancel_liquid();
    }

    pub fn set_mode(&mut self, next: IslandMode, main_w: f32) {
        if self.mode == next {
            return;
        }
        self.clear_hold.cancel();
        self.cancel_liquid_capture();
        self.liquid.clear();
        self.settings.hide_liquid();
        self.statistics_view.clear_liquid();
        self.liquid_seek_track = None;
        let old = self.mode;
        if old == IslandMode::Archipelago && self.shell.arrived()
            && self.side_focus.as_ref().is_some_and(|flight| flight.from_main && flight.returning) {
            self.side_focus = None;
        }
        self.scrollbars = Default::default();
        self.prev_mode = old;
        self.mode = next;
        self.text_hover = false;
        self.translation_pointer_left = false;
        if old == IslandMode::Translation {
            self.translation.clear();
            self.translation_card.reset();
        }
        if old == IslandMode::Settings {
            self.settings.reset_translation_editor();
            self.settings.reset_weather_search();
            self.settings.blur_general();
        }
        self.music_seek = None;
        self.context_menu.leave_view();
        self.hover_open_timer = 0.0;
        self.hover_close_timer = 0.0;
        self.hover_open_blocked_until_leave = next == IslandMode::Archipelago
            && self.mouse_pos.is_some_and(|(mx, my)| {
                let r = self.main_shell_rect;
                mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom
            });
        if next != IslandMode::Workspace {
            self.timer_wheel = Default::default();
            self.todo.blur();
            self.workspace_opened_by_hover = false;
            self.clip_search_focused = false;
            self.clip_kbd_active = false;
            self.clip_ime_composing.clear();
            self.clip_clear_slide.disarm();
            self.clip_select_view.clear();
            self.clip_image_preview = None;
            self.clip_thumb_last_click = None;
            self.clip_preview_last_click = None;
        }

        let mut to_pose = self.pose_for_mode(next, main_w);
        let keep_seat = self.side_focus.as_ref().is_some_and(|flight| flight.return_to_seat && self.fits_side_seat(&flight.seat));
        if let Some(flight) = &mut self.side_focus {
            if next == IslandMode::Archipelago {
                flight.return_to(&self.shell, keep_seat);
                if keep_seat {
                    let seat = flight.seat.compact;
                    to_pose = ShellPose { w: seat.width(), h: seat.height(), r: seat.height() * 0.5 };
                }
            } else {
                to_pose.w = flight.card_width;
            }
        }
        let (intent, direction, duration) = main_transition(old, next, self.side_focus.as_ref());
        self.shell.transition(to_pose, intent);
        if let Some(flight) = &mut self.side_focus {
            if flight.returning { flight.match_velocity(&self.shell); }
        }
        if self.main_outgoing_mode == next && self.main_content.reverse(duration) {
            self.main_outgoing_mode = old;
        } else if !self.main_content.begin(None, direction, duration) {
            self.main_outgoing_mode = old;
        }
        self.side_alpha.set_target(if matches!(next, IslandMode::Archipelago | IslandMode::Workspace) { 1.0 } else { 0.0 });
    }

    fn close_settings(&mut self, main_w: f32) {
        let target = if self.prev_mode == IslandMode::Workspace {
            IslandMode::Workspace
        } else {
            IslandMode::Archipelago
        };
        self.set_mode(target, main_w);
    }

    pub fn snap_mode(&mut self, mode: IslandMode, main_w: f32) {
        self.context_menu.leave_view();
        if self.mode != mode {
            self.timer_wheel = Default::default();
            self.scrollbars = Default::default();
            self.settings.hide_liquid();
            self.statistics_view.clear_liquid();
        }
        self.mode = mode;
        self.prev_mode = mode;
        self.side_focus = None;
        let pose = self.pose_for_mode(mode, main_w);
        self.shell.snap(pose);
        self.main_content.clear();
        self.side_alpha
            .snap(if matches!(mode, IslandMode::Archipelago | IslandMode::Workspace) { 1.0 } else { 0.0 });
    }

    pub(super) fn workspace_preview_hit(&self, tab: Option<usize>) -> Option<Rect> {
        let target = tab.map_or(ClickTarget::WorkspaceHeaderToSettings, ClickTarget::WorkspaceTab);
        self.buttons.iter().find(|button| button.target == target).map(|button| button.hit.bounds())
    }

    pub(crate) fn monitor_preview_hit(&self, key: &str) -> Option<Rect> {
        self.buttons.iter().find(|button| match (&button.target, key) {
            (ClickTarget::QuotaAccount(_), "account") | (ClickTarget::BoardBack, "back") |
            (ClickTarget::BoardMode(true), "ranking") | (ClickTarget::BoardStats, "stats") |
            (ClickTarget::TodayProject(_), "project") |
            (ClickTarget::TodaySession(_), "session") | (ClickTarget::OverviewBack, "overview-back") |
            (ClickTarget::OverviewWeatherRow, "overview-weather") | (ClickTarget::OverviewDeviceRow, "overview-devices") |
            (ClickTarget::WeatherSettings, "weather-settings") | (ClickTarget::WeatherRefresh, "weather-refresh") |
            (ClickTarget::OverviewMonitorRow, "overview-monitor") | (ClickTarget::MonitorSettings, "monitor-settings") |
            (ClickTarget::MonitorChannel(monitor::MonitorChannel::Memory), "monitor-memory") |
            (ClickTarget::MonitorChannel(monitor::MonitorChannel::Gpu), "monitor-gpu") |
            (ClickTarget::MonitorChannel(monitor::MonitorChannel::Disk), "monitor-disk") |
            (ClickTarget::MonitorChannel(monitor::MonitorChannel::Network), "monitor-net") |
            (ClickTarget::MonitorProcSort(monitor::ProcSort::Memory), "monitor-proc-mem") |
            (ClickTarget::MonitorProcSort(monitor::ProcSort::Gpu), "monitor-proc-gpu") => true,
            _ => false,
        }).map(|button| button.hit.bounds()).or_else(|| self.statistics_view.preview_hit(key))
    }

    pub(crate) fn monitor_workspace_visible(&self) -> bool {
        self.active_tab == 0 && matches!(self.overview_sub, OverviewSubView::Main | OverviewSubView::Monitor)
    }

    pub(crate) fn monitor_detail_visible(&self) -> bool {
        self.mode == IslandMode::Workspace
            && self.active_tab == 0
            && self.overview_sub == OverviewSubView::Monitor
    }

    pub(crate) fn preview_token_open(&self) -> bool { self.overview_sub == OverviewSubView::TodayTokens }

    pub(crate) fn monitor_preview_controls(&self) -> (usize, Option<Rect>) {
        (self.quota_page, self.buttons.iter().find(|button| button.target == ClickTarget::OverviewTokenRow).map(|button| button.hit.bounds()))
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx >= 4 || idx == self.active_tab {
            return;
        }
        self.clear_hold.cancel();
        self.context_menu.leave_view();
        self.scrollbars = Default::default();
        self.statistics_view.clear_liquid();
        let previous = self.active_tab;
        self.active_tab = idx;
        self.timer_wheel = Default::default();
        self.todo.blur();
        self.weather_picker.close();
        self.music_seek = None;
        if let Some(image) = self.workspace_picture.take() {
            self.workspace_push = Some(PageExchange::new(Some(image), previous, idx));
            self.board_mode_push = false;
        }
        self.board_content.clear();
        self.quota_drag = None;
        if idx != 2 {
            self.clip_search_focused = false;
            self.clip_kbd_active = false;
            self.clip_ime_composing.clear();
            self.clip_clear_slide.disarm();
            self.clip_select_view.clear();
            self.clip_image_preview = None;
            self.clip_thumb_last_click = None;
            self.clip_preview_last_click = None;
        }
        self.tab_slider.select(idx, 46.0, 42.0);

        // 切页时外壳平滑过渡到目标页真实高度
        if self.mode == IslandMode::Workspace {
            let target_pose = ShellPose {
                w: self.side_focus.as_ref().map_or_else(|| self.workspace_width(), |flight| flight.card_width),
                h: self.workspace_height(),
                r: metrics::WORKSPACE_R,
            };
            self.shell.transition(target_pose, ShellIntent::Settle(0.225));
        }
    }

    pub fn ime_anchor(&self) -> Option<(f32, f32)> {
        if self.viewing(IslandMode::AgentAsk) && self.question_anchor.is_some() { return self.question_anchor; }
        if self.todo.focused() && self.overview_sub == OverviewSubView::Todo && self.mode == IslandMode::Workspace && self.active_tab == 0 {
            return self.todo.anchor;
        }
        if self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::Weather {
            if let Some(anchor) = self.weather_picker.ime_anchor() {
                return Some(anchor);
            }
        }
        if self.mode == IslandMode::Settings {
            return self.settings.general_ime_anchor().or_else(|| self.settings.weather_ime_anchor())
                .or_else(|| self.settings.translation_ime_anchor())
                .or_else(|| self.settings.mail_ime_anchor())
                .or_else(|| self.settings.token_ime_anchor());
        }
        if self.mode == IslandMode::Workspace && self.active_tab == 3 && self.board_statistics {
            return self.statistics_view.ime_anchor().map(|rect| (rect.left + 10.0, rect.bottom + 4.0));
        }
        if self.mode == IslandMode::Workspace
            && self.active_tab == 2
            && self.clip_search_focused
            && !self.clip_search_rect.is_empty()
        {
            Some((
                self.clip_search_rect.left + 28.0,
                self.clip_search_rect.bottom + 4.0,
            ))
        } else {
            None
        }
    }

    fn accepts_file_drops(&self) -> bool {
        !self.context_menu.is_open() && match self.mode {
            IslandMode::Archipelago => self.side_focus.is_none(),
            IslandMode::Workspace => self.side_focus.as_ref().is_none_or(|flight| !flight.returning),
            _ => false,
        }
    }

    pub fn shelf_visible(&self) -> bool {
        self.mode == IslandMode::Workspace && self.active_tab == 1
    }

    pub fn shelf_feedback_visible(&self) -> bool {
        self.shelf_visible() || self.shelf_drop_feedback
    }

    pub fn file_drop_targets(&self) -> &FileDropTargets { &self.drop_targets }

    fn accepts_text_drops(&self, store: &ConfigStore) -> bool {
        store.plugin_on("translation") && !self.context_menu.is_open() && self.side_focus.is_none()
            && matches!(self.mode, IslandMode::Archipelago | IslandMode::Workspace | IslandMode::Translation)
    }

    fn start_translation(&mut self, text: String, target: Option<&str>, store: &ConfigStore) {
        self.translation_card.reset();
        self.translation.configure(&store.cfg);
        self.translation.start(text, target);
        self.translation_pointer_left = false;
        self.hover_close_timer = 0.0;
        let main_w = store.main_island_width_dip();
        self.set_mode(IslandMode::Translation, main_w);
        self.shell.retarget(self.pose_for_mode(IslandMode::Translation, main_w));
    }

    fn shelf_drop_at(&self) -> Option<ShelfDropTarget> {
        let (x, y) = self.file_hover.filter(|_| self.accepts_file_drops())?;
        if self.drop_targets.shelf.as_ref().is_some_and(|hit| hit.contains(x, y)) {
            Some(ShelfDropTarget::Side)
        } else if self.drop_targets.main.as_ref().is_some_and(|hit| hit.contains(x, y)) {
            Some(ShelfDropTarget::Main)
        } else { None }
    }

    pub fn wants_pointer_capture(&self) -> bool {
        self.sorting() || self.scrollbars.0.captured()
            || self.timer_wheel.captured()
            || self.shelf_press.is_some()
            || self.liquid.captured()
            || self.clip_clear_slide.captured()
            || self.statistics_view.liquid_captured()
            || self.settings.liquid_capture()
            || self.notice_press.is_some()
            || self.click_origin.is_some()
            || self.music_seek.is_some()
            || self.mail_body_view.dragging()
            || self.clip_select_view.dragging()
            || self.settings.mail_selecting()
            || self.pressed.as_ref().is_some_and(ClickTarget::is_clear_button)
    }

    pub fn clear_hold_active(&self) -> bool { self.clear_hold.holding().is_some() }

    pub fn pet_avatar_rect(&self) -> Option<Rect> {
        let mut visible = self.pet_avatar_rect.filter(|_| !self.context_menu.is_open())?;
        visible.intersect(self.overview_viewport).then_some(visible)
    }

    pub fn pet_avatar_at(&self, x: f32, y: f32) -> Option<Rect> {
        // Only the visible part can start a drag. Keep the original circle for the grab point.
        self.pet_avatar_rect().filter(|r| r.contains(Point::new(x, y)))?;
        self.pet_avatar_rect
    }

    pub fn pet_home_rect(&self) -> Rect { self.main_shell_rect }

    pub(crate) fn shell_radius(&self) -> f32 { self.shell.current.r }

    pub(crate) fn assets(&self) -> Rc<AssetLibrary> { self.assets.clone() }

    pub(crate) fn sync_original_progress(&mut self, progress: Option<crate::agent_progress::AgentProgress>) -> bool {
        if self.original_progress == progress { return false; }
        self.original_progress = progress;
        self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::Main
    }

    pub(crate) fn original_progress(&self) -> Option<&crate::agent_progress::AgentProgress> {
        self.original_progress.as_ref()
    }

    pub(crate) fn overview_agent_elapsed(&self, hud: &crate::agent_hub::AgentHudSummary,
        usage: &crate::token_usage::UsageSnapshot) -> Option<u64> {
        if self.mode != IslandMode::Workspace || self.active_tab != 0 || self.overview_sub != OverviewSubView::Main {
            return None;
        }
        let row = crate::agent_progress::display_progress(hud, self.original_progress(), usage)?;
        row.since.map(|since| crate::agent_hub::now_ms().saturating_sub(since) / 1000)
    }

    pub fn dismisses_on_outside_click(&self) -> bool {
        self.mode != IslandMode::Archipelago || self.context_menu.is_open()
    }

    pub fn notice_preview_hits(&self) -> Vec<HitShape> {
        self.buttons.iter().filter(|button| match &button.target {
            ClickTarget::SideActivity(id) => self.side_rendered.get(id).is_some_and(|item| agent_result_kind(item.kind)),
            ClickTarget::MainIsland => matches!(&self.compact_notice,
                Some(CompactNotice::Activity(banner)) if agent_result_kind(banner.kind)),
            _ => false,
        }).map(|button| button.hit.clone()).collect()
    }

    pub fn take_notice_focus_request(&mut self) -> bool {
        std::mem::take(&mut self.notice_focus_request)
    }

    pub fn music_detail_visible(&self) -> bool {
        self.music_artwork_visible() && self.overview_sub == OverviewSubView::Music
    }

    pub fn music_artwork_visible(&self) -> bool {
        self.mode == IslandMode::Workspace && self.active_tab == 0
            && matches!(self.overview_sub, OverviewSubView::Main | OverviewSubView::Music)
    }

    pub fn music_compact_visible(&self) -> bool {
        self.mode == IslandMode::Archipelago && self.side_focus.is_none()
            && self.compact_notice.is_none() && self.compact.contains(CompactWidget::Music)
    }

    pub fn set_window_focus(&mut self, focused: bool) {
        if self.window_focused && !focused { self.context_menu.close(); }
        self.window_focused = focused;
    }
    pub fn take_shelf_drag(&mut self) -> Option<(Vec<String>, HitShape)> { self.shelf_drag.take() }
    pub fn shelf_drag_return(&mut self, over: bool) { self.shelf_return_hint = over; }

    fn format_compact_tokens(n: u64) -> String {
        if n >= 1_000_000_000 {
            format!("{:.1}B", n as f64 / 1_000_000_000.0)
        } else if n >= 1_000_000 {
            format!("{:.1}M", n as f64 / 1_000_000.0)
        } else if n >= 1_000 {
            format!("{}K", (n as f64 / 1_000.0).round() as u64)
        } else {
            format!("{n}")
        }
    }

    fn register_btn(&mut self, rect: Rect, radius: f32, target: ClickTarget) {
        self.register_btn_in(rect, radius, target, rect);
    }

    // Clip the original outline. Rounding the intersection creates new corners at the scroll edge.
    fn register_btn_in(&mut self, rect: Rect, radius: f32, target: ClickTarget, mut visible: Rect) {
        if !visible.intersect(rect) { return; }
        if let Some(clip) = self.overview_clip {
            if !visible.intersect(clip) { return; }
        }
        let hit = HitShape::within(&outline(rect, radius), visible);
        self.buttons.push(ButtonZone { hit, target });
    }

    fn register_shell(&mut self, path: &skia_safe::Path, target: Option<ClickTarget>) {
        let hit = HitShape::from_path(path);
        if let Some(target) = target {
            self.buttons.push(ButtonZone { hit: hit.clone(), target });
        }
        self.hit_shapes.push(hit);
    }

    fn hit_test_buttons(&self, x: f32, y: f32) -> Option<ClickTarget> {
        if self.mode == IslandMode::Translation && !self.context_menu.is_open() && !self.text_hover
            && self.main_content.incoming_opacity() > 0.72 && self.main_shell_rect.contains(Point::new(x, y))
        {
            return self.translation_card.control_at(Point::new(x, y)).map(ClickTarget::TranslationControl);
        }
        self.buttons.iter().rev().find(|button| button.hit.contains(x, y))
            .map(|button| button.target.clone())
    }

    // Keep the original row mounted while its liquid button follows the pointer.
    // Release still uses the real pointer hit, so dragging away cancels the click.
    fn row_hover_target(&self) -> Option<&ClickTarget> {
        self.pressed.as_ref().filter(|_| self.liquid.captured()).or(self.hovered.as_ref())
    }

    fn clear_button_enabled(&self, target: &ClickTarget, _clipboard: &ClipboardStore, shelf: &FileShelfStore) -> bool {
        self.mode == IslandMode::Workspace && !self.context_menu.is_open()
            && !self.external_drag && self.file_hover.is_none()
            && matches!((target, self.active_tab), (ClickTarget::ShelfClear, 1) if !shelf.entries.is_empty())
    }

    pub(crate) fn set_overview_sub(&mut self, sub: OverviewSubView, main_w: f32) {
        if self.overview_sub == sub {
            return;
        }
        let depth = |s: &OverviewSubView| match s {
            OverviewSubView::Main => 0u8,
            OverviewSubView::MailReader { .. } => 2u8,
            _ => 1u8,
        };
        let entering = depth(&sub) >= depth(&self.overview_sub);
        if sub == OverviewSubView::TodayTokens { self.quota_usage_scroll = 0.0; }
        if sub == OverviewSubView::Devices {
            self.devices_scroll = 0.0;
            self.devices_scroll_max = 0.0;
        }
        if sub == OverviewSubView::Monitor { self.monitor_scroll = 0.0; }
        self.todo.blur();
        self.weather_picker.close();
        self.timer_wheel = Default::default();
        self.timer_detail = Default::default();
        self.overview_sub = sub;
        self.music_seek = None;
        self.mail_body_view.clear();
        self.workspace_opened_by_hover = false;
        if self.mode == IslandMode::Workspace && self.active_tab == 0 {
            self.context_menu.leave_view();
            let duration = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::WorkspacePanel)
            .motion(crate::design::motion::MotionRole::OpenDetail, self.reduced_motion).seconds;
            if entering || !self.board_content.reverse(duration) {
                let direction = if entering { FocusDirection::Open } else { FocusDirection::Close };
                if !self.board_content.active() {
                    if let Some(snapshot) = self.workspace_picture.take() {
                        self.board_content.remember(snapshot);
                    }
                }
                self.board_content.begin(None, direction, duration);
            }
            let target = self.pose_for_mode(IslandMode::Workspace, main_w);
            let intent = if entering { ShellIntent::BoardOpen } else { ShellIntent::BoardReturn };
            self.shell.transition(target, intent);
        }
    }

    pub(crate) fn sync_quota_height(&mut self, store: &ConfigStore, quota: &QuotaStore) {
        if self.mode != IslandMode::Workspace || self.active_tab != 3 || self.board_statistics || self.board_rankings { return; }
        let cards = crate::account_quota_view::cards(store, quota);
        let height = if let Some(key) = &self.board_account {
            cards.iter().find(|card| &card.key() == key).map(crate::account_quota_view::detail_height).unwrap_or(210.0)
        } else {
            self.quota_page_count = cards.len().div_ceil(crate::account_quota_view::PAGE_SIZE);
            if self.quota_page >= self.quota_page_count && self.quota_page > 0 {
                self.quota_page = self.quota_page_count.saturating_sub(1);
                self.quota_slider = TabSlider::new(self.quota_page, Self::QUOTA_STEP, Self::QUOTA_MARK);
                self.quota_drag = None;
            }
            crate::account_quota_view::rail_height(&cards, self.quota_page_count > 1) + 80.0
        }.min(490.0);
        let cached = if self.board_account.is_some() { &mut self.board_account_height } else { &mut self.quota_height };
        if (height - *cached).abs() > 0.5 {
            *cached = height;
            let pose = self.pose_for_mode(IslandMode::Workspace, store.main_island_width_dip());
            self.shell.retarget(pose);
        }
    }

    fn open_board_detail(&mut self, key: Option<String>, statistics: bool, width: f32) {
        self.context_menu.leave_view();
        let entering = statistics || key.is_some();
        let previous_detail = self.board_statistics || self.board_account.is_some();
        self.board_account = key;
        self.board_statistics = statistics;
        self.board_detail_scroll = 0.0;
        self.workspace_opened_by_hover = false;
        let duration = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::WorkspacePanel)
            .motion(crate::design::motion::MotionRole::AccountDetail, self.reduced_motion).seconds;
        if entering || !self.board_content.reverse(duration) {
            let direction = if entering { FocusDirection::Open } else { FocusDirection::Close };
            if !self.board_content.active() {
                if let Some(snapshot) = self.workspace_picture.take() { self.board_content.remember(snapshot); }
            }
            self.board_content.begin(None, direction, duration);
        }
        let pose = self.pose_for_mode(IslandMode::Workspace, width);
        let intent = if entering { ShellIntent::BoardOpen } else if previous_detail { ShellIntent::BoardReturn }
            else { ShellIntent::Settle(0.225) };
        self.shell.transition(pose, intent);
    }

    fn request_token_rounds(&mut self, quota: &QuotaStore, id: String) {
        if self.token_requests.contains_key(&id) || self.token_rounds.contains_key(&id) { return; }
        let stats = quota.usage.clone();
        let (send, recv) = std::sync::mpsc::channel();
        self.token_requests.insert(id.clone(), recv);
        std::thread::spawn(move || { let _ = send.send(stats.rounds(&id)); });
    }

    fn update_token_rounds(&mut self) -> bool {
        let ready: Vec<_> = self.token_requests.iter().filter_map(|(id, pending)|
            pending.try_recv().ok().map(|result| (id.clone(), result))).collect();
        if ready.is_empty() { return false; }
        for (id, result) in ready {
            self.token_requests.remove(&id);
            self.statistics_view.set_rounds(&id, result.clone());
            self.token_rounds.insert(id, std::sync::Arc::new(result));
        }
        true
    }

    const QUOTA_STEP: f32 = 22.0;
    const QUOTA_MARK: f32 = 14.0;

    fn quota_position(&self) -> f32 {
        let center = (self.quota_slider.left.value + self.quota_slider.right.value - Self::QUOTA_MARK) * 0.5;
        (center / Self::QUOTA_STEP).clamp(0.0, self.quota_page_count.saturating_sub(1) as f32)
    }

    fn step_quota_slider(&mut self, dt: f32, reduced: bool) {
        if let (Some((start, origin)), Some((x, _))) = (self.quota_drag, self.mouse_pos) {
            let delta = (start - x) / (self.quota_track.width() + crate::account_quota_view::GAP);
            let page = (origin + delta).clamp(0.0, self.quota_page_count.saturating_sub(1) as f32);
            let left = page * Self::QUOTA_STEP;
            self.quota_slider.left.snap(left);
            self.quota_slider.right.snap(left + Self::QUOTA_MARK);
        } else {
            self.quota_slider.select(self.quota_page, Self::QUOTA_STEP, Self::QUOTA_MARK);
            self.quota_slider.step(dt, reduced);
        }
    }

    fn flip_quota_page(&mut self, forward: bool) {
        self.quota_board_scroll = 0.0;
        self.quota_page = if forward {
            (self.quota_page + 1).min(self.quota_page_count.saturating_sub(1))
        } else {
            self.quota_page.saturating_sub(1)
        };
    }

    fn open_clip_image_preview(&mut self, id: Option<String>, main_w: f32) {
        if self.clip_image_preview == id {
            return;
        }
        self.context_menu.leave_view();
        let entering = id.is_some();
        self.clip_image_preview = id;
        self.clip_preview_last_click = None;
        self.clip_search_focused = false;
        self.clip_ime_composing.clear();
        self.clip_clear_slide.disarm();
        self.workspace_opened_by_hover = false;
        let duration = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::WorkspacePanel)
            .motion(crate::design::motion::MotionRole::ImagePreview, self.reduced_motion).seconds;
        if entering || !self.board_content.reverse(duration) {
            let direction = if entering { FocusDirection::Open } else { FocusDirection::Close };
            if !self.board_content.active() {
                if let Some(snapshot) = self.workspace_picture.take() {
                    self.board_content.remember(snapshot);
                }
            }
            self.board_content.begin(None, direction, duration);
        }
        let pose = self.pose_for_mode(IslandMode::Workspace, main_w);
        let intent = if entering { ShellIntent::BoardOpen } else { ShellIntent::BoardReturn };
        self.shell.transition(pose, intent);
    }

    fn return_workspace_detail(&mut self, main_w: f32) -> bool {
        if self.active_tab == 2 && self.clip_image_preview.is_some() {
            self.open_clip_image_preview(None, main_w);
            return true;
        }
        if self.active_tab == 3 && (self.board_statistics || self.board_account.is_some()) {
            self.open_board_detail(None, false, main_w);
            return true;
        }
        match self.active_tab {
            0 if self.overview_sub == OverviewSubView::Weather && self.weather_picker.open => {
                self.weather_picker.close();
            }
            0 if self.overview_sub != OverviewSubView::Main => {
                let parent = if matches!(self.overview_sub, OverviewSubView::MailReader { .. }) {
                    OverviewSubView::MailInbox
                } else {
                    OverviewSubView::Main
                };
                self.set_overview_sub(parent, main_w);
            }
            _ => return false,
        }
        true
    }

    fn handle_click(
        &mut self,
        target: ClickTarget,
        store: &mut ConfigStore,
        quota: &mut QuotaStore,
        clipboard: &mut ClipboardStore,
        shelf: &mut FileShelfStore,
        live: &mut LiveSources,
        engine: &mut ActivityEngine,
        links: &mut LinkActivityStore,
        sources: &mut ActivitySourcesBridge,
        hub: &AgentHub,
        downloads: &DownloadStore,
        mail: &mut MailStore,
    ) {
        let main_w = store.main_island_width_dip();
        if !matches!(target, ClickTarget::Todo(_)) {
            self.todo.blur();
        }
        if !matches!(
            target,
            ClickTarget::ClipSearchBox | ClickTarget::ClipClearQuery
        ) {
            self.clip_search_focused = false;
            self.clip_ime_composing.clear();
        }
        match target {
            ClickTarget::TranslationControl(_) => {
                use translation_card::CardAction;
                let Some((x, y)) = self.mouse_pos else { return; };
                if !store.plugin_on("translation") || self.mode != IslandMode::Translation { return; }
                match self.translation_card.click(Point::new(x, y)) {
                    Some(CardAction::Copy) => {
                        if let crate::translation::Phase::Done(text) = &self.translation.phase {
                            if clipboard.copy_raw_text(text, "译文已复制") { self.translation_card.mark_copied(); }
                        }
                    }
                    Some(CardAction::Retry | CardAction::Target(_)) if self.translation.source.is_empty() => {}
                    Some(action @ (CardAction::Retry | CardAction::Target(_))) => {
                        let lang = match action {
                            CardAction::Target(code) => code.to_owned(),
                            _ => self.translation.target.clone(),
                        };
                        self.start_translation(self.translation.source.clone(), Some(&lang), store);
                    }
                    _ => {}
                }
                self.shell.retarget(self.pose_for_mode(self.mode, main_w));
            }
            ClickTarget::MainIsland | ClickTarget::CompactTile(_) => {
                if self.mode == IslandMode::Archipelago {
                    // 主岛正在显示复制链接 5s 提示时：点击执行链接动作（夸克直连 / 普通进预览卡）
                    if links.banner.is_some() {
                        if links.click_banner() {
                            self.sync_link_card_height(links, main_w);
                            self.set_mode(IslandMode::LinkCard, main_w);
                        }
                        return;
                    }
                    // 主岛正在显示邮件验证码一键复制提示时：点击直接复制验证码
                    if let Some(otp) = mail.active_otp.clone() {
                        mail.copy_code(&otp.code);
                        return;
                    }
                    if let Some(banner) = engine.active_banner.take() {
                        if let Some(item) = engine.get(&banner.id).filter(|item| item.epoch == banner.epoch).cloned() {
                            if item.presentation == Presentation::Brief && item.kind != ActivityKind::Download {
                                engine.remove(&item.id);
                            } else {
                                let rect = self.main_shell_rect;
                                let seat = Seat { id: item.id.clone(), epoch: item.epoch, side: item.side,
                                    compact: rect, painted: rect, peek: 0.0, title_lines: 1 };
                                self.open_side(item, seat, store, true);
                            }
                        }
                        return;
                    }
                    if !self.shell.accepts_compact_input() {
                        return;
                    }
                    let selected = match target {
                        ClickTarget::CompactTile(widget) if self.compact.contains(widget) => Some(widget),
                        ClickTarget::CompactTile(_) => return,
                        _ => self.compact.single(),
                    };
                    if self.compact_lane.active() && selected.is_some_and(|widget| !self.compact.fixed(widget)) {
                        // The outgoing item is still visible. Do not launch its replacement.
                        return;
                    }
                    if let Some(CompactWidget::Timer(pomo)) = selected {
                        if timers::visible(store, pomo) {
                            self.open_timer(pomo, main_w);
                            return;
                        }
                    }
                    self.set_mode(IslandMode::Settings, main_w);
                }
            }
            ClickTarget::WorkspaceHeaderToSettings => {
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::SideActivity(id) => self.open_seated_activity(engine.get(&id), store),
            ClickTarget::OpenSideRun(id, epoch) =>
                self.open_seated_activity(engine.get(&id).filter(|item| item.epoch == epoch), store),
            ClickTarget::ActivityDrawer => {
                self.drawer_detail = None;
                self.drawer_home = (self.mode == IslandMode::Workspace).then_some(self.main_shell_rect);
                self.drawer_scroll = 0.0;
                self.side_peek.clear();
                self.set_mode(IslandMode::Drawer, main_w);
            }
            ClickTarget::OpenDrawerItem(id, epoch) => {
                if !self.drawer_rows.iter().any(|row| row.id == id && row.epoch == epoch) { return; }
                let Some(item) = engine.get(&id).filter(|item| item.epoch == epoch).cloned() else { return };
                if item.kind == ActivityKind::TodoList {
                    self.select_tab(0);
                    self.open_todo(store, main_w);
                    self.set_mode(IslandMode::Workspace, main_w);
                    return;
                }
                if item.kind == ActivityKind::FileShelf {
                    self.select_tab(1);
                    self.set_mode(IslandMode::Workspace, main_w);
                    return;
                }
                self.drawer_detail = Some(DrawerSelection { item, viewed: false });
                self.notice_scroll = 0.0;
                self.notice_files_expanded = false;
                self.notice_agent = None;
                self.notice_otp_copied = None;
                self.download_scroll = 0.0;
                self.shell.transition(self.pose_for_mode(IslandMode::Drawer, main_w), ShellIntent::SideExpand);
            }
            ClickTarget::CloseDrawer => {
                self.set_mode(IslandMode::Archipelago, main_w);
            }
            ClickTarget::DrawerBack => {
                self.close_drawer_detail(main_w);
            }
            ClickTarget::SetActivityHidden(id, epoch, hidden) => {
                if engine.set_hidden(&id, epoch, hidden) && hidden { self.side_peek.clear(); }
                self.context_menu.close();
            }
            ClickTarget::OpenActivitySource => {
                self.notice_source_requested();
                let Some(item) = self.activity_detail() else { return; };
                match item.kind {
                    ActivityKind::QqNotice => crate::messenger::open("qq", None, Vec::new()),
                    ActivityKind::WeChatAttention => {
                        if let NoticePayload::Messages(rows) = &item.payload {
                            crate::messenger::open_wechat(rows);
                        }
                    }
                    _ => return,
                }
                // A failed activation leaves the card and its receipt intact.
                // Native foreground tracking handles a confirmed visit.
            }
            ClickTarget::OpenQqConversation(id) => {
                self.notice_source_requested();
                if let Some(NoticePayload::Messages(messages)) = self.activity_detail().map(|item| &item.payload) {
                    crate::messenger::open_conversation(&id, messages);
                }
            }
            ClickTarget::ToggleAgentResultFiles(id, epoch) => {
                let selected = self.activity_detail().is_some_and(|item| matches!(&item.payload, NoticePayload::Agents(rows)
                    if (if item.kind == ActivityKind::AgentGroup { self.selected_agent_receipt(rows) } else { rows.first() })
                        .is_some_and(|row| row.id == id && row.epoch == epoch && row.context.files.len() > 3)));
                if selected {
                    self.notice_files_expanded = !self.notice_files_expanded;
                    self.notice_scroll = if self.notice_files_expanded { f32::MAX } else { 0.0 };
                }
            }
            ClickTarget::ViewAgentReceipt(id, epoch) => {
                if self.activity_detail().is_some_and(|item| item.kind == ActivityKind::AgentGroup
                    && matches!(&item.payload, NoticePayload::Agents(rows) if rows.iter().any(|row| row.id == id && row.epoch == epoch)))
                {
                    self.notice_agent = Some((id, epoch));
                    self.notice_files_expanded = false;
                    self.notice_scroll = 0.0;
                }
            }
            ClickTarget::BackToAgentReceipts => {
                self.notice_agent = None;
                self.notice_files_expanded = false;
                self.notice_scroll = 0.0;
            }
            ClickTarget::OpenAgentResult(id, epoch) => {
                let selected = self.activity_detail().is_some_and(|item| self.receipt_target(item, &id, epoch));
                // jump_to_result consumes only the selected epoch. Antigravity
                // waits for its foreground observer to confirm the handoff.
                if !selected { return; }
                self.notice_source_requested();
                if !hub.jump_to_result(&id, epoch) { return; }
                if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
                else { self.set_mode(IslandMode::Archipelago, main_w); }
            }
            ClickTarget::OpenNoticeMail(account, uid) => {
                self.notice_source_requested();
                let is_agent_notice = self.activity_detail().is_some_and(|item| item.id.starts_with("mail-agent:"));
                if is_agent_notice {
                    if !self.finish_mail_notice(engine, sources, &account, uid) { return; }
                    self.side_focus = None;
                    self.drawer_detail = None;
                    self.settings.open_mail_letter(mail.engine(), account, "inbox".into(), uid as u32);
                    self.set_mode(IslandMode::Settings, main_w);
                } else if let Some(entry) = mail.entries.iter().find(|entry| entry.account_id == account && entry.uid == uid).cloned() {
                    if !self.finish_mail_notice(engine, sources, &account, uid) { return; }
                    let body = self.start_mail_read(mail, &entry);
                    self.side_focus = None;
                    self.drawer_detail = None;
                    self.select_tab(0);
                    self.mail_body_scroll = 0.0;
                    self.set_overview_sub(OverviewSubView::MailReader {
                        account_id: account, uid, subject: entry.subject, from: entry.from_name,
                        from_addr: entry.from_addr, date: entry.date_label, otp: entry.otp,
                        attachments_count: 0, body, html: String::new(), inline_images: serde_json::Value::Null,
                    }, main_w);
                    self.set_mode(IslandMode::Workspace, main_w);
                }
            }
            ClickTarget::WarningRow(_) => {}
            ClickTarget::AckNotice(id, epoch) => {
                if let Some(kind) = engine.get(&id).filter(|item| item.epoch == epoch).map(|item| item.kind) {
                    if matches!(kind, ActivityKind::QuotaLow | ActivityKind::QuotaReset) {
                        engine.remove_ended(&id);
                    } else {
                        engine.acknowledge_warning(&id);
                    }
                    if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
                    else { self.set_mode(IslandMode::Archipelago, main_w); }
                }
            }
            ClickTarget::JumpQuotaApp(id, epoch) => {
                let Some(item) = engine.get(&id).filter(|item| item.epoch == epoch) else { return };
                let NoticePayload::Quota(notice) = &item.payload else { return };
                if hub.jump_to_agent(&notice.agent_id) {
                    engine.remove_ended(&id);
                    self.side_focus = None;
                    self.drawer_detail = None;
                    self.set_mode(IslandMode::Archipelago, main_w);
                }
            }
            ClickTarget::OpenQuotaNotice(id, epoch, account_key) => {
                let Some(item) = engine.get(&id).filter(|item| item.epoch == epoch) else { return };
                if !matches!(&item.payload, NoticePayload::Quota(q) if q.account_key == account_key) { return; }
                engine.remove_ended(&id);
                self.side_focus = None;
                self.drawer_detail = None;
                self.select_tab(3);
                self.board_rankings = false;
                self.board_statistics = false;
                self.board_detail_scroll = 0.0;
                let cards = crate::account_quota_view::cards(store, quota);
                if let Some(card) = cards.iter().find(|card| card.key() == account_key) {
                    self.board_account_height = crate::account_quota_view::detail_height(card).min(490.0);
                    self.board_account = Some(account_key);
                } else {
                    self.board_account = None;
                }
                self.set_mode(IslandMode::Workspace, main_w);
            }
            ClickTarget::AckWarning(id) => {
                engine.acknowledge_warning(&id);
            }
            ClickTarget::ReopenWarnings => {
                engine.reopen_warnings();
            }
            ClickTarget::LinkOpenViewing => {
                if links.viewing.as_ref().is_some_and(|link| link.client.is_some()) {
                    links.choosing = !links.choosing;
                    self.sync_link_card_height(links, main_w);
                } else if links.open_viewing(false) {
                    self.set_mode(IslandMode::Archipelago, main_w);
                } else {
                    self.sync_link_card_height(links, main_w);
                }
            }
            ClickTarget::LinkOpenClient | ClickTarget::LinkOpenBrowser => {
                if links.open_viewing(target == ClickTarget::LinkOpenClient) {
                    self.set_mode(IslandMode::Archipelago, main_w);
                } else {
                    self.sync_link_card_height(links, main_w);
                }
            }
            ClickTarget::Question(key, action) => self.question_action(key, action, hub, main_w),
            ClickTarget::AgentAskDecision(key, decision) => {
                let Some(ask) = self.active_ask(hub).filter(|a| a.key() == key && !a.sending) else { return };
                let handled = match decision {
                    "answer" => hub.open_notice(&ask),
                    "dismiss" if !ask.can_decide && !ask.direct => hub.resolve_ask(key.id, decision),
                    "allow" | "deny" if ask.can_decide => hub.resolve_ask(key.id, decision),
                    _ => false,
                };
                if !handled { return; }
                if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
                else { self.set_mode(IslandMode::Archipelago, main_w); }
            }
            ClickTarget::AgentJumpSession(sid) => {
                hub.jump_to_session(&sid);
                self.set_mode(IslandMode::Archipelago, main_w);
            }
            ClickTarget::DownloadFilter(src) => {
                self.download_filter = src;
                self.download_scroll = 0.0;
            }
            ClickTarget::DownloadTaskAction(src, id, action) => {
                let _ = downloads.enqueue_action(&src, &id, action);
            }
            ClickTarget::DownloadTaskReveal(src, id) => {
                downloads.reveal_task(&src, &id);
            }
            ClickTarget::DownloadOpenManager(src) => {
                DownloadStore::open_source_manager(&src);
            }
            ClickTarget::WorkspaceTab(i) => self.select_tab(i),
            ClickTarget::OverviewTokenRow => self.set_overview_sub(OverviewSubView::TodayTokens, main_w),
            ClickTarget::OverviewMusicRow => self.set_overview_sub(OverviewSubView::Music, main_w),
            ClickTarget::MusicTransport(action) => live.run_music_action(action),
            ClickTarget::MusicLyricSeek(track, position) => {
                if self.music_detail_visible() && MusicTrack::current(&live.music).as_ref() == Some(&track) {
                    self.music_lyrics.on_seek();
                    live.run_music_action(MusicAction::Seek(position));
                }
            }
            ClickTarget::MusicSeek => {},
            ClickTarget::QuotaPage(index) => {
                self.quota_page = index.min(self.quota_page_count.saturating_sub(1));
                self.quota_board_scroll = 0.0;
            }
            ClickTarget::BoardMode(rankings) => {
                if self.board_rankings != rankings {
                    self.workspace_push = Some(PageExchange::new(
                        self.workspace_picture.take(), usize::from(self.board_rankings), usize::from(rankings)));
                    self.board_mode_push = true;
                    self.board_rankings = rankings;
                    self.board_slider.select(usize::from(rankings), 52.5, 52.5);
                    self.shell.transition(self.pose_for_mode(IslandMode::Workspace, main_w), ShellIntent::Settle(0.225));
                }
            }
            ClickTarget::BoardStats => self.open_board_detail(None, true, main_w),
            ClickTarget::BoardBack => self.open_board_detail(None, false, main_w),
            ClickTarget::QuotaAccount(key) => {
                self.board_account_height = crate::account_quota_view::cards(store, quota).iter()
                    .find(|card| card.key() == key).map_or(210.0, crate::account_quota_view::detail_height).min(490.0);
                self.open_board_detail(Some(key), false, main_w);
            }
            ClickTarget::QuotaSwitch(id) => quota.switch_codex(&id),
            ClickTarget::TodayProject(id) => {
                // Keep the clicked project in view when a previous group above it collapses.
                let index = quota.usage.statistics["todayProjects"].as_array().and_then(|groups|
                    groups.iter().position(|row| row["id"].as_str() == Some(&id)));
                if let Some(index) = index { self.quota_usage_scroll = index as f32 * 31.0; }
                self.today_project = (self.today_project.as_ref() != Some(&id)).then_some(id);
                self.today_session = None;
                self.today_disclosure.snap(0.0);
            }
            ClickTarget::TodaySession(id) => {
                if self.today_session.as_ref() == Some(&id) && self.today_disclosure.target > 0.0 {
                    self.today_disclosure.set_target(0.0);
                } else {
                    self.today_session = Some(id.clone());
                    self.today_shown = 8;
                    self.today_disclosure.snap(0.0);
                    self.today_disclosure.set_target(1.0);
                    self.request_token_rounds(quota, id);
                }
            }
            ClickTarget::TodayMore(id) => {
                if self.today_session.as_ref() == Some(&id) { self.today_shown += 8; }
            }
            ClickTarget::OverviewWeatherRow => {
                self.set_overview_sub(OverviewSubView::Weather, main_w);
            }
            ClickTarget::OverviewMonitorRow => self.set_overview_sub(OverviewSubView::Monitor, main_w),
            ClickTarget::OverviewTimerRow(pomo) => {
                if store.plugin_on(timers::plugin(pomo)) { self.open_timer(pomo, main_w); }
            }
            ClickTarget::Timer(pomo, action) => {
                let previous = live.timer_for(pomo).map(|timer| timer.run);
                self.timer_action(pomo, action, store, live);
                if self.mode == IslandMode::Workspace {
                    if let Some(timer) = live.timer_for(pomo).filter(|timer| Some(timer.run) != previous) {
                        self.pending_timer_seats.insert(timers::activity(pomo), timer.run);
                    }
                }
            }
            ClickTarget::TimerSettings(pomo) => {
                self.settings.open_plugin_settings(timers::plugin(pomo));
                self.side_focus = None;
                self.drawer_detail = None;
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::OverviewTodoRow if store.cfg.todo_overview_visible() => {
                self.open_todo(store, main_w);
            }
            ClickTarget::Todo(action) => self.todo.click(action, store),
            ClickTarget::TodoSettings => {
                self.settings.open_plugin_settings(crate::todo::ID);
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::TodoNoticeComplete(id) => self.resolve_todo_notice(store, engine, sources, id, None),
            ClickTarget::TodoNoticeSnooze(id, delay) => self.resolve_todo_notice(store, engine, sources, id, Some(delay)),
            ClickTarget::TodoNoticeRow(_) => {}
            ClickTarget::OverviewTodoRow => {}
            ClickTarget::MonitorChannel(channel) => self.select_monitor_channel(channel),
            ClickTarget::MonitorProcSort(sort) => self.select_monitor_proc_sort(sort),
            ClickTarget::MonitorProcess(_, pids) => {
                crate::jump_native::activate_process_window(&pids);
            }
            ClickTarget::MonitorToggleStorage => {
                if self.monitor_scroll_max > 1.0 {
                    self.monitor_scroll = if self.monitor_scroll > 4.0 {
                        0.0
                    } else {
                        self.monitor_scroll_max
                    };
                }
            }
            ClickTarget::MonitorSettings => {
                self.settings.open_plugin_settings("monitor");
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::WeatherRefresh => live.refresh_weather(),
            ClickTarget::WeatherSettings => {
                self.weather_picker.close();
                self.settings.open_plugin_settings("weather");
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::WeatherTogglePicker => self.weather_picker.toggle(),
            ClickTarget::WeatherDismissPicker => self.weather_picker.dismiss(),
            ClickTarget::WeatherPickerSurface => {}
            ClickTarget::WeatherPickerField => self.weather_picker.focus(),
            ClickTarget::WeatherPickerClear => self.weather_picker.clear_query(),
            ClickTarget::WeatherToggleDistricts(code) => self.weather_picker.toggle_districts(code),
            ClickTarget::WeatherToggleFavorite(place) => { store.toggle_weather_saved_place(&place); }
            ClickTarget::WeatherPickPlace(place) => {
                let same = store.cfg.plugins.get("weather").and_then(|e| e.at.as_deref()) == Some(place.coords.as_str());
                store.set_weather_city(&place.name, &place.coords, &place.region);
                if same && live.weather.error.is_some() {
                    live.refresh_weather();
                } else {
                    live.configure_weather(&place.name, &place.coords);
                }
                self.weather_picker.dismiss();
            }
            ClickTarget::OverviewDeviceRow => {
                self.set_overview_sub(OverviewSubView::Devices, main_w);
            }
            ClickTarget::OverviewMailRow => {
                self.mail_scroll = 0.0;
                self.set_overview_sub(OverviewSubView::MailInbox, main_w);
            }
            ClickTarget::OverviewBack => { self.return_workspace_detail(main_w); }
            ClickTarget::MailToggleUnreadOnly => {
                self.mail_unread_only = !self.mail_unread_only;
                self.mail_scroll = 0.0;
            }
            ClickTarget::MailOpenLetter(acc, uid) => {
                if let Some(entry) = mail.entries.iter().find(|e| e.account_id == acc && e.uid == uid) {
                    let body = self.start_mail_read(mail, entry);
                    self.mail_body_scroll = 0.0;
                    self.set_overview_sub(OverviewSubView::MailReader {
                        account_id: acc, uid, subject: entry.subject.clone(), from: entry.from_name.clone(),
                        from_addr: entry.from_addr.clone(), date: entry.date_label.clone(),
                        otp: entry.otp.clone(), attachments_count: 0, body,
                        html: String::new(), inline_images: serde_json::Value::Null,
                    }, main_w);
                }
            }
            ClickTarget::MailCopyOtp(code) => {
                if mail.copy_code(&code) {
                    self.notice_otp_copied = Some(code.clone());
                    self.mail_otp_copied = Some((code, 1.8));
                }
            }
            ClickTarget::MailOpenSettings(target) => {
                match target {
                    Some((acc, uid)) => self.settings.open_mail_letter(mail.engine(), acc, "inbox".into(), uid as u32),
                    None => self.settings.open_mail_inbox(mail.engine(), self.mail_unread_only),
                }
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::MailCopyAddr(addr) => {
                if !addr.is_empty() && crate::clipboard_store::write_text_to_clipboard(&addr) {
                    self.mail_copy_toast = Some(("已复制邮箱地址".into(), 1.6));
                }
            }
            ClickTarget::MailCopySelected => {
                if self.mail_body_view.copy_selection().is_some() {
                    self.mail_copy_toast = Some(("已复制选中内容".into(), 1.6));
                }
            }
            ClickTarget::OpenSettingsAgentTab => {
                self.settings.select_tab(AGENTS_TAB);
                self.set_mode(IslandMode::Settings, main_w);
            }
            ClickTarget::ShelfAddFiles => {
                self.workspace_opened_by_hover = false;
                shelf.open_native_picker();
            }
            ClickTarget::ShelfCopySelected => shelf.copy_files(None),
            ClickTarget::ShelfCopySelectedPaths => shelf.copy_paths(None),
            ClickTarget::ShelfClearSelection => shelf.clear_selection(),
            ClickTarget::ShelfRefresh => shelf.refresh(),
            ClickTarget::ShelfClear => {},
            ClickTarget::ClipClearAll => {
                if !clipboard.items.is_empty() {
                    self.workspace_opened_by_hover = false;
                    if self.clip_query.is_empty() {
                        self.clip_search_focused = false;
                        self.clip_ime_composing.clear();
                    }
                    self.clip_clear_slide.arm();
                }
            }
            ClickTarget::ShelfRow(i) => shelf.open_at(i),
            ClickTarget::ShelfContext(_) => {} // Only registered for secondary clicks.
            ClickTarget::ShelfToggle(i) => shelf.select_at(i, true, false),
            ClickTarget::ShelfCopyPath(i) => shelf.copy_paths(Some(i)),
            ClickTarget::ShelfReveal(i) => shelf.reveal_at(i),
            ClickTarget::ShelfCopyOne(i) => shelf.copy_files(Some(i)),
            ClickTarget::ShelfRemove(i) => shelf.remove_at(i),
            ClickTarget::PassiveToolbarControl => {}
            ClickTarget::ClipSearchBox => {
                self.clip_clear_slide.disarm();
                self.workspace_opened_by_hover = false;
                self.clip_search_focused = true;
                self.clip_kbd_active = true;
            }
            ClickTarget::ClipClearQuery => {
                if !self.clip_query.is_empty() || !self.clip_ime_composing.is_empty() {
                    self.clip_query.clear();
                    self.clip_ime_composing.clear();
                    self.clip_selected_idx = 0;
                    self.clip_scroll = 0.0;
                } else {
                    self.clip_search_focused = false;
                    self.clip_kbd_active = false;
                }
            }
            ClickTarget::ClipToggleRecord => clipboard.toggle_enabled(),
            ClickTarget::ClipRowCopy(id) => {
                if clipboard.copy_by_id(&id) {
                    self.clip_copied_feedback = Some((id, 1.5));
                }
            }
            ClickTarget::ClipRowCopyBtn(id) => {
                let selected = if self.clip_expanded_id.as_deref() == Some(id.as_str()) {
                    self.clip_select_view.selected_text().map(str::to_owned)
                } else {
                    None
                };
                if let Some(sel) = selected.filter(|s| !s.is_empty()) {
                    let count = sel.chars().count();
                    if clipboard.copy_raw_text(&sel, format!("已复制选中内容（{count} 字）")) {
                        self.clip_copied_feedback = Some((id, 1.5));
                    }
                } else if clipboard.copy_by_id(&id) {
                    self.clip_copied_feedback = Some((id, 1.5));
                }
            }
            ClickTarget::ClipRowPaste(id) => {
                if clipboard.paste_by_id(&id) {
                    self.clip_copied_feedback = Some((id, 1.5));
                    self.set_mode(IslandMode::Archipelago, main_w);
                }
            }
            ClickTarget::ClipRowExpand(id) => {
                self.clip_select_view.clear();
                self.clip_expand_scroll = 0.0;
                self.clip_expand_scroll_max = 0.0;
                if self.clip_expanded_id.as_deref() == Some(id.as_str()) {
                    self.clip_expanded_id = None;
                } else {
                    self.clip_expanded_id = Some(id);
                }
            }
            ClickTarget::ClipRowImage(id) => {
                let now = Instant::now();
                let is_double = self.clip_thumb_last_click.as_ref().is_some_and(|(last_id, at)| {
                    last_id == &id && now.duration_since(*at) <= Duration::from_millis(420)
                });
                if is_double {
                    self.clip_thumb_last_click = None;
                    if clipboard.items.iter().any(|it| it.id == id && it.kind == "image") {
                        self.open_clip_image_preview(Some(id), main_w);
                    }
                } else {
                    // 左侧缩略图专用于双击看图，首次点击仅记录双击计时，不触发复制与顶部「已复制」提示。
                    self.clip_thumb_last_click = Some((id, now));
                }
            }
            ClickTarget::ClipImageBack => {
                self.open_clip_image_preview(None, main_w);
            }
            ClickTarget::ClipImageCopy(id) => {
                if clipboard.copy_by_id(&id) {
                    self.clip_copied_feedback = Some((id, 1.5));
                }
            }
            ClickTarget::ClipImageOpenExternal(id) => {
                if clipboard.open_image_by_id(&id) {
                    self.open_clip_image_preview(None, main_w);
                    self.set_mode(IslandMode::Archipelago, main_w);
                } else {
                    clipboard.set_status("无法打开图片文件");
                }
            }
            ClickTarget::ClipImageCanvas(_) => {
                let now = Instant::now();
                let is_double = self
                    .clip_preview_last_click
                    .is_some_and(|at| now.duration_since(at) <= Duration::from_millis(420));
                if is_double {
                    self.open_clip_image_preview(None, main_w);
                } else {
                    self.clip_preview_last_click = Some(now);
                }
            }
            ClickTarget::ClipRowDelete(id) => {
                if self.clip_expanded_id.as_deref() == Some(id.as_str()) {
                    self.clip_expanded_id = None;
                    self.clip_select_view.clear();
                    self.clip_expand_scroll = 0.0;
                    self.clip_expand_scroll_max = 0.0;
                }
                if self.clip_image_preview.as_deref() == Some(id.as_str()) {
                    self.open_clip_image_preview(None, main_w);
                }
                if self.clip_copied_feedback.as_ref().is_some_and(|(fid, _)| fid == &id) {
                    self.clip_copied_feedback = None;
                }
                clipboard.delete_by_id(&id);
                let remaining = clipboard.filtered_indices(&self.clip_query).len();
                if remaining == 0 {
                    self.clip_selected_idx = 0;
                    self.clip_scroll = 0.0;
                } else {
                    self.clip_selected_idx = self.clip_selected_idx.min(remaining - 1);
                }
            }

        }
    }

    fn finish_mail_notice(&self, engine: &mut ActivityEngine, sources: &mut ActivitySourcesBridge,
        account: &str, uid: u64) -> bool {
        let Some(item) = self.activity_detail() else { return false };
        let NoticePayload::Mail(rows) = &item.payload else { return false };
        let Some(mail) = rows.iter().find(|entry| entry.account_id == account && entry.uid == uid)
            else { return false };
        sources.consume_mail(std::slice::from_ref(mail));
        if rows.len() == 1 && engine.get(&item.id).is_some_and(|live| live.epoch == item.epoch) {
            engine.remove(&item.id);
        }
        true
    }

    pub fn on_input(
        &mut self,
        event: InputEvent,
        store: &mut ConfigStore,
        quota: &mut QuotaStore,
        clipboard: &mut ClipboardStore,
        shelf: &mut FileShelfStore,
        live: &mut LiveSources,
        engine: &mut ActivityEngine,
        links: &mut LinkActivityStore,
        sources: &mut ActivitySourcesBridge,
        hub: &AgentHub,
        downloads: &DownloadStore,
        mail: &mut MailStore,
    ) {
        self.sync_control_mode(store.cfg.liquid_controls, self.reduced_motion);
        self.caret_blink.input(&event);
        let main_w = store.main_island_width_dip();
        // An entire card or row can still be under the cursor after a drag.
        // Cancelling the click must not stop text selection or native file drags.
        match &event {
            InputEvent::MouseDown(x, y) => {
                self.click_origin = (!self.context_menu.is_open()
                    && (self.viewing(IslandMode::ActivityCard) || self.viewing(IslandMode::AgentAsk)))
                    .then_some((*x, *y));
            }
            InputEvent::MouseMove(x, y) | InputEvent::MouseUp(x, y) => {
                if self.click_origin.is_some_and(|(a, b)| (a - x).hypot(b - y) > 5.0) {
                    self.pressed = None;
                    self.click_origin = None;
                }
                if matches!(event, InputEvent::MouseUp(..)) { self.click_origin = None; }
            }
            InputEvent::MouseWheel(_) | InputEvent::WindowBlur | InputEvent::PointerCaptureLost
            | InputEvent::ExternalDrag(true) | InputEvent::KeyEscape | InputEvent::RightClick(..) => {
                if self.click_origin.take().is_some() { self.pressed = None; }
                self.shelf_press = None;
            }
            _ => {}
        }
        if !self.context_menu.is_open() && self.question_input(&event, hub, main_w) { return; }
        if self.overview_input(&event, store) { return; }
        if self.timer_wheel.captured() && matches!(event, InputEvent::PointerCaptureLost | InputEvent::WindowBlur
            | InputEvent::ExternalDrag(true) | InputEvent::RightClick(..)) {
            self.timer_wheel = Default::default();
        }
        if self.context_input(&event, store, quota, clipboard, shelf, live, engine, links, sources, hub, downloads, mail) {
            return;
        }
        if !self.external_drag && self.file_hover.is_none() {
            if let Some((area, offset)) = self.scrollbars.input(&event) {
                self.mouse_pos = self.scrollbars.0.pointer().map(|p| (p.x, p.y));
                match area {
                    ScrollArea::Overview => self.overview_scroll = offset,
                    ScrollArea::Todo => self.todo.scroll = offset,
                    ScrollArea::Monitor => self.monitor_scroll = offset,
                    ScrollArea::Today => self.quota_usage_scroll = offset,
                    ScrollArea::Mail => self.mail_scroll = offset,
                    ScrollArea::MailBody => self.mail_body_scroll = offset,
                    ScrollArea::Notice => self.notice_scroll = offset,
                    ScrollArea::Clipboard => self.clip_scroll = offset,
                    ScrollArea::ClipBody => self.clip_expand_scroll = offset,
                    ScrollArea::Shelf => self.shelf_scroll = offset,
                    ScrollArea::Drawer => self.drawer_scroll = offset,
                    ScrollArea::Devices => self.devices_scroll = offset,
                    ScrollArea::Download => self.download_scroll = offset,
                    ScrollArea::Quota => self.quota_board_scroll = offset,
                    ScrollArea::Account => self.board_detail_scroll = offset,
                    ScrollArea::WeatherPicker => self.weather_picker.scroll = offset,
                }
                self.pressed = None;
                self.hovered = None;
                self.workspace_opened_by_hover = false;
                return;
            }
            if self.mode == IslandMode::Settings && self.settings.scrollbar_input(&event) { return; }
        }
        if self.mode == IslandMode::Workspace && self.active_tab == 0
            && self.overview_sub == OverviewSubView::Todo && store.plugin_on(crate::todo::ID)
            && self.todo.on_key(&event, store, self.hovered.as_ref().and_then(todo::todo_row)) {
            return;
        }
        if self.mode == IslandMode::Workspace && self.active_tab == 0
            && self.overview_sub == OverviewSubView::Weather
            && self.weather_picker.on_key(&event) {
            return;
        }
        if self.timer_input(&event, store, live) { return; }
        if self.mode == IslandMode::Settings
            && (self.settings.glass_select_key(&event)
                || self.settings.general_key(&event, store) || self.settings.weather_key(&event)
                || self.settings.translation_key(&event, store)
                || self.settings.mail_key(&event, mail.engine()) || self.settings.token_key(&event, &store.cfg))
        {
            return;
        }
        if self.mode == IslandMode::Workspace
            && self.active_tab == 3
            && (self.board_statistics || self.board_rankings)
            && !self.liquid.captured()
        {
            use crate::token_statistics_view::StatisticsAction;
            let action = self.statistics_view.on_input(&event);
            match action {
                StatisticsAction::None => {}
                StatisticsAction::Handled => return,
                StatisticsAction::Back => { self.return_workspace_detail(main_w); return; }
                StatisticsAction::RequestRounds { id, .. } => {
                    if let Some(result) = self.token_rounds.get(&id) {
                        self.statistics_view.set_rounds(&id, (**result).clone());
                    } else {
                        self.request_token_rounds(quota, id);
                    }
                    return;
                }
            }
        }
        if let Some(flight) = self.side_focus.as_ref().filter(|flight|
            !(flight.from_main && flight.returning && self.shell.arrived())) {
            if matches!(event, InputEvent::TrayLeftClick | InputEvent::TrayRightClick | InputEvent::KeyChar(_))
                || (flight.returning && matches!(event, InputEvent::MouseDown(..) | InputEvent::MouseUp(..) | InputEvent::KeySpace)) {
                return;
            }
        }
        match event {
            InputEvent::ClipboardChanged => {
                if let Some(text) = clipboard.on_system_clipboard_update(store.cfg.clipboard_links) {
                    links.on_copied_text(&text);
                }
            }
            InputEvent::RecordKey { .. } => {}
            InputEvent::GlobalShortcut(action) => {
                use crate::shortcuts::Action;
                match action {
                    Action::Approve | Action::Deny => {
                        let target = if self.viewing(IslandMode::AgentAsk) { self.active_ask(hub) } else { hub.summary().top_ask };
                        if let Some(ask) = target.filter(|a| a.can_decide) {
                            let decision = if action == Action::Approve { "allow" } else { "deny" };
                            if hub.resolve_ask(ask.ask_id, decision) && self.viewing(IslandMode::AgentAsk) {
                                if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
                                else { self.set_mode(IslandMode::Archipelago, main_w); }
                            }
                        }
                    }
                    Action::Stay => {
                        store.cfg.island_hide_under = !store.cfg.island_hide_under;
                        store.save();
                    }
                    Action::Island | Action::Clipboard if self.side_focus.is_none()
                        && matches!(self.mode, IslandMode::Archipelago | IslandMode::Workspace) =>
                    {
                        self.workspace_opened_by_hover = false;
                        if action == Action::Island && self.mode == IslandMode::Workspace {
                            self.set_mode(IslandMode::Archipelago, main_w);
                        } else {
                            self.set_mode(IslandMode::Workspace, main_w);
                            if action == Action::Clipboard {
                                self.select_tab(2);
                                self.clip_clear_slide.disarm();
                                self.clip_search_focused = true;
                                self.clip_kbd_active = true;
                                self.notice_focus_request = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            InputEvent::WeChatAttention(hwnd) => {
                crate::messenger::wechat_attention(hwnd, store.cfg.wechat_notifications);
            }
            InputEvent::MessengerForeground(app) => {
                crate::messenger::foreground(app);
            }
            InputEvent::FileDragHover(at) => {
                self.file_hover = at;
                self.hover_open_timer = 0.0;
            }
            InputEvent::TextDragHover(active) => {
                self.text_hover = active && self.accepts_text_drops(store);
                if self.text_hover {
                    self.text_hover_size = (self.main_shell_rect.width().max(202.0), self.main_shell_rect.height().max(38.0));
                }
                self.hover_open_timer = 0.0;
                self.hover_close_timer = 0.0;
            }
            InputEvent::TextDropped(text) => {
                self.text_hover = false;
                if !self.accepts_text_drops(store) || text.trim().is_empty() { return; }
                self.start_translation(text, None, store);
            }
            InputEvent::ExternalDrag(active) => {
                self.external_drag = active;
                if !active { self.text_hover = false; }
                self.hover_open_timer = 0.0;
                self.hover_close_timer = 0.0;
                if active && self.notice_press.is_none() {
                    self.mouse_pos = None;
                    self.hovered = None;
                    self.side_peek.clear();
                }
            }
            InputEvent::FilesDropped(paths) => {
                if !self.accepts_file_drops() { return; }
                let added = shelf.add_paths(paths);
                self.shelf_drop_feedback = !self.shelf_visible();
                if added > 0 && self.shelf_visible() {
                    self.shelf_scroll = f32::MAX;
                }
            }
            InputEvent::PointerCaptureLost => {
                self.text_hover = false;
                self.cancel_liquid_capture();
                self.clip_clear_slide.cancel_drag();
                self.clear_hold.cancel();
                if self.pressed.as_ref().is_some_and(ClickTarget::is_clear_button) {
                    self.pressed = None;
                }
                self.notice_press = None;
                self.shelf_press = None;
                self.music_seek = None;
                self.mail_body_view.cancel_drag();
                self.clip_select_view.on_mouse_up();
                self.settings.mail_pointer_capture_lost();
            }
            InputEvent::ShelfDragFinished(dropped) => {
                self.shelf_return_hint = false;
                self.shelf_press = None;
                if dropped && self.shelf_visible() {
                    self.set_mode(IslandMode::Archipelago, main_w);
                }
            }
            InputEvent::ShelfDragError(error) => {
                self.shelf_return_hint = false;
                self.shelf_press = None;
                shelf.refresh();
                shelf.set_status(format!("无法拖出文件（{error}）"));
            }
            InputEvent::TrayLeftClick => self.set_mode(IslandMode::Settings, main_w),
            InputEvent::TrayRightClick => {}
            InputEvent::MouseMove(x, y) => {
                if self.external_drag || self.file_hover.is_some() { return; }
                if self.mode == IslandMode::Translation && self.main_shell_rect.contains(Point::new(x, y)) {
                    self.translation_pointer_left = false;
                    self.hover_close_timer = 0.0;
                }
                self.mouse_pos = Some((x, y));
                if self.clip_clear_slide.captured() {
                    self.clip_clear_slide.mouse_move(x, y);
                    return;
                }
                if let Some(target) = self.clear_hold.holding() {
                    if self.hit_test_buttons(x, y).as_ref() != Some(target) {
                        self.clear_hold.cancel();
                    }
                }
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 0
                    && matches!(self.overview_sub, OverviewSubView::MailReader { .. })
                {
                    let was_dragging = self.mail_body_view.dragging();
                    self.mail_body_view.on_mouse_move(x, y);
                    if was_dragging {
                        return;
                    }
                }
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 2
                    && self.clip_image_preview.is_none()
                    && self.clip_select_view.dragging()
                {
                    self.clip_select_view.on_mouse_move(x, y);
                    return;
                }
                if let Some(seek) = &mut self.music_seek {
                    seek.move_to(x);
                    if self.liquid.enabled() { self.liquid_seek.follow((seek.preview as f64 / seek.duration) as f32); }
                    return;
                }
                if self.shelf_press.as_ref().is_some_and(|p|
                    (x - p.at.0).hypot(y - p.at.1) > SHELF_CLICK_SLOP)
                {
                    let press = self.shelf_press.take().unwrap();
                    self.pressed = None;
                    if self.shelf_visible() && crate::window::left_down() {
                        if let Some(index) = shelf.entries.iter().position(|entry| entry.path == press.path) {
                            let paths = shelf.paths_for_row(index);
                            if !paths.is_empty() {
                                let rect = self.main_shell_rect;
                                self.shelf_drag = Some((paths, HitShape::new(rect, self.shell.current.r)));
                            }
                        }
                    }
                    return;
                }
                if self.mode == IslandMode::Settings && !self.context_menu.is_open() {
                    self.settings.on_mouse_move(x, y);
                    self.hovered = None;
                    return;
                }
                let hit = self.hit_test_buttons(x, y);
                if matches!(
                    hit,
                    Some(
                        ClickTarget::ClipRowCopy(_)
                            | ClickTarget::ClipRowCopyBtn(_)
                            | ClickTarget::ClipRowPaste(_)
                            | ClickTarget::ClipRowExpand(_)
                            | ClickTarget::ClipRowDelete(_)
                            | ClickTarget::ClipRowImage(_)
                    )
                ) {
                    self.clip_kbd_active = false;
                }
                self.liquid.moved([x, y], hit.as_ref());
                self.hovered = hit.clone();
            }
            InputEvent::MouseLeave => {
                if self.mode == IslandMode::Translation { self.translation_pointer_left = true; }
                self.clear_hold.cancel();
                if self.pressed.as_ref().is_some_and(ClickTarget::is_clear_button) {
                    self.liquid.cancel();
                }
                self.mouse_pos = None;
                self.hovered = None;
                self.liquid.leave();
                if !self.liquid.captured() { self.pressed = None; }
                self.hover_open_timer = 0.0;
                self.hover_open_blocked_until_leave = false;
                self.compact_rotation.clear_fraction();
                self.mail_body_view.on_mouse_leave();
                self.settings.on_mouse_leave();
            }
            InputEvent::MouseDown(x, y) => {
                self.clear_hold.cancel();
                self.notice_press = None;
                if self.mode == IslandMode::Workspace && self.active_tab == 2 && self.clip_clear_slide.armed() {
                    if self.clip_clear_slide.contains(x, y) {
                        self.clip_clear_slide.mouse_down(x, y);
                        self.pressed = None;
                        return;
                    }
                    self.clip_clear_slide.disarm();
                }
                if self.mode == IslandMode::Workspace && self.active_tab == 3 && !self.board_rankings && !self.board_statistics && self.board_account.is_none() && self.quota_page_count > 1
                    && x >= self.quota_track.left && x <= self.quota_track.right
                    && y >= self.quota_track.top && y <= self.quota_track.bottom
                {
                    self.mouse_pos = Some((x, y));
                    self.quota_drag = Some((x, self.quota_position()));
                }
                if self.mode == IslandMode::Settings && !self.context_menu.is_open() {
                    self.settings.on_mouse_down(x, y);
                    return;
                }
                self.pressed = self.hit_test_buttons(x, y);
                if matches!(self.pressed, Some(ClickTarget::AgentJumpSession(_) | ClickTarget::ActivityDrawer
                    | ClickTarget::ClipRowCopy(_) | ClickTarget::ClipRowImage(_)
                    | ClickTarget::ShelfToggle(_) | ClickTarget::Todo(todo::Action::Title(_) | todo::Action::Toggle(_)))) {
                    self.click_origin = Some((x, y));
                }
                if self.weather_picker.focused && self.pressed != Some(ClickTarget::WeatherPickerField) {
                    self.weather_picker.blur();
                }
                self.begin_overview_press(x, y, store, live.music.active);
                if let Some(hit) = &self.pressed { self.todo.checkbox_down(hit); }
                if let Some(hit) = &self.pressed { self.liquid.down([x, y], hit); }
                if let Some(target) = self.pressed.as_ref().filter(|target| target.is_clear_button()) {
                    if self.clear_button_enabled(target, clipboard, shelf) {
                        self.mouse_pos = Some((x, y));
                        self.clear_hold.begin(target.clone());
                    } else {
                        self.pressed = None;
                    }
                    return;
                }
                let seat = match self.pressed.as_ref() {
                    Some(ClickTarget::SideActivity(id)) if self.side_focus.is_none() =>
                        self.side_rendered.get(id).filter(|item| agent_result_kind(item.kind)).and_then(|item|
                            self.side_seats.iter().find(|seat| seat.matches(item)).cloned().map(|seat| (seat, item.clone(), false))),
                    Some(ClickTarget::MainIsland) if self.mode == IslandMode::Archipelago
                        && links.banner.is_none() && mail.active_otp.is_none() && !self.context_menu.is_open() =>
                        engine.active_banner.as_ref().filter(|banner| agent_result_kind(banner.kind)).and_then(|banner|
                            engine.get(&banner.id).filter(|item| item.epoch == banner.epoch)).map(|item| {
                                let rect = self.main_shell_rect;
                                (Seat { id: item.id.clone(), epoch: item.epoch, side: item.side,
                                    compact: rect, painted: rect, peek: 0.0, title_lines: 1 }, item.clone(), true)
                            }),
                    _ => None,
                };
                self.notice_press = seat.map(|(seat, item, from_main)| NoticePress { seat, item, at: (x, y), from_main });
                if self.pressed.is_none()
                    && self.mode == IslandMode::Workspace
                    && self.active_tab == 0
                    && matches!(self.overview_sub, OverviewSubView::MailReader { .. })
                {
                    if self.mail_body_view.on_mouse_down(x, y) {
                        self.workspace_opened_by_hover = false;
                        return;
                    }
                }
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 2
                    && self.clip_image_preview.is_none()
                    && self.clip_expanded_id.is_some()
                {
                    let keep_sel_for_copy = matches!(self.pressed, Some(ClickTarget::ClipRowCopyBtn(_)));
                    if self.pressed.is_none() {
                        if self.clip_select_view.on_mouse_down(x, y) {
                            self.workspace_opened_by_hover = false;
                            self.clip_search_focused = false;
                            self.clip_ime_composing.clear();
                            return;
                        }
                    } else if !keep_sel_for_copy && self.clip_select_view.has_selection() {
                        self.clip_select_view.clear();
                    }
                }
                if self.pressed == Some(ClickTarget::MusicSeek) {
                    if let Some(track) = MusicTrack::current(&live.music) {
                        let mut seek = MusicSeek { track, timeline: self.music_timeline,
                            duration: live.music.duration_ms, preview: 0 };
                        seek.move_to(x);
                        if self.liquid.enabled() {
                            self.liquid_seek.grab();
                            self.liquid_seek.follow((seek.preview as f64 / seek.duration) as f32);
                        }
                        self.music_seek = Some(seek);
                    }
                    self.pressed = None;
                    return;
                }
                if let Some(ClickTarget::ShelfRow(index)) = self.pressed {
                    self.pressed = None;
                    if let Some(entry) = shelf.entries.get(index).filter(|entry| entry.available) {
                        self.workspace_opened_by_hover = false;
                        self.shelf_press = Some(ShelfPress { path: entry.path.clone(), at: (x, y),
                            modifiers: crate::window::shelf_modifiers() });
                    }
                }
            }
            InputEvent::MouseUp(x, y) => {
                if self.mode == IslandMode::Translation { self.mouse_pos = Some((x, y)); }
                if self.clip_clear_slide.mouse_up(x, y, true) {
                    self.pressed = None;
                    return;
                }
                if self.pressed.as_ref().is_some_and(ClickTarget::is_clear_button) {
                    self.pressed = None;
                    let hit = self.hit_test_buttons(x, y);
                    self.liquid.release([x, y], hit.as_ref());
                    if let Some(target) = self.clear_hold.holding().filter(|target|
                        hit.as_ref() == Some(*target)
                            && self.clear_button_enabled(target, clipboard, shelf))
                    {
                        if *target == ClickTarget::ShelfClear {
                            shelf.set_status(SHELF_CLEAR_HINT);
                            shelf.status_ttl = 2.0;
                        }
                    }
                    self.clear_hold.cancel();
                    return;
                }
                if let Some(press) = self.notice_press.take() {
                    self.pressed = None;
                    let same_seat = self.hit_test_buttons(x, y).is_some_and(|hit|
                        matches!(hit, ClickTarget::SideActivity(id) if id == press.seat.id));
                    if (same_seat || (x - press.at.0).hypot(y - press.at.1) <= 8.0)
                        && matches!(self.mode, IslandMode::Archipelago | IslandMode::Workspace)
                        && self.side_focus.is_none()
                    {
                        let item = engine.get(&press.seat.id).filter(|item| press.seat.matches(item)).cloned().unwrap_or(press.item);
                        if engine.active_banner.as_ref().is_some_and(|banner| banner.id == item.id && banner.epoch == item.epoch) {
                            engine.active_banner = None;
                        }
                        self.open_side(item, press.seat, store, press.from_main);
                        self.notice_focus_request = true;
                    }
                    return;
                }
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 0
                    && matches!(self.overview_sub, OverviewSubView::MailReader { .. })
                {
                    match self.mail_body_view.on_mouse_up(x, y) {
                        RichMailAction::OpenUrl(url) => {
                            crate::link_activity::open_uri(&url);
                            self.pressed = None;
                            return;
                        }
                        RichMailAction::ToggledQuote | RichMailAction::FinishedSelection => {
                            self.pressed = None;
                            return;
                        }
                        RichMailAction::None => {}
                    }
                }
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 2
                    && self.clip_image_preview.is_none()
                    && self.clip_select_view.on_mouse_up()
                {
                    self.pressed = None;
                    return;
                }
                if let Some(mut seek) = self.music_seek.take() {
                    self.liquid_seek.release();
                    if self.music_detail_visible() && MusicTrack::current(&live.music).as_ref() == Some(&seek.track) {
                        seek.move_to(x);
                        if self.liquid.enabled() { self.liquid_seek.follow((seek.preview as f64 / seek.duration) as f32); }
                        self.music_lyrics.on_seek();
                        live.run_music_action(MusicAction::Seek(seek.preview));
                    }
                    return;
                }
                if let Some(press) = self.shelf_press.take() {
                    if self.shelf_visible() && (x - press.at.0).hypot(y - press.at.1) <= SHELF_CLICK_SLOP {
                        if let Some(ClickTarget::ShelfRow(index)) = self.hit_test_buttons(x, y) {
                            if shelf.entries.get(index).is_some_and(|entry| entry.available && entry.path == press.path) {
                                let end = crate::window::shelf_modifiers();
                                let (toggle, range, alt) = (press.modifiers.0 || end.0, press.modifiers.1 || end.1, press.modifiers.2 || end.2);
                                if toggle || range { shelf.select_at(index, toggle, range); }
                                else if !alt { shelf.open_at(index); }
                            }
                        }
                    }
                    return;
                }
                if let Some((start, _)) = self.quota_drag.take() {
                    if (start - x).abs() > 24.0 {
                        self.liquid.release([x, y], None);
                        self.flip_quota_page(start > x);
                        self.pressed = None;
                        return;
                    }
                }
                if self.mode == IslandMode::Settings && !self.context_menu.is_open() {
                    let (close, quit) = self.settings.on_mouse_up(x, y, store, quota, hub, mail, clipboard, live);
                    if quit {
                        self.quit_requested = true;
                    } else if close {
                        self.close_settings(main_w);
                    }
                    return;
                }
                let hit = self.hit_test_buttons(x, y);
                match self.liquid.release([x, y], hit.as_ref()) {
                    Release::Classic => {}
                    Release::Tab([x, y]) => {
                        self.pressed = None;
                        if let Some(target @ (ClickTarget::WorkspaceTab(_) | ClickTarget::BoardMode(_)
                            | ClickTarget::MonitorProcSort(_) | ClickTarget::Todo(todo::Action::Filter(_))
                            | ClickTarget::DownloadFilter(_))) = self.hit_test_buttons(x, y) {
                            self.handle_click(target, store, quota, clipboard, shelf, live, engine, links, sources, hub, downloads, mail);
                        }
                        return;
                    }
                    Release::Cancel | Release::Switch(_) => { self.pressed = None; return; }
                }
                if let (Some(p), Some(h)) = (self.pressed.clone(), hit) {
                    if p == h {
                        self.handle_click(
                            h, store, quota, clipboard, shelf, live, engine, links, sources, hub,
                            downloads, mail,
                        );
                    }
                } else {
                    self.clip_search_focused = false;
                    self.clip_ime_composing.clear();
                }
                self.pressed = None;
            }
            InputEvent::KeyHorizontal(forward) => {
                if self.mode == IslandMode::Workspace && self.active_tab == 3 && self.board_account.is_none() && !self.board_statistics && !self.board_rankings {
                    self.flip_quota_page(forward);
                }
            }
            InputEvent::MouseWheel(delta) => {
                if self.mode == IslandMode::Archipelago && !self.is_busy() && self.compact_notice.is_none()
                    && self.compact.turns > 1 && self.shell.accepts_compact_input()
                    && self.mouse_pos.is_some_and(|(x, y)| matches!(self.hit_test_buttons(x, y),
                        Some(ClickTarget::MainIsland | ClickTarget::CompactTile(_)))) {
                    self.compact_rotation.scroll(delta, &self.compact, store.cfg.capsule.spin);
                    self.hover_open_blocked_until_leave = true;
                    self.pressed = None;
                } else if self.mode == IslandMode::Translation {
                    if let Some((x, y)) = self.mouse_pos { self.translation_card.scroll(Point::new(x, y), -delta * 42.0); }
                } else if self.mode == IslandMode::Drawer && self.drawer_detail.is_none() {
                    self.drawer_scroll = (self.drawer_scroll - delta * 42.0).clamp(0.0, self.drawer_scroll_max);
                } else if self.viewing(IslandMode::ActivityCard) || self.viewing(IslandMode::AgentAsk) {
                    self.notice_scroll = (self.notice_scroll - delta * 42.0).clamp(0.0, self.notice_scroll_max);
                } else if self.viewing(IslandMode::DownloadCard) {
                    self.download_scroll = (self.download_scroll - delta * 42.0).clamp(0.0, self.download_scroll_max);
                } else if self.mode == IslandMode::Settings {
                    self.settings.on_scroll(delta);
                } else if self.mode == IslandMode::Workspace {
                    let step = -delta * 42.0;
                    match self.active_tab {
                        3 if self.board_account.is_some() => {
                            self.board_detail_scroll = (self.board_detail_scroll + step).clamp(0.0, self.board_detail_max);
                        }
                        0 => match &self.overview_sub {
                            OverviewSubView::Main => self.overview_scroll = (self.overview_scroll + step).clamp(0.0, self.overview_scroll_max),
                            OverviewSubView::Todo => self.todo.scroll = (self.todo.scroll + step).clamp(0.0, self.todo.scroll_max),
                            OverviewSubView::Weather if self.weather_picker.open => {
                                self.weather_picker.scroll = (self.weather_picker.scroll + step).clamp(0.0, self.weather_picker.scroll_max);
                            }
                            OverviewSubView::Monitor => {
                                self.monitor_scroll = (self.monitor_scroll + step).clamp(0.0, self.monitor_scroll_max);
                            }
                            OverviewSubView::Devices => {
                                self.devices_scroll = (self.devices_scroll + step).clamp(0.0, self.devices_scroll_max);
                            }
                            OverviewSubView::TodayTokens => {
                                self.quota_usage_scroll = (self.quota_usage_scroll + step).clamp(0.0, self.quota_usage_scroll_max);
                            }
                            OverviewSubView::MailInbox => {
                                self.mail_scroll = (self.mail_scroll + step).max(0.0);
                            }
                            OverviewSubView::MailReader { .. } => {
                                self.mail_body_scroll = (self.mail_body_scroll + step).max(0.0);
                            }
                            _ => {}
                        },
                        1 => self.shelf_scroll = (self.shelf_scroll + step).max(0.0),
                        2 if self.clip_image_preview.is_none() => {
                            let over_expanded = self.clip_expanded_id.is_some()
                                && self.clip_expand_scroll_max > 0.5
                                && self.mouse_pos.is_some_and(|(mx, my)| self.clip_select_view.contains_point(mx, my));
                            if over_expanded {
                                let next = (self.clip_expand_scroll + step).clamp(0.0, self.clip_expand_scroll_max);
                                if (next - self.clip_expand_scroll).abs() > 0.1 {
                                    self.clip_expand_scroll = next;
                                } else {
                                    self.clip_scroll = (self.clip_scroll + step).clamp(0.0, self.clip_scroll_max);
                                }
                            } else {
                                self.clip_scroll = (self.clip_scroll + step).clamp(0.0, self.clip_scroll_max);
                            }
                        }
                        2 => {}
                        _ if delta != 0.0 => {
                            let next = (self.quota_board_scroll + step).clamp(0.0, self.quota_board_scroll_max);
                            if next == self.quota_board_scroll { self.flip_quota_page(delta < 0.0); }
                            else { self.quota_board_scroll = next; }
                        }
                        _ => {}
                    }
                }
            }
            InputEvent::RightClick(..) => {} // Routed before the underlying panel receives input.
            InputEvent::WindowBlur => {
                self.cancel_liquid_capture();
                self.clip_clear_slide.disarm();
                self.clear_hold.cancel();
                self.notice_press = None;
                self.pressed = None;
                self.shelf_press = None;
                self.music_seek = None;
                self.mail_body_view.cancel_drag();
                self.clip_select_view.on_mouse_up();
                self.settings.mail_pointer_capture_lost();
                self.context_menu.close();
                self.clip_search_focused = false;
                self.clip_ime_composing.clear();
                if self.mode == IslandMode::LinkCard {
                    links.close_viewing();
                }
                if self.mode != IslandMode::Archipelago {
                    self.set_mode(IslandMode::Archipelago, main_w);
                }
            }
            InputEvent::KeyEscape => {
                self.clear_hold.cancel();
                self.notice_press = None;
                self.shelf_press = None;
                if self.clip_clear_slide.armed() || self.clip_clear_slide.captured() {
                    self.clip_clear_slide.disarm();
                    return;
                }
                if self.music_seek.take().is_some() || self.liquid.captured() || self.settings.liquid_capture() {
                    self.cancel_liquid_capture();
                    return;
                }
                if self.mode == IslandMode::Archipelago && self.side_focus.is_none() {
                    if let Some(banner) = engine.active_banner.take() {
                        if !banner.will_split_to_side { engine.remove(&banner.id); }
                    }
                }
                if self.clip_search_focused {
                    self.clip_search_focused = false;
                    self.clip_ime_composing.clear();
                } else if self.notice_agent.is_some() && self.activity_detail().is_some_and(|item| item.kind == ActivityKind::AgentGroup) {
                    self.notice_agent = None;
                    self.notice_files_expanded = false;
                    self.notice_scroll = 0.0;
                } else if match self.mode {
                    IslandMode::Workspace => self.return_workspace_detail(main_w),
                    IslandMode::Settings => self.settings.mail_back() || self.settings.back_from_plugin(),
                    _ => false,
                } {
                    return;
                } else if self.mode == IslandMode::Settings {
                    self.close_settings(main_w);
                } else if self.mode == IslandMode::Drawer && self.drawer_detail.is_some() {
                    self.close_drawer_detail(main_w);
                } else if self.mode != IslandMode::Archipelago {
                    if self.mode == IslandMode::LinkCard {
                        links.close_viewing();
                    }
                    self.set_mode(IslandMode::Archipelago, main_w);
                }
            }
            InputEvent::KeyBackspace => {
                if self.clip_search_focused && self.clip_ime_composing.is_empty() {
                    self.clip_query.pop();
                    self.clip_selected_idx = 0;
                    self.clip_scroll = 0.0;
                }
            }
            InputEvent::KeyEnter => {
                if self.mode == IslandMode::Workspace && self.active_tab == 2 && self.clip_image_preview.is_none()
                    && self.clip_ime_composing.is_empty()
                {
                    let indices = clipboard.filtered_indices(&self.clip_query);
                    if let Some(&idx) = indices.get(self.clip_selected_idx) {
                        if let Some(it) = clipboard.items.get(idx) {
                            let id = it.id.clone();
                            if clipboard.copy_by_id(&id) {
                                self.clip_copied_feedback = Some((id, 1.5));
                            }
                        }
                    }
                }
            }
            InputEvent::KeyArrowUp => {
                if self.mode == IslandMode::Workspace && self.active_tab == 2 && self.clip_image_preview.is_none()
                    && self.clip_ime_composing.is_empty()
                {
                    self.clip_kbd_active = true;
                    self.clip_selected_idx = self.clip_selected_idx.saturating_sub(1);
                    self.clip_scroll_to_selected = true;
                }
            }
            InputEvent::KeyArrowDown => {
                if self.mode == IslandMode::Workspace && self.active_tab == 2 && self.clip_image_preview.is_none()
                    && self.clip_ime_composing.is_empty()
                {
                    let count = clipboard.filtered_indices(&self.clip_query).len();
                    if count > 0 {
                        self.clip_kbd_active = true;
                        self.clip_selected_idx = (self.clip_selected_idx + 1).min(count - 1);
                        self.clip_scroll_to_selected = true;
                    }
                }
            }
            InputEvent::TextInput(s) => {
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 2
                    && self.clip_search_focused
                {
                    self.clip_query.push_str(&s);
                    self.clip_selected_idx = 0;
                    self.clip_scroll = 0.0;
                }
            }
            InputEvent::ImeComposing(s) => {
                if self.mode == IslandMode::Workspace
                    && self.active_tab == 2
                    && self.clip_search_focused
                {
                    self.clip_ime_composing = s;
                }
            }
            InputEvent::KeySpace
            | InputEvent::KeyDelete
            | InputEvent::KeyHome
            | InputEvent::KeyEnd => {}
            InputEvent::KeyChar(ch) => {
                if ch == 'C'
                    && crate::window::shelf_modifiers().0
                    && self.mode == IslandMode::Workspace
                    && self.active_tab == 2
                    && self.clip_image_preview.is_none()
                    && self.clip_expanded_id.is_some()
                {
                    if let Some(sel) = self.clip_select_view.selected_text().map(str::to_owned) {
                        if !sel.is_empty() {
                            let count = sel.chars().count();
                            if clipboard.copy_raw_text(&sel, format!("已复制选中内容（{count} 字）")) {
                                if let Some(id) = self.clip_expanded_id.clone() {
                                    self.clip_copied_feedback = Some((id, 1.5));
                                }
                            }
                            return;
                        }
                    }
                }
                if self.clip_search_focused {
                    return;
                }
                if ch == 'C'
                    && crate::window::shelf_modifiers().0
                    && self.mode == IslandMode::Workspace
                    && self.active_tab == 0
                    && matches!(self.overview_sub, OverviewSubView::MailReader { .. })
                {
                    if self.mail_body_view.copy_selection().is_some() {
                        self.mail_copy_toast = Some(("已复制选中内容".into(), 1.6));
                    }
                    return;
                }
                if self.mode == IslandMode::Settings {
                    if ('1'..='7').contains(&ch) {
                        self.settings.select_tab((ch as u8 - b'1') as usize);
                    }
                } else {
                    match ch {
                        '1'..='4' => {
                            self.workspace_opened_by_hover = false;
                            self.set_mode(IslandMode::Workspace, main_w);
                            self.select_tab((ch as u8 - b'1') as usize);
                        }
                        'S' => self.set_mode(IslandMode::Settings, main_w),
                        _ => {}
                    }
                }
            }
        }
    }

    fn animating(&self) -> bool {
        self.overview_drag.is_some() || self.context_menu.animating() || self.shell.active || self.main_content.active() || self.side_flow.is_some()
            || self.compact_content.active() || self.compact_lane.active() || self.split_waiting.is_some() || !self.side_arrivals.is_empty() || !self.side_exits.is_empty()
            || self.seat_offsets.values().any(|offset| !offset.is_settled())
            || self.attention_pulses.values().any(|(_, _, t)| *t < 0.9)
            || !self.side_alpha.is_settled()
            || !self.tab_slider.is_settled() || !self.board_slider.is_settled() || !self.quota_slider.is_settled()
            || self.timer_wheel.animating()
            || !self.monitor_proc_slider.is_settled() || self.tab_press.iter().any(|press| !press.is_settled())
            || self.workspace_push.is_some() || self.board_content.active() || self.timer_detail.active()
            || (self.mode == IslandMode::Workspace && self.overview_sub == OverviewSubView::Todo && self.todo.animating())
            || (self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::Main
                && self.todo.overview_animating())
            || self.todo.checkbox_press_animating() || !self.todo_notice_exits.is_empty()
            || self.settings.animating()
    }

    fn arrange_side_seats(&self, home: Rect, layout: &ArchipelagoLayout, engine: &ActivityEngine) -> Vec<Seat> {
        let mut seats = seats::arrange(home, self.viewport, layout, engine, &self.assets.fonts);
        // Keep admission order for narrow screens. Only exchange positions once both fit.
        let mut left = seats.iter_mut().filter(|s| s.side == SideSlot::Left);
        if let (Some(older), Some(newer)) = (left.next(), left.next()) {
            let queued = self.pending_timer_seats.contains_key(newer.id.as_str())
                && (self.pending_timer_seats.contains_key(older.id.as_str()) || self.splitting_side(&older.id));
            if !queued {
                older.compact.offset((-(newer.compact.width() + metrics::ISLAND_GAP), 0.0));
                newer.compact.offset((older.compact.width() + metrics::ISLAND_GAP, 0.0));
                older.painted = older.compact;
                newer.painted = newer.compact;
            }
        }
        seats
    }

    fn tick_side_flow(&mut self, dt: f32, engine: &ActivityEngine, layout: &ArchipelagoLayout, ended: &[ActivityItem], allowed: bool) -> bool {
        let was_active = self.side_flow.is_some() || self.split_waiting.is_some() || !self.side_arrivals.is_empty() || !self.side_exits.is_empty();
        if !allowed || self.is_busy() || self.context_menu.is_open() {
            self.split_waiting = None;
            self.side_flow = None;
            self.side_arrivals.clear();
            self.side_exits.clear();
            return was_active;
        }
        if let Some(item) = layout.just_split_id.as_deref().and_then(|id| engine.get(id)) {
            self.split_waiting = Some((item.id.clone(), item.epoch));
        }

        let home = self.main_shell_rect;
        let adjacent = |seat: &Seat| {
            let gap = if seat.side == crate::activity_engine::SideSlot::Left { home.left - seat.compact.right }
                else { seat.compact.left - home.right };
            (gap - metrics::ISLAND_GAP).abs() <= 3.0
        };
        let ctx = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::SideIsland);
        let current = ctx.scope(|| self.arrange_side_seats(home, layout, engine));
        let left_pair = current.iter().filter(|s| s.side == SideSlot::Left).count() == 2;
        let can_split = |seat: &Seat| adjacent(seat)
            && (self.side_peek.id.is_none() || (left_pair && seat.side == SideSlot::Left));
        if left_pair && self.split_waiting.is_none() {
            if let Some(seat) = current.iter().find(|s| s.side == SideSlot::Left && adjacent(s)
                && !self.pending_timer_seats.contains_key(s.id.as_str())
                && !self.side_seats.iter().any(|previous| previous.id == s.id)
                && current.iter().any(|other| other.side == s.side && other.id != s.id
                    && self.side_rendered.contains_key(&other.id))) {
                self.split_waiting = Some((seat.id.clone(), seat.epoch));
            }
        }
        let seat_arrival = |seat: &Seat| {
            if adjacent(seat) {
                SideArrival::new(engine.get(&seat.id).is_some_and(|item| item.kind == ActivityKind::DeviceCharging))
            } else {
                SideArrival::from_neighbor(seat.side == crate::activity_engine::SideSlot::Left)
            }
        };
        self.side_arrivals.retain(|id, (epoch, arrival)|
            current.iter().any(|seat| &seat.id == id && seat.epoch == *epoch) && arrival.step(dt));
        if !self.shell.active && !current.iter().any(|seat| seat.id == crate::todo::LIST_ACTIVITY) {
            self.todo_list_entered = None;
        }
        if self.split_waiting.is_none() && self.time_s > 0.15 {
            if let Some(item) = current.iter().filter_map(|seat| engine.get(&seat.id)).find(|item| {
                matches!(item.kind, ActivityKind::Download | ActivityKind::FileShelf)
                    && item.run_phase == Some(RunPhase::Running) && item.created_at.elapsed().as_secs_f32() < 0.35
                    && !self.side_rendered.get(&item.id).is_some_and(|old| old.epoch == item.epoch)
            }) {
                self.split_waiting = Some((item.id.clone(), item.epoch));
            }
        }
        let replaces_exit = |old: &ActivityItem| current.iter().any(|seat|
            seat.id == old.id || (old.kind.is_todo() && matches!(seat.id.as_str(), crate::todo::LIST_ACTIVITY | crate::todo::DUE_ACTIVITY)));
        for (_, item, elapsed) in &mut self.side_exits {
            *elapsed += dt;
            if replaces_exit(item) { *elapsed = 1.0; }
        }
        self.side_exits.retain(|(_, item, elapsed)| side_exit_alpha(item.kind == ActivityKind::DeviceCharging, *elapsed).is_some());
        let exit = ended.iter().filter(|item| !item.hidden_manual && !item.unavailable).find_map(|item| {
            let seat = self.side_seats.iter().find(|seat| seat.matches(item) && adjacent(seat))?;
            (!current.iter().any(|other| other.side == seat.side) && !self.compact_content.active()).then_some((item, seat))
        });
        if let Some((item, seat)) = exit {
            if let Some(flow) = self.side_flow.as_mut().filter(|flow| flow.seat.matches(item)) {
                flow.item = item.clone();
                flow.transition.trigger(true, item.kind == ActivityKind::DeviceCharging);
            } else {
                self.side_flow = Some(SideFlow::new(item.clone(), seat.clone(), true));
            }
        }

        for seat in &self.side_seats {
            if current.iter().any(|next| next.id == seat.id) || self.side_flow.as_ref().is_some_and(|flow| flow.item.id == seat.id) {
                continue;
            }
            if let Some(item) = self.side_rendered.get(&seat.id).filter(|item|
                !replaces_exit(item) && !self.side_exits.iter().any(|(_, leaving, _)| leaving.id == item.id && leaving.epoch == item.epoch)) {
                self.side_exits.push((seat.clone(), item.clone(), 0.0));
            }
        }
        if let Some(flow) = &mut self.side_flow {
            if flow.transition.reverse {
                if let Some(seat) = current.iter().find(|seat| seat.id == flow.seat.id && adjacent(seat)) {
                    if let Some(item) = engine.get(&seat.id) {
                        flow.seat = seat.clone();
                        flow.item = item.clone();
                        flow.transition.trigger(false, item.kind == ActivityKind::DeviceCharging);
                        if self.split_waiting.as_ref().is_some_and(|(id, _)| id == &seat.id) { self.split_waiting = None; }
                    }
                }
            }
            let valid = if flow.transition.reverse {
                !current.iter().any(|seat| seat.side == flow.seat.side)
            } else if let Some(seat) = current.iter().find(|seat| seat.matches(&flow.item) && adjacent(seat)) {
                flow.seat = seat.clone();
                true
            } else { false };
            if valid {
                if let Some(item) = engine.get(&flow.item.id).filter(|item| item.epoch == flow.item.epoch) {
                    flow.item = item.clone();
                }
                flow.transition.step(dt, false);
            }
            if !valid || !flow.transition.active { self.side_flow = None; }
        }
        if self.side_flow.is_none() {
            if let Some((id, epoch)) = self.split_waiting.take() {
                if let Some(item) = engine.get(&id).filter(|item| item.epoch == epoch) {
                    if let Some(seat) = current.iter().find(|seat| seat.matches(item)) {
                        if can_split(seat) {
                            self.side_flow = Some(SideFlow::new(item.clone(), seat.clone(), false));
                        } else {
                            self.side_arrivals.insert(id, (epoch, seat_arrival(seat)));
                        }
                    } else if item.kind == ActivityKind::TodoDue && !self.shell.arrived() {
                        self.split_waiting = Some((id, epoch));
                    }
                }
            }
        }
        if !self.awaiting_home_arrival() && self.side_focus.is_none() {
            for seat in &current {
                let list_arriving = seat.id == crate::todo::LIST_ACTIVITY && self.todo_list_entered != Some(seat.epoch);
                if !list_arriving && !self.pending_timer_seats.contains_key(seat.id.as_str()) { continue; }
                let Some(item) = engine.get(&seat.id) else { continue };
                // Two timers can be started before returning from the workspace.
                // Keep the later one reserved until the first split has landed.
                if seat.side == SideSlot::Left && !adjacent(seat) { continue; }
                if can_split(seat) {
                    if self.side_flow.is_some() { continue; }
                    self.side_flow = Some(SideFlow::new(item.clone(), seat.clone(), false));
                } else {
                    self.side_arrivals.insert(seat.id.clone(), (seat.epoch, seat_arrival(seat)));
                }
                if list_arriving { self.todo_list_entered = Some(seat.epoch); }
                else { self.pending_timer_seats.remove(seat.id.as_str()); }
            }
            if !self.shell.active && !self.holds_seats() {
                // A timer stored in the drawer has no entrance to replay on a later rearrangement.
                self.pending_timer_seats.retain(|id, _| current.iter().any(|seat| seat.id == *id));
            }
        }
        for seat in &current {
            if self.side_seats.iter().any(|old| old.id == seat.id)
                || self.pending_timer_seats.contains_key(seat.id.as_str())
                || (seat.id == crate::todo::LIST_ACTIVITY && self.todo_list_entered != Some(seat.epoch))
                || self.split_waiting.as_ref().is_some_and(|(id, _)| id == &seat.id)
                || self.side_flow.as_ref().is_some_and(|flow| flow.seat.id == seat.id) { continue; }
            self.side_arrivals.entry(seat.id.clone()).or_insert_with(|| (seat.epoch, seat_arrival(seat)));
        }
        was_active || self.side_flow.is_some() || !self.side_arrivals.is_empty() || !self.side_exits.is_empty()
    }

    fn start_mail_read(&mut self, mail: &MailStore, entry: &crate::mail::MailEntry) -> String {
        self.mail_read_task = mail.read(entry);
        if self.mail_read_task.is_some() { "正在读取邮件…".into() } else { entry.snippet.clone() }
    }

    pub(crate) fn poll_mail_read(&mut self) -> bool {
        let OverviewSubView::MailReader { body, html, inline_images, otp, attachments_count, .. } = &mut self.overview_sub else {
            self.mail_read_task = None;
            return false;
        };
        let Some(task) = &self.mail_read_task else { return false; };
        let result = match task.try_take() {
            Ok(None) => return false,
            Ok(value) => value,
            Err(_) => None,
        };
        self.mail_read_task = None;
        if let Some(letter) = result.as_ref().filter(|value| value["ok"] == true).map(|value| &value["letter"]) {
            *body = letter["text"].as_str().unwrap_or_default().to_owned();
            *html = letter["html"].as_str().unwrap_or_default().to_owned();
            *inline_images = letter["inlineImages"].clone();
            *otp = letter["verificationCode"].as_str().map(str::to_owned).or_else(|| otp.take());
            *attachments_count = letter["attachments"].as_array().map_or(0, Vec::len);
            self.mail_body_view.clear();
        } else {
            *body = result.as_ref().and_then(|value| value["error"]["text"].as_str())
                .filter(|text| !text.is_empty()).map(|text| format!("读取邮件失败\n{text}"))
                .unwrap_or_else(|| "无法读取邮件".into());
            html.clear();
            *inline_images = serde_json::Value::Null;
            self.mail_body_view.clear();
        }
        true
    }

    pub fn tick(        &mut self,
        dt: f32,
        store: &ConfigStore,
        clipboard: &mut ClipboardStore,
        shelf: &mut FileShelfStore,
        live: &LiveSources,
        quota: &QuotaStore,
        engine: &ActivityEngine,
        links: &LinkActivityStore,
        hub: &AgentHub,
        mail: &MailStore,
        reduced: bool,
        layout: &ArchipelagoLayout,
        ended_charges: &[ActivityItem],
        suppressed: bool,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
    ) -> bool {
        let mode_before = self.mode;
        let translation_changed = if store.plugin_on("translation") {
            self.translation.poll() | self.translation_card.expire_copy_feedback()
        } else {
            self.text_hover = false;
            if !matches!(self.translation.phase, crate::translation::Phase::Idle) {
                self.translation.clear();
                self.translation_card.reset();
            }
            if self.mode == IslandMode::Translation { self.set_mode(IslandMode::Archipelago, store.main_island_width_dip()); }
            false
        };
        let caret_changed = self.caret_blink.tick(dt, self.ime_anchor().is_some());
        self.reduced_motion = reduced;
        let liquid_mode_changed = self.sync_control_mode(store.cfg.liquid_controls, reduced);
        if let Some(target) = self.clear_hold.holding() {
            let at = self.mouse_pos.and_then(|(x, y)| self.hit_test_buttons(x, y));
            let hiding = store.cfg.hide_in_fullscreen && mon.is_fullscreen;
            if hiding || at.as_ref() != Some(target) || !self.clear_button_enabled(target, clipboard, shelf) {
                self.clear_hold.cancel();
            }
        }
        let (clear_hold_changed, confirmed) = self.clear_hold.tick(dt, reduced);
        if confirmed == Some(ClickTarget::ShelfClear) {
            shelf.clear();
            if !shelf.entries.is_empty() { self.clear_hold.reset(); }
        }
        let motion_before = self.animating();
        self.tick_overview_drag(dt, reduced, store, live.music.active);
        let menu_changed = self.context_menu.tick(dt, reduced);
        self.time_s += dt;
        self.detailed_notifications = store.cfg.detailed;
        self.mail_one_pane = store.cfg.mail_settings.mail_panes == "one";
        let mut toast_changed = false;
        if let Some((_, ttl)) = &mut self.mail_otp_copied {
            *ttl -= dt;
            if *ttl <= 0.0 {
                self.mail_otp_copied = None;
                toast_changed = true;
            }
        }
        if let Some((_, ttl)) = &mut self.mail_copy_toast {
            *ttl -= dt;
            if *ttl <= 0.0 {
                self.mail_copy_toast = None;
                toast_changed = true;
            }
        }
        let mut clip_feedback_fade = false;
        if let Some((_, ttl)) = &mut self.clip_copied_feedback {
            *ttl -= dt;
            if *ttl <= 0.0 {
                self.clip_copied_feedback = None;
                toast_changed = true;
            } else if *ttl <= 0.35 && !reduced {
                clip_feedback_fade = true;
            }
        }
        self.charging_rows = engine.items.iter().filter(|item| item.kind == ActivityKind::DeviceCharging
            && !item.hidden_manual).cloned().collect();
        let main_w = store.main_island_width_dip();
        let widget_changed = self.sync_compact_widget(store, quota, live, engine);
        self.sync_monitor_geometry(store, mon, hw, main_w);
        let todo_visible = self.mode == IslandMode::Workspace && self.active_tab == 0 && self.overview_sub == OverviewSubView::Todo;
        let todo_hover = todo_visible.then(|| self.hovered.as_ref().and_then(todo::todo_row)).flatten();
        let todo_motion = self.todo.tick_checkbox_press(dt, reduced, self.pressed.as_ref())
            | self.todo.tick(dt, reduced, todo_hover, todo_visible);
        self.tick_todo_notice_exits(dt, reduced, engine, main_w);
        self.sync_todo_geometry(store, main_w);
        self.sync_timer_geometry(store, live, main_w);
        let old_battery = self.host_battery;
        self.host_battery = mon.battery_pct.map(|pct| (pct, mon.battery_charging));
        let device_count = live.devices.len() + usize::from(self.host_battery.is_some());
        let devices_visible = self.mode == IslandMode::Workspace && self.active_tab == 0
            && self.overview_sub == OverviewSubView::Devices;
        if self.overview_device_count != device_count {
            self.overview_device_count = device_count;
            if devices_visible {
                self.shell.transition(self.pose_for_mode(IslandMode::Workspace, main_w), ShellIntent::SideExpand);
            }
        }

        let collapsed_pose = self.compact_base_pose(main_w);
        // A manual repeat or phase change continues in the card that started it.
        if let Some((pomo, run)) = self.next_timer_run.take() {
            if live.timer_for(pomo).is_some_and(|timer| timer.run == run) {
                if let Some(item) = engine.get(timers::activity(pomo)) {
                    if let Some(flight) = self.side_focus.as_mut().filter(|flight| flight.item.id == item.id) {
                        flight.item = item.clone();
                        flight.seat.epoch = item.epoch;
                    }
                    if let Some(detail) = self.drawer_detail.as_mut().filter(|detail| detail.item.id == item.id) {
                        detail.item = item.clone();
                    }
                }
            }
        }
        let can_return = self.side_focus.as_ref().is_some_and(|flight| self.fits_side_seat(&flight.seat));
        if let Some(flight) = &mut self.side_focus {
            let current = engine.get(&flight.item.id).filter(|item| item.epoch == flight.item.epoch
                || item.kind == ActivityKind::TodoDue);
            if let Some(item) = current {
                flight.item = item.clone();
            } else if matches!(flight.item.kind, ActivityKind::FocusTimer | ActivityKind::Download | ActivityKind::DeviceCharging) {
                flight.item.unavailable = true;
            }
            if flight.returning && flight.return_to_seat && (current.is_none() || !can_return) {
                flight.return_to(&self.shell, false);
                self.shell.retarget(collapsed_pose);
                flight.match_velocity(&self.shell);
            }
            flight.return_to_seat &= current.is_some() && can_return;
        }

        if let Some(detail) = &mut self.drawer_detail {
            if let Some(item) = engine.get(&detail.item.id).filter(|item| item.epoch == detail.item.epoch
                || item.kind == ActivityKind::TodoDue) {
                detail.item = item.clone();
            } else {
                detail.item.unavailable = true;
            }
        }

        // The matching client may have come to the foreground while the detail was open.
        if matches!(self.mode, IslandMode::ActivityCard | IslandMode::Drawer)
            && self.activity_detail().is_some_and(|item| matches!(item.payload, NoticePayload::Quota(_))
                && engine.get(&item.id).is_none_or(|current| current.epoch != item.epoch)) {
            if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
            else { self.set_mode(IslandMode::Archipelago, main_w); }
        }

        if self.mode != IslandMode::Drawer && !self.main_content.active() {
            self.drawer_detail = None;
            self.drawer_home = None;
        }

        if self.last_shelf_count != shelf.entries.len() {
            self.last_shelf_count = shelf.entries.len();
            if self.mode == IslandMode::Workspace && self.active_tab == 1 {
                let target = self.pose_for_mode(IslandMode::Workspace, main_w);
                self.shell.transition(target, ShellIntent::SideExpand);
            }
        }

        // Present each new request once, without taking over a panel being edited.
        if !self.question_drafts.is_empty() {
            let ids = hub.live_ids();
            self.question_drafts.retain(|id,_| ids.contains(id));
        }
        let mut ask_changed = false;
        if self.mode == IslandMode::AgentAsk || (self.mode == IslandMode::Drawer && self.viewing(IslandMode::AgentAsk)) {
            if let Some(ask) = self.active_ask(hub) {
                self.shown_ask = Some(ask.ask_id);
                let height = UiCtx::from_config(&store.cfg, Region::NotificationCard)
                    .scope(|| self.form_height(&ask));
                let status = (ask.sending, ask.reply_error);
                ask_changed = self.question_height != height || self.question_status != status;
                self.question_height = height;
                self.question_status = status;
            } else if self.mode == IslandMode::Drawer { self.close_drawer_detail(main_w); }
            else { self.set_mode(IslandMode::Archipelago, main_w); }
        } else if !suppressed && !self.is_busy() && !self.context_menu.is_open()
            && !self.external_drag && self.pressed.is_none() && self.notice_press.is_none()
        {
            if let Some(id) = hub.popup() {
                self.shown_ask = Some(id);
                self.notice_scroll = 0.0;
                self.question_height = UiCtx::from_config(&store.cfg, Region::NotificationCard)
                    .scope(|| hub.ask(id).map_or(174., |ask| self.form_height(&ask)));
                self.set_mode(IslandMode::AgentAsk, main_w);
                ask_changed = true;
            }
        }
        let busy = self.is_busy();
        let awaiting_home = self.awaiting_home_arrival();
        let defer_notice = busy || awaiting_home;
        let compact_blocked = busy || suppressed;
        let activity = (!suppressed).then_some(engine.active_banner.as_ref()).flatten();
        let next_notice = if defer_notice { None }
            else { CompactNotice::select(activity, links.banner.as_ref(), mail.active_otp.as_ref()) };
        let target = self.compact_pose(next_notice.as_ref(), main_w);
        let notice_changed = match (&self.compact_notice, &next_notice) {
            (None, None) => false,
            (Some(old), Some(next)) => !old.same_as(next),
            _ => true,
        };
        let notice_motion = self.compact_content.step(dt, reduced || defer_notice);
        if notice_changed {
            self.compact_lane.clear();
            if !reduced && !defer_notice {
                let direction = compact_direction(self.shell.to, target, next_notice.is_some());
                self.compact_content.begin(None, direction, direction.notice_duration());
            }
        }
        self.compact_notice = next_notice;
        if self.mode == IslandMode::Archipelago && self.context_menu.is_open() {
            let visible = (self.compact_notice.is_none() && self.compact.contains(CompactWidget::Todo))
                .then_some(self.todo.compact_id).flatten();
            self.context_menu.sync_capsule_task(visible);
        }
        // Read the live sources again at the first compact landing frame.
        if self.mode == IslandMode::Archipelago && self.side_focus.is_none() && !awaiting_home {
            let intent = if widget_changed && !notice_changed && self.compact_notice.is_none() {
                ShellIntent::Settle(0.250)
            } else {
                ShellIntent::CompactNotice
            };
            self.shell.transition(target, intent);
        }
        let notice_changed = notice_changed || notice_motion;
        if !store.cfg.multi_island {
            self.todo_list_entered = None;
        } else if reduced || suppressed {
            self.todo_list_entered = engine.get(crate::todo::LIST_ACTIVITY).map(|item| item.epoch);
        }
        self.pending_timer_seats.retain(|id, run| {
            let focus = *id == timers::activity(true);
            !reduced && !suppressed && store.cfg.multi_island
                && live.timer_for(focus).is_some_and(|t| t.run == *run && !t.finished)
                && engine.get(id).is_some_and(|item| !item.hidden_manual && !item.unavailable)
        });
        let side_motion_changed = self.tick_side_flow(dt, engine, layout, ended_charges,
            !reduced && !compact_blocked && store.cfg.multi_island);

        if matches!(self.mode, IslandMode::Settings | IslandMode::Translation) {
            let target = self.pose_for_mode(self.mode, main_w);
            if (self.shell.to.w - target.w).abs() > 0.5 || (self.shell.to.h - target.h).abs() > 0.5 {
                self.shell.transition(target, ShellIntent::Settle(0.225));
            }
        }
        if matches!(self.mode, IslandMode::ActivityCard | IslandMode::AgentAsk) || (self.mode == IslandMode::Drawer && self.drawer_detail.is_some()) {
            let mut target = self.pose_for_mode(self.mode, main_w);
            if let Some(flight) = &self.side_focus { target.w = flight.card_width; }
            if (self.shell.to.h - target.h).abs() > 0.5 {
                if let Some(flight) = &mut self.side_focus { flight.rebase(&self.shell); }
                self.shell.retarget(target);
                if let Some(flight) = &mut self.side_focus { flight.match_velocity(&self.shell); }
            }
        }

        if self.mode == IslandMode::FocusTimer && live.timer_for(self.selected_timer()).is_none() && self.side_focus.is_none() {
            self.set_mode(IslandMode::Archipelago, main_w);
        }
        if self.mode == IslandMode::LinkCard && links.viewing.is_none() {
            self.set_mode(IslandMode::Archipelago, main_w);
        }
        if self.mode == IslandMode::AgentAsk && self.side_focus.is_none() && !hub.has_pending_ask() {
            self.set_mode(IslandMode::Archipelago, main_w);
        }

        let target = self.shelf_drop_at();
        let main_hint_changed = self.main_drop_hint.tick(target == Some(ShelfDropTarget::Main), dt, reduced);
        let side_hint_changed = self.side_drop_hint.tick(target == Some(ShelfDropTarget::Side), dt, reduced);
        let side_size = if target == Some(ShelfDropTarget::Side) { 1.0 } else { 0.0 };
        let drop_changed = main_hint_changed || side_hint_changed || self.side_drop_size.value != side_size;
        if reduced { self.side_drop_size.snap(side_size); }
        else { self.side_drop_size.set_target(side_size); self.side_drop_size.step(dt); }
        if shelf.status_msg.is_empty() || !self.accepts_file_drops() { self.shelf_drop_feedback = false; }

        // 复制链接 5 秒条展示期间不因悬浮自动展开工作区，方便直接点击进入链接预览或夸克客户端
        if !self.is_busy() && self.notice_press.is_none()
            && !self.external_drag && self.file_hover.is_none() && !crate::window::left_down()
            && !self.context_menu.is_open()
            && links.banner.is_none()
            && mail.active_otp.is_none()
            && engine.active_banner.is_none()
            && !self.compact_content.active() && self.split_waiting.is_none() && self.side_flow.is_none()
        {
            let over_main = matches!(self.hovered, Some(ClickTarget::MainIsland | ClickTarget::CompactTile(_)))
                || self.mouse_pos.is_some_and(|(mx, my)| {
                    let r = self.main_shell_rect;
                    mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom
                        && matches!(self.hit_test_buttons(mx, my), None | Some(ClickTarget::MainIsland | ClickTarget::CompactTile(_)))
                });
            if !over_main {
                self.hover_open_timer = 0.0;
                // Outgoing buttons can still occupy the pointer during a return.
                // Only leaving the shell rearms hover after an explicit close.
                if !self.mouse_pos.is_some_and(|(x, y)| self.main_shell_rect.contains(Point::new(x, y))) {
                    self.hover_open_blocked_until_leave = false;
                }
            } else if !self.hover_open_blocked_until_leave {
                // 收起动画（HomeReturn）中途重新移回主岛时立即反向打断并平滑切回展开，
                // 仅轮播位给滚轮留出操作时间，固定项仍按原来的速度展开。
                let interrupting_return = self.shell.returning_home()
                    && self.prev_mode == IslandMode::Workspace;
                if interrupting_return {
                    self.hover_open_timer = 0.0;
                    self.workspace_opened_by_hover = true;
                    self.set_mode(IslandMode::Workspace, main_w);
                } else {
                    self.hover_open_timer += dt;
                    let over_turn = self.compact.turns > 1 && self.mouse_pos.is_some_and(|(x, y)| {
                        match self.hit_test_buttons(x, y) {
                            Some(ClickTarget::CompactTile(item)) => !self.compact.fixed(item),
                            Some(ClickTarget::MainIsland) => !self.compact.multiple(),
                            _ => false,
                        }
                    });
                    if self.hover_open_timer >= if over_turn { 0.65 } else { 0.140 } {
                        self.hover_open_timer = 0.0;
                        self.workspace_opened_by_hover = true;
                        self.set_mode(IslandMode::Workspace, main_w);
                    }
                }
            }
        } else if self.mode == IslandMode::Workspace
            && self.workspace_opened_by_hover
            && !self.sorting()
            && !self.liquid.captured()
            && self.notice_press.is_none()
            && !self.external_drag && self.file_hover.is_none()
            && !self.context_menu.is_open()
            && !self.clip_search_focused
            && self.clip_ime_composing.is_empty()
            && !self.clip_select_view.dragging()
            && self.clip_image_preview.is_none()
        {
            let inside = match self.mouse_pos {
                Some((mx, my)) => {
                    let pad = self.main_shell_rect.with_outset((14.0, 14.0));
                    (mx >= pad.left && mx <= pad.right && my >= pad.top && my <= pad.bottom)
                        || matches!(self.hit_test_buttons(mx, my), Some(ClickTarget::SideActivity(_)))
                }
                None => false,
            };
            if inside {
                self.hover_close_timer = 0.0;
            } else {
                self.hover_close_timer += dt;
                if self.hover_close_timer >= 0.260 {
                    self.hover_close_timer = 0.0;
                    self.workspace_opened_by_hover = false;
                    self.set_mode(IslandMode::Archipelago, main_w);
                }
            }
        }

        if self.mode == IslandMode::Translation && self.translation_pointer_left && !self.text_hover
            && !self.external_drag && !self.context_menu.is_open() && matches!(self.translation.phase, crate::translation::Phase::Done(_))
        {
            self.hover_close_timer += dt;
            if self.hover_close_timer >= 1.9 { self.set_mode(IslandMode::Archipelago, main_w); }
        }
        let hovered = self.mouse_pos.filter(|_| !self.external_drag && self.file_hover.is_none()).and_then(|(x,y)| match self.hit_test_buttons(x,y) {
            Some(ClickTarget::SideActivity(id)) if !self.splitting_side(&id) => Some(id),
            _ => None,
        });
        let peek_changed = self.side_focus.is_none() && self.notice_press.is_none()
            && self.side_peek.tick(hovered.as_deref(), dt, reduced);
        let mut effects_changed = false;
        if self.mode == IslandMode::Archipelago && self.side_focus.is_none() && store.cfg.multi_island {
            let visible = |seat: &Seat| seat.peek == 0.0;
            self.compact_effects.retain(|id, _| self.side_seats.iter().any(|seat| &seat.id == id && visible(seat)));
            for seat in self.side_seats.iter().filter(|seat| visible(seat)) {
                let Some(item) = engine.get(&seat.id).filter(|item| seat.matches(item)) else { continue };
                if item.run_phase.is_none() { continue; }
                let can_seal = item.kind == ActivityKind::Download || item.id == "activity:timer";
                let motion = self.compact_effects.entry(seat.id.clone()).or_insert_with(|| CompactMotion::new(item));
                effects_changed |= motion.tick(item, dt, reduced, can_seal);
            }
        } else {
            self.compact_effects.clear();
        }
        for id in layout.left_visible.iter().chain(&layout.right_visible).chain(&layout.active_warnings) {
            if let Some(item) = engine.get(id).filter(|item| item.priority > Priority::P2) {
                let entry = self.attention_pulses.entry(id.clone()).or_insert((item.epoch, item.priority, 0.0));
                if entry.0 != item.epoch || entry.1 < item.priority { *entry = (item.epoch, item.priority, 0.0); }
            }
        }
        self.attention_pulses.retain(|id, _| engine.get(id).is_some());
        let motion_requested = self.animating();
        let greeting_changed = self.mode == IslandMode::Archipelago
            && self.side_focus.is_none()
            && self.compact_notice.is_none()
            && self.compact.contains(CompactWidget::Greeting)
            && !(store.cfg.hide_in_fullscreen && mon.is_fullscreen)
            && self.greeting.tick(if widget_changed { 0.0 } else { dt }, reduced);
        self.compact_lane.step(dt, reduced);
        self.shell.step(dt, reduced);
        let workspace_entry_changed = self.side_focus.as_mut()
            .is_some_and(|flight| flight.step_workspace_entry(dt, reduced));
        self.main_content.step(dt, reduced);
        self.board_content.step(dt, reduced);
        if reduced { self.side_alpha.snap(self.side_alpha.target); } else { self.side_alpha.step(dt); }
        if self.workspace_push.as_mut().is_some_and(|exchange| !exchange.push.tick(dt, reduced)) {
            self.workspace_push = None;
            self.board_mode_push = false;
        }
        for offset in self.seat_offsets.values_mut() {
            if reduced { offset.snap(offset.target); } else { offset.step(dt); }
        }
        for (_, _, elapsed) in self.attention_pulses.values_mut() {
            *elapsed = if reduced { 0.9 } else { (*elapsed + dt).min(0.9) };
        }
        self.tab_slider.step(dt, reduced);
        self.board_slider.step(dt, reduced);
        self.step_quota_slider(dt, reduced);
        self.timer_wheel.step(dt, reduced);
        self.timer_detail.step(dt, reduced, self.shell.active);
        self.monitor_proc_slider.step(dt, reduced);
        for (i, press) in self.tab_press.iter_mut().enumerate() {
            let target = if self.pressed == Some(ClickTarget::WorkspaceTab(i)) { 0.88 } else { 1.0 };
            if reduced { press.snap(target); } else { press.set_target(target); press.step(dt); }
        }
        let settings_controls = self.settings.tick(dt, reduced) && self.mode == IslandMode::Settings;
        let workspace_controls = self.liquid.tick(dt) | self.scrollbars.0.tick(dt, reduced);
        let clip_search_goal = if self.mode == IslandMode::Workspace
            && self.active_tab == 2
            && !self.clip_clear_slide.armed()
            && (self.clip_search_focused || !self.clip_query.is_empty())
        {
            1.0
        } else {
            0.0
        };
        let clip_search_motion = if reduced {
            let changed = (self.clip_search_open.x - clip_search_goal).abs() > 0.001;
            self.clip_search_open = LiquidSpring::at(clip_search_goal);
            changed
        } else {
            self.clip_search_open.step(clip_search_goal, crate::assets::liquid_motion::TOOLBAR, dt)
        };
        let ctx = self.render_context.unwrap_or_else(|| UiCtx::from_config(&store.cfg, Region::WorkspacePanel));
        let (clip_clear_motion, clip_clear_now) = self.clip_clear_slide.tick(dt, reduced, ctx.in_region(Region::WorkspacePanel));
        if clip_clear_now {
            clipboard.clear();
            self.clip_expanded_id = None;
            self.clip_select_view.clear();
            self.clip_expand_scroll = 0.0;
            self.clip_expand_scroll_max = 0.0;
            self.clip_image_preview = None;
            self.clip_copied_feedback = None;
            self.clip_scroll = 0.0;
            self.clip_scroll_max = 0.0;
            self.clip_selected_idx = 0;
        }
        let seek_controls = self.step_liquid_seek(live, dt, reduced);
        let mail_changed = self.settings.tick_mail(self.mode == IslandMode::Settings, dt, mail.engine());
        let weather_changed = (self.mode == IslandMode::Settings && self.settings.tick_weather_search())
            || (self.mode == IslandMode::Workspace && self.active_tab == 0
                && self.overview_sub == OverviewSubView::Weather && self.weather_picker.tick(dt, reduced));
        let general_changed = self.settings.tick_general() && self.mode == IslandMode::Settings;
        let token_changed = self.update_token_rounds();
        let stats_motion = self.statistics_view.tick(dt, reduced);
        let today_motion = !self.today_disclosure.is_settled();
        if reduced { self.today_disclosure.snap(self.today_disclosure.target); } else { self.today_disclosure.step(dt); }
        if self.today_disclosure.target == 0.0 && self.today_disclosure.is_settled() { self.today_session = None; }
        let returned = self.side_focus.as_ref().is_some_and(|flight| flight.returning)
            && !self.shell.active && !self.main_content.active();
        if returned {
            self.snap_mode(IslandMode::Archipelago, main_w);
            self.hovered = None;
            self.pressed = None;
        }
        let music_motion = if self.music_detail_visible() {
            self.music_lyrics.tick(&live.music, dt, reduced || self.music_seek.is_some()) || live.music.playing
        } else {
            self.music_lyrics.clear();
            false
        };
        let compact_music_motion = if self.music_compact_visible() {
            self.compact_lyrics.get_mut().tick(&live.music, dt, reduced)
        } else {
            self.compact_lyrics.get_mut().clear();
            false
        };
        let weather_motion = self.tick_weather_animation(dt, live.weather.loaded,
            store.plugin_on("weather") && store.cfg.capsule.mode_of("plugin:weather") != "off",
            store.cfg.hide_in_fullscreen && mon.is_fullscreen);
        ask_changed || translation_changed || menu_changed || liquid_mode_changed || settings_controls || workspace_controls || clip_search_motion || clip_clear_motion || seek_controls || clear_hold_changed || toast_changed || mail_changed || weather_changed || drop_changed || token_changed || stats_motion || today_motion || motion_before || motion_requested || peek_changed || effects_changed || side_motion_changed || notice_changed || returned || mode_before != self.mode
            || workspace_entry_changed
            || weather_motion || music_motion || compact_music_motion || greeting_changed || general_changed || todo_motion
            || (self.mode == IslandMode::Archipelago && widget_changed)
            || self.mail_otp_copied.is_some() || self.mail_copy_toast.is_some()
            || clip_feedback_fade || self.clip_copied_feedback.is_some()
            || (self.mode == IslandMode::Workspace && self.active_tab == 2 && !clipboard.status_msg.is_empty())
            || (self.mode == IslandMode::Settings && self.settings.tracking_refresh_due())
            || (devices_visible && old_battery != self.host_battery)
            || caret_changed

    }

    pub fn render(
        &mut self,
        canvas: &Canvas,
        _dpi_scale: f32,
        store: &ConfigStore,
        mon: &SystemMonitor,
        quota: &QuotaStore,
        clipboard: &ClipboardStore,
        shelf: &FileShelfStore,
        live: &LiveSources,
        engine: &ActivityEngine,
        layout: &ArchipelagoLayout,
        links: &LinkActivityStore,
        hub: &AgentHub,
        downloads: &DownloadStore,
        mail: &MailStore,
        hw: &HardwareSnapshot,
    ) {
        const fn region_for(mode: IslandMode) -> Region {
            match mode {
                IslandMode::Archipelago | IslandMode::Translation => Region::MainCapsule,
                IslandMode::Workspace => Region::WorkspacePanel,
                IslandMode::Settings => Region::SettingsPanel,
                IslandMode::Drawer | IslandMode::FocusTimer | IslandMode::LinkCard | IslandMode::AgentAsk
                | IslandMode::DownloadCard | IslandMode::ActivityCard => Region::NotificationCard,
            }
        }
        self.assets.fonts.set_motion_cache(self.shell.active || self.main_content.active());
        self.settings.caret_on = self.caret_blink.visible();
        self.statistics_view.caret_on = self.caret_blink.visible();
        let ctx = UiCtx::from_config(&store.cfg, region_for(self.mode));
        self.countdown_art.begin_frame(live, self.reduced_motion);
        let menu_cutout = self.context_menu.mask_underlay(canvas, self.viewport);
        let material = ctx.material;
        let _surface = ctx.enter();
        if let Some(old) = self.render_context.filter(|old| !old.same_appearance(ctx)) {
            if !old.crosses_liquidglass_region(ctx) {
                self.main_content.forget();
            }
            self.board_content.forget();
            self.timer_detail = Default::default();
            self.compact_content.forget();
            self.compact_lane.clear();
            self.workspace_picture = None;
            self.workspace_push = None;
            self.board_mode_push = false;
        }
        self.render_context = Some(ctx);
        self.sync_control_mode(store.cfg.liquid_controls, self.reduced_motion);
        self.liquid.invalidate_layout();
        self.buttons.clear();
        self.scrollbars.0.begin_frame();
        self.context_rows.clear();
        self.hit_shapes.clear();
        self.pet_avatar_rect = None;
        self.drop_targets = FileDropTargets::default();
        self.music_timeline = Rect::new_empty();
        self.clip_search_rect = Rect::new_empty();
        self.mail_one_pane = store.cfg.mail_settings.mail_panes == "one";

        let ShellPose { w: sw, h: sh, r: sr } = self.shell.current;
        let drawer_x = if self.mode == IslandMode::Drawer {
            let left = self.viewport.0 + sw * 0.5;
            let right = self.viewport.1 - sw * 0.5;
            if left <= right { CENTER_X.clamp(left, right) } else { (self.viewport.0 + self.viewport.1) * 0.5 }
        } else { CENTER_X };
        let [x, y] = self.side_focus.as_ref().map_or([drawer_x, TOP_Y + self.shell.top_offset],
            |flight| flight.position(&self.shell));
        let main_rect = Rect::from_xywh(x - sw * 0.5, y, sw, sh);
        self.main_shell_rect = main_rect;

        let collapsed_width = store.main_island_width_dip();
        let collapsed = self.compact_base_rect(collapsed_width);
        let drawer_basis = match self.mode {
            IslandMode::Workspace => main_rect,
            IslandMode::Drawer => self.drawer_home.unwrap_or(collapsed),
            IslandMode::Archipelago if self.side_focus.is_none() && (!self.shell.active || self.shell.arrived()) => main_rect,
            _ => collapsed,
        };
        let compact_seats = if store.cfg.multi_island {
            ctx.in_region(Region::SideIsland).scope(|| seats::arrange(drawer_basis, self.viewport, layout, engine, &self.assets.fonts))
        } else { Vec::new() };
        self.drawer_rows = drawer::records(engine, &compact_seats);
        if self.mode == IslandMode::Drawer && self.drawer_detail.is_none() {
            let pose = self.pose_for_mode(IslandMode::Drawer, collapsed_width);
            if (self.shell.to.h - pose.h).abs() > 0.5 { self.shell.transition(pose, ShellIntent::SideExpand); }
        }
        let flight = self.side_focus.as_ref();
        let home = flight.map_or(main_rect, |flight| flight.home);
        let alpha = flight.map_or(self.side_alpha.value.clamp(0.0, 1.0), |flight| flight.home_alpha(&self.shell));
        let from_main_return_landed = flight.is_some_and(|flight| flight.from_main && flight.returning && self.shell.arrived());
        let seats_interactive = (flight.is_none() || from_main_return_landed)
            && matches!(self.mode, IslandMode::Archipelago | IslandMode::Workspace);
        if seats_interactive {
            self.side_seats = if store.cfg.multi_island {
                ctx.in_region(Region::SideIsland).scope(|| self.arrange_side_seats(home, layout, engine))
            } else { Vec::new() };
            // The leading edge of the liquid drop drives the old pill, including
            // the reserved frames while the workspace is still collapsing.
            let push = self.side_seats.iter().find(|seat| seat.side == SideSlot::Left
                && (home.left - seat.compact.right - metrics::ISLAND_GAP).abs() < 0.5).and_then(|inner| {
                let reach = if self.pending_timer_seats.contains_key(inner.id.as_str())
                    || self.split_waiting.as_ref().is_some_and(|(id, _)| id == &inner.id) {
                    0.0
                } else {
                    let flow = self.side_flow.as_ref().filter(|flow| !flow.transition.reverse && inner.matches(&flow.item))?;
                    flow.transition.current.reach
                };
                Some((inner.id.clone(), (1.0 - reach) * (inner.compact.width() + metrics::ISLAND_GAP)))
            });
            self.seat_offsets.retain(|id, _| self.side_seats.iter().any(|seat| &seat.id == id));
            self.side_rendered.clear();
            for seat in &mut self.side_seats {
                if self.pending_timer_seats.contains_key(seat.id.as_str()) {
                    self.seat_offsets.remove(&seat.id);
                    continue;
                }
                let anchor = if seat.side == crate::activity_engine::SideSlot::Left { home.left } else { home.right };
                let target = seat.compact.left - anchor;
                let offset = self.seat_offsets.entry(seat.id.clone())
                    .or_insert_with(|| Tween::seat_offset(target));
                if let Some((inner, remaining)) = push.as_ref().filter(|_| seat.side == SideSlot::Left) {
                    offset.snap(if *inner == seat.id { target } else { target + remaining });
                } else if self.reduced_motion { offset.snap(target); } else { offset.set_target(target); }
                seat.compact.offset((offset.value - target, 0.0));
                seat.painted = seat.compact;
                let list_waiting = seat.id == crate::todo::LIST_ACTIVITY && self.todo_list_entered != Some(seat.epoch);
                if let Some(item) = engine.get(&seat.id).filter(|_| !list_waiting) {
                    self.side_rendered.insert(seat.id.clone(), item.clone());
                }
            }
            if let Some(item) = self.side_peek.id.as_deref().and_then(|id| engine.get(id)) {
                ctx.in_region(Region::SideIsland).scope(|| seats::expand_peek(&mut self.side_seats, item,
                    self.side_peek.progress(), self.viewport, &self.assets.fonts));
            }
        }

        let main_device = match self.mode {
            IslandMode::Archipelago => matches!(&self.compact_notice,
                Some(CompactNotice::Activity(banner)) if devices::on_notification_shell(banner.kind)),
            IslandMode::Workspace => self.active_tab == 0 && self.overview_sub == OverviewSubView::Devices,
            _ => false,
        } || self.activity_detail().is_some_and(|item| devices::on_notification_shell(item.kind));
        // During departure the live model already points at the next page. A frozen copy
        // of the device glyphs still paints until the content transition completes.
        self.device_shell_visible = main_device || (self.device_shell_visible &&
            (self.compact_content.active() || self.main_content.active() || self.board_content.active()));
        let main_profile = ShellProfile::Auto.device_notice(self.device_shell_visible);
        if flight.is_some_and(|flight| !flight.from_main) && alpha > 0.01 {
            let path = outline(home, home.height() * 0.5);
            canvas.save_layer_alpha_f(None, alpha);
            canvas.translate((0.0, (alpha - 1.0) * 4.0));
            let home_ctx = ctx.in_region(Region::MainCapsule);
            home_ctx.scope(|| {
                with_backdrop_opacity(alpha, || draw_panel_outline(canvas, &path, Some((home, home.height() * 0.5)), 1.0, 0.085, home_ctx.material));
                self.render_compact_main(canvas, home, store, mon, quota, live, None, None, None);
            });
            canvas.restore();
        }

        let flying_id = flight.map(|flight| flight.seat.id.clone());
        let returning = flight.is_some_and(|flight| flight.returning);
        let returning_to_side = flight.is_some_and(|flight| flight.returning && !flight.from_main);
        let flight_opacity = flight.map_or(1.0, |flight| flight.opacity(&self.shell));
        let flow = self.side_flow.as_ref();
        let liquid = flow.map(|flow| {
            let seat = if flow.transition.reverse { flow.seat.compact }
                else { self.side_seats.iter().find(|seat| seat.matches(&flow.item))
                    .map_or(flow.seat.compact, |seat| seat.compact) };
            Self::side_flow_geometry(ctx, &flow.transition, main_rect, seat)
        });
        let stable_path = outline(main_rect, sr);
        if self.accepts_text_drops(store) { self.drop_targets.text_main = Some(HitShape::from_path(&stable_path)); }
        if self.accepts_file_drops() {
            self.drop_targets.main = Some(HitShape::from_path(&stable_path));
        }
        let main_path = liquid.as_ref().map_or_else(|| stable_path.clone(), |liquid| liquid.path.clone());
        let flowing_id = flow.map(|flow| flow.item.id.clone());
        if let (Some(flow), Some(liquid)) = (flow, &liquid) {
            let ink = Self::draw_side_flow_shell(canvas, liquid, ctx, self.device_shell_visible,
                devices::on_notification_shell(flow.item.kind));
            ink.scope(|| self.draw_side_flow(canvas, &flow.item, liquid, flow.seat.compact.width()));
            if seats_interactive && !flow.transition.reverse && flow.transition.current.waist <= 0.0
                && flow.seat.side == SideSlot::Left && self.side_seats.iter().any(|s| s.side == SideSlot::Left && s.id != flow.item.id)
            {
                let drop = liquid.drop_rect;
                if let Some(seat) = self.side_seats.iter_mut().find(|seat| seat.matches(&flow.item)) {
                    seat.painted = drop;
                }
                self.register_shell(&outline(drop, drop.height() * 0.5), Some(ClickTarget::SideActivity(flow.item.id.clone())));
            }
        }
        if flying_id.is_none() {
            if liquid.is_none() {
                with_shell_profile(main_profile, || draw_panel_outline(canvas, &main_path, Some((main_rect, sr)), 1.0, 0.085, material));
            }
            let hit = (self.mode == IslandMode::Archipelago).then_some(ClickTarget::MainIsland);
            self.register_shell(&stable_path, hit);
        }
        if store.cfg.multi_island && alpha > 0.02 {
            let side = ctx.in_region(Region::SideIsland);
            side.scope(|| {
                self.render_side_seats(canvas, engine, layout, home, alpha, seats_interactive,
                    flying_id.as_deref().or(flowing_id.as_deref()), side.material);
            });
        }
        if flying_id.is_some() {
            canvas.save_layer_alpha_f(None, flight_opacity);
            let shell_ctx = if returning_to_side {
                ctx.in_region(Region::SideIsland)
            } else { ctx };
            shell_ctx.scope(|| with_shell_profile(main_profile, || with_backdrop_opacity(flight_opacity, ||
                draw_panel_outline(canvas, &main_path, liquid.is_none().then_some((main_rect, sr)), 1.0, 0.085, shell_ctx.material))));
            if !returning || from_main_return_landed {
                self.register_shell(&main_path, from_main_return_landed.then_some(ClickTarget::MainIsland));
            }
        }
        canvas.save();
        canvas.clip_path(&stable_path, ClipOp::Intersect, true);

        let main_w = store.main_island_width_dip();
        self.detailed_notifications = store.cfg.detailed;
        let compact_pose = self.compact_pose(self.compact_notice.as_ref(), main_w);
        let compact_rect = Rect::from_xywh(
            main_rect.center_x() - compact_pose.w * 0.5,
            main_rect.top,
            compact_pose.w,
            compact_pose.h,
        );

        let drawer_badge = (!self.is_busy() && links.banner.is_none() && mail.active_otp.is_none()
            && engine.active_banner.is_none() && !self.compact_content.active()
            && self.compact.single() != Some(CompactWidget::Music))
            .then(|| self.drawer_badge_rect(compact_rect)).flatten();
        if let Some(badge) = drawer_badge { self.register_btn(badge, 12.0, ClickTarget::ActivityDrawer); }

        // The drop tint is translucent. Replace the compact page (including any
        // outgoing snapshot) until the hint has finished fading out.
        let compact_drop = self.mode == IslandMode::Archipelago && self.main_drop_hint.fill.value > 0.0;
        let current = if compact_drop {
            None
        } else if self.text_hover {
            freeze_page(main_rect, LayerKind::CompactPill, |c| translation_card::paint_prompt(c, &self.assets.fonts, main_rect, false))
        } else if self.mode == IslandMode::Archipelago {
            if let Some(flight) = self.side_focus.as_ref().filter(|flight| flight.returning && !flight.from_main) {
                let _side = ctx.in_region(Region::SideIsland).enter();
                let seat = flight.seat.compact;
                let rect = Rect::from_xywh(x - seat.width() * 0.5, main_rect.top, seat.width(), seat.height());
                freeze_page(rect, LayerKind::CompactPill, |c| self.draw_side_content(c, &flight.item, rect, 0.0, 1, None))
            } else {
                self.compact_page(main_rect, compact_rect, store, mon, quota, live)
            }
        } else {
            let exp_mode = self.mode;
            let target = self.pose_for_mode(exp_mode, main_w);
            let width = self.side_focus.as_ref().map_or(target.w, |flight| flight.card_width);
            let timer_handoff = exp_mode == IslandMode::Workspace && self.active_tab == 0
                && matches!(self.overview_sub, OverviewSubView::Timer(_)) && self.timer_detail.follows_shell(self.shell.active);
            let fixed_rect = if timer_handoff { main_rect } else {
                Rect::from_xywh(x - width * 0.5, main_rect.top, width, target.h)
            };
            let interactive = self.main_content.incoming_opacity() > 0.72;
            if interactive {
                if let Some(flight) = &mut self.side_focus { flight.viewed = true; }
            }
            // The overview and its outer transition use exactly the same bounds and ink.
            // Keep one recording for both, except when a nested transition needs its own layer.
            let shared_overview = exp_mode == IslandMode::Workspace && self.active_tab == 0
                && self.overview_sub == OverviewSubView::Main && self.workspace_push.is_none()
                && !self.board_content.active();
            let page = freeze_page(fixed_rect, LayerKind::ExpandedPanel, |c| {
                match exp_mode {
                    IslandMode::Translation => {
                        if matches!(self.translation.phase, crate::translation::Phase::Loading) {
                            translation_card::paint_prompt(c, &self.assets.fonts, fixed_rect, true);
                        } else {
                            self.translation_card.paint(c, &self.assets.fonts, fixed_rect, &self.translation,
                                self.mouse_pos.map(|(x, y)| Point::new(x, y)));
                        }
                    }
                    IslandMode::Workspace if shared_overview => {
                        let (_, body) = self.draw_workspace_tab_bar(c, fixed_rect, 18.0, interactive);
                        self.render_tab_overview(c, body, store, quota, live, mon, hw, hub, mail, interactive);
                    }
                    IslandMode::Workspace => {
                        self.render_workspace(
                            c,
                            fixed_rect,
                            store,
                            quota,
                            clipboard,
                            shelf,
                            live,
                            mon,
                            hw,
                            hub,
                            mail,
                            interactive,
                        );
                    }
                    IslandMode::Settings => {
                        self.settings.sync_general_clipboard(clipboard);
                        self.settings
                            .render(c, &self.assets, fixed_rect, store, quota, live, hub, hw, mon);
                    }
                    IslandMode::FocusTimer => {
                        if live.timer_for(self.selected_timer()).is_some() && !self.side_focus.as_ref().is_some_and(|flight| flight.item.unavailable) {
                            self.render_focus_card(c, fixed_rect, live, interactive);
                        } else { self.render_activity_card(c, fixed_rect, interactive); }
                    }
                    IslandMode::LinkCard => {
                        self.render_link_card(c, fixed_rect, links, interactive);
                    }
                    IslandMode::AgentAsk => {
                        self.render_agent_ask_card(c, fixed_rect, hub, interactive);
                    }
                    IslandMode::DownloadCard => {
                        self.render_download_card(c, fixed_rect, downloads, interactive);
                    }
                    IslandMode::ActivityCard => self.render_activity_card(c, fixed_rect, interactive),
                    IslandMode::Drawer => self.render_activity_drawer(c, fixed_rect, downloads, live, hub, interactive),
                    IslandMode::Archipelago => {}
                }
            });
            if interactive && exp_mode == IslandMode::Workspace && page.is_some() {
                self.record_quota_page(engine, store, quota);
            }
            if shared_overview { self.workspace_picture = page.clone(); }
            page
        };
        if let Some(current) = current { self.main_content.paint(canvas, main_rect, current); }
        if self.mode == IslandMode::Settings && !self.main_content.active() && !self.shell.active {
            self.settings.paint_glass_sample(canvas, main_rect, &store.cfg);
        }
        let glow = live.music_visuals.glow();
        if !compact_drop && glow.a() != 0 && self.music_compact_visible() {
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_color(glow)
                .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(1.0);
            canvas.draw_path(&outline(main_rect.with_inset((0.5, 0.5)), (sr - 0.5).max(0.0)), &paint);
        }
        self.paint_shelf_drop_hint(canvas, main_rect, &stable_path, &self.main_drop_hint,
            self.mode == IslandMode::Workspace);
        if self.shelf_return_hint && self.shelf_visible() {
            let pill = Rect::from_xywh(main_rect.center_x() - 65.0, main_rect.bottom - 40.0, 130.0, 30.0);
            theme::draw_surface(canvas, pill, 15.0, SurfaceRole::ControlWell);
            self.assets.fonts.draw_text_centered_y(canvas, "松开取消拖出", pill.left, pill.center_y(),
                pill.width(), &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
        }

        canvas.restore();
        if flying_id.is_some() { canvas.restore(); }
        if self.shelf_drop_feedback && !self.shelf_visible() && !shelf.status_msg.is_empty() {
            let spec = StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Primary)).align(TextAlign::Center);
            let width = (self.assets.fonts.measure_width(&shelf.status_msg, &spec) + 24.0)
                .min(self.viewport.1 - self.viewport.0);
            let x = (main_rect.center_x() - width * 0.5).clamp(self.viewport.0, self.viewport.1 - width);
            let feedback = Rect::from_xywh(x, main_rect.bottom + 8.0, width, 30.0);
            theme::draw_surface(canvas, feedback, 15.0, SurfaceRole::ControlWell);
            self.assets.fonts.draw_text_centered_y(canvas, &shelf.status_msg, feedback.left + 8.0,
                feedback.center_y(), (feedback.width() - 16.0).max(1.0),
                &spec);
        }

        // 4. 非设备 P0 独立警告区（最多 2 条，不移动正在操作的卡片，不抢焦点）
        if !layout.active_warnings.is_empty() {
            let notice = ctx.in_region(Region::NotificationCard);
            notice.scope(|| self.render_warning_zone(canvas, main_rect.bottom + 10.0, engine, &layout.active_warnings, notice.material));
        }

        self.draw_context_feedback(canvas, ctx, main_rect);
        if let Some(cutout) = menu_cutout { cutout.finish(canvas); }
        self.draw_context_overlay(canvas, ctx);
        self.scrollbars.0.end_frame();
    }

    fn paint_shelf_drop_hint(&self, canvas: &Canvas, rect: Rect, path: &skia_safe::Path,
        hint: &ShelfDropHint, workspace: bool)
    {
        let design_ctx = StyleContext::current();
        if hint.fill.value <= 0.0 { return; }
        let style = theme::surface_style(SurfaceRole::GroupCard);
        let ink = theme::opacity(style.fill, if workspace { 0.76 * hint.fill.value } else { hint.fill.value });
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(ink);
        canvas.draw_path(path, &paint);
        let narrow = rect.width() <= 104.0;
        let size = if narrow { 12.0 } else { 14.0 };
        let icon = if narrow { 12.0 } else { 18.0 };
        let gap = if narrow { 3.0 } else { 7.0 };
        let x = rect.center_x() - (icon + gap + 4.0 * size) * 0.5;
        let y = rect.center_y() + 4.0 * (1.0 - hint.label.value);
        draw_icon_folder_outline(canvas, x + icon * 0.5, y, icon,
            theme::opacity(theme::accent(AccentRole::Blue), hint.label.value));
        self.assets.fonts.draw_text_centered_y(canvas, "松开暂存", x + icon + gap, y, 4.0 * size + 2.0,
            &design_ctx.text(TextScale::Body, TextInk::Color(theme::opacity(theme::text(TextRole::Primary), hint.label.value))).sized(size));
    }

    fn side_flow_geometry(main: UiCtx, motion: &crate::motion::LiquidFlow, home: Rect, seat: Rect) -> crate::motion::LiquidGeometry {
        if main.continuous_island_glass() {
            motion.glass_geometry(home, seat)
        } else {
            motion.geometry(home, seat)
        }
    }

    fn draw_side_flow_shell(canvas: &Canvas, flow: &crate::motion::LiquidGeometry, main: UiCtx,
        main_device: bool, side_device: bool,
    ) -> UiCtx {
        let profile = ShellProfile::Contour.device_notice(main_device || (side_device && flow.drop_path.is_none()));
        crate::graphics::backdrop::with_island_field(flow.field, || {
            with_shell_profile(profile, || draw_panel_shell(canvas, &flow.path, 1.0, 0.085, main.material));
            let Some(drop) = &flow.drop_path else { return main; };
            let side = main.in_region(Region::SideIsland);
            side.scope(|| with_shell_profile(ShellProfile::Contour.device_notice(side_device), ||
                draw_panel_shell(canvas, drop, 1.0, 0.085, side.material)));
            side
        })
    }

    fn draw_side_flow(&self, canvas: &Canvas, item: &ActivityItem, flow: &crate::motion::LiquidGeometry, seat_width: f32) {
        let rect = flow.drop_rect;
        canvas.save();
        canvas.clip_path(flow.drop_path.as_ref().unwrap_or(&flow.path), ClipOp::Intersect, true);
        let charging = item.kind == ActivityKind::DeviceCharging;
        let messenger = item.kind.compact_notice();
        let is_todo = item.kind.is_todo();
        let cy = rect.center_y();
        let x = if messenger { rect.center_x() }
            else if is_todo { flow.icon_center_x + seats::TODO_ICON_X - 19.0 }
            else { flow.icon_center_x };
        flow.paint_icon(canvas, Rect::from_xywh(x - 15.0, cy - 15.0, 30.0, 30.0), |c| {
            if charging {
                self.draw_charge_cell(c, item, x, cy);
            } else if matches!(item.kind, ActivityKind::FocusTimer | ActivityKind::Download) {
                self.draw_run_icon(c, item, x, cy, 22.0);
            } else if item.kind == ActivityKind::FileShelf {
                draw_icon_folder_outline(c, x, cy, 17.0, crate::activity_engine::ActivityTone::display(item.accent));
            } else {
                self.draw_notification_icon(c, &item.id, item.kind, &item.payload, &item.summary, x, cy,
                    if messenger { 22.0 } else { 24.0 }, item.accent);
            }
        });
        if !messenger {
            flow.paint_text(canvas, |c| {
                let offset = if is_todo { seats::TODO_LABEL_X } else { 36.0 + seats::agent_stack_width(item) };
                let end = if is_todo { seats::TODO_LABEL_END } else { 8.0 };
                if charging {
                    self.draw_charge_value(c, item, flow.content_left + 36.0, cy,
                        (seat_width - 47.0).max(1.0));
                } else {
                    self.draw_side_summary(c, item, seats::summary(item), flow.content_left + offset, cy,
                        (seat_width - offset - end).max(1.0));
                }
            });
        }
        canvas.restore();
    }

    fn render_side_seats(&mut self, canvas: &Canvas, engine: &ActivityEngine, layout: &ArchipelagoLayout,
        home: Rect, alpha: f32, interactive: bool, flying_id: Option<&str>, material: ShellMaterial) {
        let design_ctx = StyleContext::current();
        for (seat, item, elapsed) in &self.side_exits {
            let Some(opacity) = side_exit_alpha(item.kind == ActivityKind::DeviceCharging, *elapsed) else { continue; };
            canvas.save_layer_alpha_f(None, opacity * alpha);
            let path = outline(seat.painted, seat.painted.height() * 0.5);
            with_shell_profile(ShellProfile::Auto.device_notice(devices::on_notification_shell(item.kind)), ||
                with_backdrop_opacity(opacity * alpha, || draw_panel_outline(canvas, &path, Some((seat.painted, seat.painted.height() * 0.5)), 0.7, 0.085, material)));
            self.draw_side_content(canvas, item, seat.painted, seat.peek, seat.title_lines, None);
            canvas.restore();
        }
        let mut seats = self.side_seats.clone();
        seats.sort_by_key(|seat| (seat.id == "file-shelf" && self.side_drop_size.value > 0.0, seat.peek > 0.0));
        for seat in &seats {
            if self.pending_timer_seats.contains_key(seat.id.as_str()) { continue; }
            if seat.id == crate::todo::LIST_ACTIVITY && self.todo_list_entered != Some(seat.epoch) { continue; }
            if flying_id == Some(seat.id.as_str()) || self.split_waiting.as_ref().is_some_and(|(id, epoch)| id == &seat.id && *epoch == seat.epoch) { continue; }
            let Some(item) = engine.get(&seat.id).filter(|item| seat.matches(item)) else { continue };
            let is_shelf = item.kind == ActivityKind::FileShelf;
            let mut rect = seat.painted;
            if is_shelf && self.side_drop_size.value > 0.0 {
                let left_side = seat.side == crate::activity_engine::SideSlot::Left;
                let target_w = if left_side { rect.right - self.viewport.0 } else { self.viewport.1 - rect.left };
                let width = lerp(rect.width(), 144.0_f32.min(target_w).max(rect.width()), self.side_drop_size.value);
                let height = lerp(rect.height(), 48.0, self.side_drop_size.value);
                if left_side { rect.left = rect.right - width; }
                else { rect.right = rect.left + width; }
                rect.bottom = rect.top + height;
            }
            let arrival = self.side_arrivals.get(&seat.id).filter(|(epoch, _)| *epoch == seat.epoch)
                .map_or(SideArrivalFrame::REST, |(_, motion)| motion.frame());
            let alpha = alpha * arrival.opacity;
            if alpha <= 0.01 { continue; }
            let painted = arrival.map_rect(rect);
            let radius = painted.height().min(painted.width()) * 0.5;
            let path = outline(painted, radius);
            if interactive {
                self.register_shell(&path, Some(ClickTarget::SideActivity(seat.id.clone())));
                if is_shelf && self.accepts_file_drops() {
                    self.drop_targets.shelf = Some(HitShape::from_path(&path));
                }
            }
            canvas.save_layer_alpha_f(None, alpha);
            with_shell_profile(ShellProfile::Auto.device_notice(devices::on_notification_shell(item.kind)), ||
                with_backdrop_opacity(alpha, || draw_panel_outline(canvas, &path, Some((painted, radius)), 0.7, 0.085, material)));
            self.paint_attention_pulse(canvas, &item.id, &path);
            canvas.save();
            canvas.clip_path(&path, ClipOp::Intersect, true);
            arrival.transform(canvas, rect);
            if !is_shelf || self.side_drop_hint.fill.value <= 0.0 {
                draw_with_ink(canvas, rect, arrival.ink, (rect.center_x(), rect.center_y()), |c|
                    self.draw_side_content(c, item, rect, seat.peek, seat.title_lines, None));
            }
            if is_shelf { self.paint_shelf_drop_hint(canvas, rect, &path, &self.side_drop_hint, false); }
            canvas.restore();
            canvas.restore();
        }
        if layout.collapsed_warnings > 0 {
            let x = seats.iter().filter(|seat| seat.side == crate::activity_engine::SideSlot::Right)
                .map(|seat| seat.painted.right).fold(home.right, f32::max) + metrics::ISLAND_GAP;
            let rect = Rect::from_xywh(x, home.top, 48.0, metrics::SIDE_ISLAND_H);
            if rect.right > self.viewport.1 { return; }
            let path = outline(rect, rect.height() * 0.5);
            if interactive { self.register_shell(&path, Some(ClickTarget::ReopenWarnings)); }
            canvas.save_layer_alpha_f(None, alpha);
            with_backdrop_opacity(alpha, || draw_panel_outline(canvas, &path, Some((rect, rect.height() * 0.5)), 0.7, 0.085, material));
            self.assets.fonts.draw_text_centered_y(canvas, &format!("! {}", layout.collapsed_warnings),
                rect.left, rect.center_y(), rect.width(), &design_ctx.text(TextScale::Reading, TextInk::Accent(AccentRole::Red)).align(TextAlign::Center));
            canvas.restore();
        }
    }

    fn paint_attention_pulse(&self, canvas: &Canvas, id: &str, path: &skia_safe::Path) {
        let Some((_, _, elapsed)) = self.attention_pulses.get(id).filter(|(_, _, t)| *t < 0.9) else { return; };
        let opacity = 1.0 - crate::motion::bezier_ease(elapsed / 0.9, EASE_OUT);
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(colors::with_alpha(theme::accent(AccentRole::Orange), opacity))
            .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(2.0);
        canvas.draw_path(path, &paint);
    }

    fn transfer_icon(canvas: &Canvas, op: &str, cx: f32, cy: f32, size: f32, color: Color) {
        match op {
            "复制" => crate::primitives::draw_icon_copy(canvas, cx, cy, size, color),
            "删除" => crate::primitives::draw_icon_trash(canvas, cx, cy, size, color),
            "移动" | "文件操作" | "任务" => draw_icon_folder_outline(canvas, cx, cy, size, color),
            _ => draw_icon_download(canvas, cx, cy, size, color),
        }
    }

    fn draw_run_icon(&self, canvas: &Canvas, item: &ActivityItem, cx: f32, cy: f32, size: f32) {
        let track = UiCtx::current().color(ColorRole::ProgressTrack);
        let ink = crate::activity_engine::ActivityTone::display(item.accent);
        let timer_glyph = size * 0.69;
        if item.run_phase == Some(RunPhase::Complete) {
            let (ring, check) = self.compact_effects.get(&item.id).map_or((1.0, 1.0), CompactMotion::ring);
            draw_progress_ring(canvas, cx, cy, size, 2.2, Some(ring), theme::accent(AccentRole::Green), track);
            if item.id == timers::activity(false) {
                crate::ui::CountdownArtwork::draw_finished(canvas, cx, cy, timer_glyph, theme::accent(AccentRole::Green));
            } else { draw_completion_check(canvas, cx, cy, size, check); }
        } else if item.kind == ActivityKind::Download {
            draw_progress_ring(canvas, cx, cy, size, 2.2, item.progress, ink, track);
            let op = if let NoticePayload::Transfer(op) = &item.payload { *op } else { "下载" };
            if item.run_phase == Some(RunPhase::Paused) {
                draw_icon_pause(canvas, cx, cy, size * 0.42, ink);
            } else {
                Self::transfer_icon(canvas, op, cx, cy, size * 0.54, ink);
            }
        } else if item.id == timers::activity(true) {
            draw_progress_ring(canvas, cx, cy, size, 2.2, item.progress, ink, track);
            if item.run_phase == Some(RunPhase::Paused) { draw_icon_pause(canvas, cx, cy, size * 0.42, ink); }
            else { crate::ui::draw_plugin_icon(canvas, crate::ui::PluginIconKind::Pomodoro, cx, cy, timer_glyph, ink); }
        } else {
            draw_progress_ring(canvas, cx, cy, size, 2.2, item.progress, ink, track);
            self.countdown_art.draw(canvas, crate::ui::PluginIconKind::Countdown, cx, cy, timer_glyph, ink);
        }
    }

    fn draw_side_content(&self, canvas: &Canvas, item: &ActivityItem, rect: Rect, peek: f32, lines: usize,
        title: Option<(f32, f32)>) {
        let design_ctx = StyleContext::current();
        let title = title.unwrap_or_else(|| self.side_peek.title(peek));
        let todo = item.kind.is_todo();
        let cx = rect.left + if todo { lerp(seats::TODO_ICON_X, 21.0, peek) } else { lerp(19.0, 27.0, peek) };
        let cy = rect.center_y();
        if item.kind.compact_notice() {
            let icon_x = if peek <= 0.001 { rect.center_x() } else if rect.center_x() < CENTER_X { rect.right - 18.0 } else { rect.left + 18.0 };
            self.draw_notification_icon(canvas, &item.id, item.kind, &item.payload, &item.summary, icon_x, cy, 22.0, item.accent);
            if peek > 0.1 {
                let at_left = icon_x > rect.center_x();
                let tone = Self::compact_notice_tone(item);
                let ink = colors::with_alpha(theme::accent(tone), peek.clamp(0.0, 1.0));
                let spec = design_ctx.text(TextScale::Reading, TextInk::Color(ink));
                if matches!(item.kind, ActivityKind::QuotaLow | ActivityKind::QuotaReset) {
                    let width = seats::quota_peek_width(&item.summary, &self.assets.fonts)
                        - seats::QUOTA_ICON_LANE - seats::QUOTA_END;
                    let left = if at_left { rect.right - seats::QUOTA_ICON_LANE - width }
                        else { rect.left + seats::QUOTA_ICON_LANE };
                    // Reveal the complete reading from the icon with the shell, never a truncated unit.
                    canvas.save();
                    canvas.clip_rect(rect.with_inset((seats::QUOTA_END, 0.0)), ClipOp::Intersect, true);
                    self.assets.fonts.draw_text_centered_y(canvas, &item.summary, left, cy, width, &spec);
                    canvas.restore();
                } else {
                    let left = if at_left { rect.left + 11.0 } else { rect.left + 35.0 };
                    self.assets.fonts.draw_text_centered_y(canvas, &item.summary, left, cy, (rect.width() - 46.0).max(1.0), &spec);
                }
            }
            return;
        }
        if item.kind == ActivityKind::DeviceCharging {
            self.draw_charge_side(canvas, item, rect, peek, lines, title);
            return;
        }
        match item.kind {
            ActivityKind::FocusTimer | ActivityKind::Download => self.draw_run_icon(canvas, item, cx, cy, lerp(22.0, 30.0, peek)),
            ActivityKind::FileShelf => draw_icon_folder_outline(canvas, cx, cy, 17.0, crate::activity_engine::ActivityTone::display(item.accent)),
            _ => self.draw_notification_icon(canvas, &item.id, item.kind, &item.payload, &item.summary, cx, cy, 24.0, item.accent),
        }
        let stack = crate::archipelago::layout::agent_stack_width(item);
        let x = rect.left + if todo { lerp(seats::TODO_LABEL_X, 36.0, peek) } else { lerp(36.0, 47.0, peek) + stack };
        let end = if todo { seats::TODO_LABEL_END } else { 8.0 };
        let w = (rect.right - x - end).max(4.0);
        let (title_alpha, title_y) = title;
        if title_alpha > 0.0 {
            let color = theme::opacity(theme::text(TextRole::Primary), title_alpha);
            let scale = if todo { TextScale::Body } else { TextScale::Heading };
            self.assets.fonts.draw_text(canvas, &item.title, x, rect.top + 9.0 + title_y, w, &design_ctx.text(scale, TextInk::Color(color)).max_lines(lines));
        }
        let y = lerp(cy, rect.top + if lines == 1 { 41.0 } else { 59.0 }, peek);
        let summary = seats::summary(item);
        if item.kind == ActivityKind::Download && peek > 0.45 && !item.details.is_empty() && !item.unavailable {
            self.assets.fonts.draw_text_centered_y(canvas, &item.details, x, y, w,
                &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)));
            return;
        }
        if let Some((old, time)) = self.compact_effects.get(&item.id).and_then(|motion| motion.label.as_ref()) {
            let row = Rect::from_xywh(x, y - 10.0, w, 20.0);
            LabelSwap::paint(canvas, row, *time,
                |c| self.draw_side_summary(c, item, old, x, y, w),
                |c| self.draw_side_summary(c, item, summary, x, y, w));
        } else {
            self.draw_side_summary(canvas, item, summary, x, y, w);
        }
    }

    fn drawer_badge_rect(&self, rect: Rect) -> Option<Rect> {
        (!self.drawer_rows.is_empty()).then(|| Rect::from_xywh(rect.right - 46.0, rect.center_y() - 11.0, 35.0, 22.0))
    }

    fn render_activity_drawer(
        &mut self, canvas: &Canvas, rect: Rect, downloads: &DownloadStore, live: &LiveSources,
        hub: &AgentHub, interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let header = Rect::from_xywh(rect.left + 16.0, rect.top + 11.0, rect.width() - 32.0, 28.0);
        if let Some(detail) = &mut self.drawer_detail {
            detail.viewed |= interactive;
            let mode = Self::activity_mode(detail.item.kind);
            let available = !detail.item.unavailable;
            let back = Rect::from_xywh(header.left, header.top, 28.0, 28.0);
            self.draw_back_icon_btn(canvas, back, ClickTarget::DrawerBack, interactive);
            let body = Rect::new(rect.left, rect.top + 42.0, rect.right, rect.bottom);
            match mode {
                IslandMode::FocusTimer if available => self.render_focus_card(canvas, body, live, interactive),
                IslandMode::DownloadCard => self.render_download_card(canvas, body, downloads, interactive),
                IslandMode::AgentAsk => self.render_agent_ask_card(canvas, body, hub, interactive),
                _ => self.render_activity_card(canvas, body, interactive),
            }
            return;
        }

        fonts.draw_text_centered_y(canvas, "活动", header.left + 4.0, header.center_y(), 96.0,
            &design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)));
        let close = Rect::from_xywh(header.right - 28.0, header.top, 28.0, 28.0);
        let close_hov = self.hovered == Some(ClickTarget::CloseDrawer);
        self.liquid.button_with(
            canvas,
            ClickTarget::CloseDrawer,
            close,
            14.0,
            ButtonStyle::ghost(),
            close_hov,
            interactive,
            |c, r| {
                draw_icon_close(
                    c,
                    r.center_x(),
                    r.center_y(),
                    11.0,
                    if close_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) },
                );
            },
        );
        if interactive { self.register_btn(close, 14.0, ClickTarget::CloseDrawer); }

        let viewport = Rect::new(header.left, header.bottom + 8.0, header.right, rect.bottom - 14.0);
        let height = drawer::content_height(&self.drawer_rows);
        self.drawer_scroll_max = (height - viewport.height()).max(0.0);
        self.drawer_scroll = self.drawer_scroll.clamp(0.0, self.drawer_scroll_max);
        if self.drawer_rows.is_empty() {
            fonts.draw_text_centered_y(canvas, "暂无收纳活动", viewport.left, viewport.center_y(), viewport.width(),
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            return;
        }
        let clip = Rect::new(viewport.left - 10.0, viewport.top - 4.0, viewport.right + 10.0, viewport.bottom + 6.0);
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
        let mut y = viewport.top - self.drawer_scroll;
        let rows = self.drawer_rows.clone();
        for (hidden, heading) in [(false, "空间收纳"), (true, "已隐藏")] {
            if !rows.iter().any(|item| item.hidden_manual == hidden) { continue; }
            fonts.draw_text(canvas, heading, viewport.left + 6.0, y + 5.0, 150.0, &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)));
            y += 28.0;
            for item in rows.iter().filter(|item| item.hidden_manual == hidden) {
                let row = Rect::from_xywh(viewport.left, y, viewport.width(), 40.0);
                y += 44.0;
                if row.bottom <= viewport.top || row.top >= viewport.bottom { continue; }
                let open = ClickTarget::OpenDrawerItem(item.id.clone(), item.epoch);
                let restore = ClickTarget::SetActivityHidden(item.id.clone(), item.epoch, false);
                let action = Rect::from_xywh(row.right - 83.0, row.top + 7.0, 72.0, 26.0);
                if self.hovered.as_ref() == Some(&open) { theme::draw_surface(canvas, row, 10.0, SurfaceRole::HoverSurface); }
                let title = &item.title;
                let status = if item.unavailable { "来源暂不可用" } else { &item.summary };
                let end = if hidden { action.left - 6.0 } else { row.right - 14.0 };
                let first = (end - row.left) * 0.59;
                let title_inset = if matches!(item.kind, ActivityKind::FocusTimer | ActivityKind::Download) {
                    self.draw_run_icon(canvas, item, row.left + 18.0, row.center_y(), 20.0);
                    34.0
                } else { 10.0 };
                fonts.draw_text_centered_y(canvas, title, row.left + title_inset, row.center_y(), first - title_inset - 3.0,
                    &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                fonts.draw_text_centered_y(canvas, status, row.left + first, row.center_y(), end - row.left - first,
                    &design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
                if hidden { self.draw_frameless_btn(canvas, action, "恢复显示", theme::accent(AccentRole::Blue), self.hovered.as_ref() == Some(&restore)); }
                else { draw_icon_chevron_right(canvas, row.right - 7.0, row.center_y(), 8.0, theme::text(TextRole::Tertiary)); }
                self.register_visible_row(row, viewport, 10.0, open, interactive);
                if hidden { self.register_visible_row(action, viewport, 13.0, restore, interactive); }
            }
        }
        drop(_optics);
        canvas.restore();
        self.scrollbars.draw(canvas, ScrollArea::Drawer, viewport, height, self.drawer_scroll, interactive);
    }

    fn compact_page(&mut self, shell: Rect, rect: Rect, store: &ConfigStore, mon: &SystemMonitor,
        quota: &QuotaStore, live: &LiveSources) -> Option<FrozenPage> {
        // Compact notifications share the capsule shell. Recording them with
        // the expanded card's profile makes FrozenPage reject them on replay.
        let notice = self.compact_notice.as_ref();
        let key = if notice.is_some() { CompactKey::Notice }
            else if self.compact.last() == Some(CompactWidget::Todo) && store.cfg.todo.compact_style == crate::config::TodoCompactStyle::Title {
                self.todo.compact_id.map_or(CompactKey::Empty, CompactKey::TodoTitle)
            } else { self.compact.last().map_or(CompactKey::Empty, CompactKey::Widget) };
        if notice.is_none() && self.compact.multiple() && !self.compact_content.active()
            && !self.is_busy() && self.shell.accepts_compact_input()
        {
            self.compact.register(&mut self.buttons, rect, self.main_shell_rect);
        }
        if self.compact_key.as_ref() != Some(&key) {
            let lane_only = !self.compact_content.active() && notice.is_none()
                && self.compact_key.as_ref().is_some_and(|key| *key != CompactKey::Notice);
            self.compact_key = Some(key);
            if lane_only && !self.reduced_motion {
                self.compact_lane.begin(self.compact_content.snapshot());
            }
        }
        let (banner, link, otp) = match notice {
            Some(CompactNotice::Activity(value)) => (Some(value), None, None),
            Some(CompactNotice::Link(value)) => (None, Some(value), None),
            Some(CompactNotice::Otp(value)) => (None, None, Some(value)),
            None => (None, None, None),
        };
        let kind = if rect.height() > metrics::MAIN_ISLAND_H + 1.0 {
            LayerKind::CompactNotice
        } else { LayerKind::CompactPill };
        let fresh = freeze_page(rect, kind, |c| self.render_compact_main(c, rect, store, mon, quota, live, banner, link, otp))?;
        if self.compact_content.active() {
            freeze_page(shell, kind, |c| self.compact_content.paint(c, shell, fresh))
        } else if self.compact_lane.active() {
            let visible = freeze_page(shell, kind, |c| self.paint_compact_swap(c, shell, &fresh))?;
            self.compact_content.remember(visible.clone());
            Some(visible)
        } else {
            self.compact_content.remember(fresh.clone());
            Some(fresh)
        }
    }

    fn compact_base_pose(&self, width: f32) -> ShellPose {
        let (w, h) = if self.compact.last().is_some() {
            (self.compact.shell_width(width), metrics::MAIN_ISLAND_H)
        } else {
            (metrics::EMPTY_ISLAND_W, metrics::EMPTY_ISLAND_H)
        };
        ShellPose { w, h, r: h * 0.5 }
    }

    fn compact_base_rect(&self, width: f32) -> Rect {
        let pose = self.compact_base_pose(width);
        Rect::from_xywh(CENTER_X - pose.w * 0.5, TOP_Y, pose.w, pose.h)
    }

    fn compact_pose(&self, notice: Option<&CompactNotice>, width: f32) -> ShellPose {
        if self.text_hover {
            let (w, h) = self.text_hover_size;
            return ShellPose { w, h, r: (h * 0.5).min(27.0) };
        }
        let Some(notice) = notice else { return self.compact_base_pose(width); };
        let width = if let CompactNotice::Link(link) = notice {
            let _capsule = self.render_context.unwrap_or_else(UiCtx::current).in_region(Region::MainCapsule).enter();
            let fonts = &self.assets.fonts;
            let (action, domain_spec, action_spec) = link_hint_text(link);
            60.0 + fonts.measure_width(&link.domain, &domain_spec).ceil() + fonts.measure_width(action, &action_spec).ceil()
        } else {
            width
        };
        Self::banner_pose(Some(notice), width)
    }

    fn render_compact_main(
        &self,
        canvas: &Canvas,
        rect: Rect,
        store: &ConfigStore,
        mon: &SystemMonitor,
        quota: &QuotaStore,
        live: &LiveSources,
        banner: Option<&MainBanner>,
        link_banner: Option<&LinkNotice>,
        mail_otp: Option<&MailOtpNotice>,
    ) {
        let design_ctx = StyleContext::current();
        let fonts = &self.assets.fonts;

        // 优先 1：复制链接 5 秒主岛提示（浅色底网站图标 + 域名 + 已复制/打开分享，上限 240 DIP）
        if let Some(link) = link_banner {
            let icon_r = Rect::from_xywh(rect.left + 12.0, rect.center_y() - 10.0, 20.0, 20.0);
            draw_favicon_badge(canvas, icon_r, link, false);

            let (action_txt, default_spec, action_spec) = link_hint_text(link);
            let domain_spec = if self.hovered == Some(ClickTarget::MainIsland) {
                design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Link))
            } else { default_spec };
            let right_w = fonts.measure_width(action_txt, &action_spec).ceil();
            let text_left = icon_r.right + 7.0;
            let text_w = (rect.right - 21.0 - right_w - text_left).max(1.0);
            fonts.draw_text_centered_y(
                canvas,
                &link.domain,
                text_left,
                rect.center_y(),
                text_w,
                &domain_spec,
            );
            fonts.draw_text_centered_y(
                canvas,
                action_txt,
                rect.right - 12.0 - right_w,
                rect.center_y(),
                right_w,
                &action_spec,
            );
            return;
        }

        // 优先 1.5：邮件新验证码一键复制条（点击即复制）
        if let Some(otp) = mail_otp {
            let cy = rect.center_y();
            draw_icon_mail(canvas, rect.left + 22.0, cy, 14.5, theme::accent(AccentRole::Green));
            fonts.draw_text_centered_y(
                canvas,
                &format!("验证码 {}", otp.code),
                rect.left + 36.0,
                cy,
                (rect.width() - 108.0).max(60.0),
                &design_ctx.text(TextScale::Reading, TextInk::Accent(crate::design::roles::AccentRole::Green)),
            );
            fonts.draw_text_centered_y(
                canvas,
                "点击复制",
                rect.right - 68.0,
                cy,
                52.0,
                &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right),
            );
            return;
        }

        if let Some(banner) = banner {
            self.render_notification_banner(canvas, rect, banner, store.cfg.detailed);
            return;
        }

        // 优先 3：真实音乐播放（尊重灵动岛小工具模式：设为“仅展开”或“隐藏”时不抢占收起态主岛）
        if self.compact.single() == Some(CompactWidget::Music) {
            self.draw_compact_music(canvas, rect, live);
            return;
        }

        let cy = rect.center_y();
        let badge = self.drawer_badge_rect(rect);
        let right_edge = badge.map_or(rect.right - 14.0, |badge| badge.left - 8.0);
        if let Some(badge) = badge {
            theme::draw_surface(canvas, badge, 11.0, SurfaceRole::ActivePill);
            let amount = if self.drawer_rows.len() > 99 { "99+".into() } else { self.drawer_rows.len().to_string() };
            let color = if self.drawer_rows.iter().any(|row| !row.hidden_manual && row.priority > crate::activity_engine::Priority::P2) {
                theme::accent(AccentRole::Orange)
            } else { theme::text(TextRole::Primary) };
            fonts.draw_text_centered_y(canvas, &amount, badge.left, cy, badge.width(),
                &design_ctx.text(TextScale::Reading, TextInk::Color(color)).align(TextAlign::Center));
        }

        if self.compact.multiple() {
            self.draw_compact_tiles(canvas, rect, store, mon, quota, live);
            return;
        }

        let summary = match self.compact.single() {
            Some(CompactWidget::Timer(pomo)) => {
                self.render_compact_timer(canvas, rect, right_edge, store, live, pomo);
                return;
            }
            None | Some(CompactWidget::Music) => return,
            Some(CompactWidget::Greeting) => {
                let area = Rect::new(rect.left + 14.0, rect.top, right_edge, rect.bottom);
                self.greeting.draw(canvas, fonts, area, self.reduced_motion);
                return;
            }
            Some(CompactWidget::Todo) => {
                self.render_compact_todo(canvas, rect, right_edge, store);
                return;
            }
            Some(widget) => widget.reading(mon, quota, live),
        };

        if self.compact.has_pin() {
            self.draw_pinned_reading(canvas, rect, right_edge, &summary, mon, live);
            return;
        }
        if self.compact.single() == Some(CompactWidget::Weather) {
            crate::weather_icons::WeatherIcon::current(&live.weather)
                .draw(canvas, (rect.left + 16.0, cy), 18.0, 0.0, false);
        } else {
            let mut dot = Paint::default();
            dot.set_anti_alias(true).set_color(theme::text(TextRole::Secondary));
            canvas.draw_circle((rect.left + 16.0, cy), 3.4, &dot);
        }

        let label_x = rect.left + 26.0;
        let label = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let reading = design_ctx.text(TextScale::Reading, TextInk::Role(TextRole::Secondary))
            .align(TextAlign::Right);
        let available = (right_edge - label_x).max(0.0);
        let mut label_space = available;
        if let Some((text, width)) = crate::tasklet_monitor::capsule_reading(
            fonts, &reading, &summary, &mon.clock_hhmm, available,
        ) {
            fonts.draw_text_centered_y(canvas, &text, right_edge - width, cy, width, &reading);
            label_space -= width + 8.0;
        }
        if fonts.measure_width("摸鱼中", &label).ceil() + 2.0 <= label_space {
            fonts.draw_text_centered_y(canvas, "摸鱼中", label_x, cy, label_space, &label);
        }
    }

    /// 极简 28×28 圆形 `<` 返回图标按钮（全概览子卡片与活动详情统一使用，不带“返回”文字）
    fn draw_back_icon_btn(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        target: ClickTarget,
        interactive: bool,
    ) {
        let role = if self.hovered.as_ref() == Some(&target) { TextRole::Primary } else { TextRole::Secondary };
        self.draw_back_icon_with_ink(canvas, rect, target, interactive, theme::text(role));
    }

    fn draw_back_icon_with_ink(&mut self, canvas: &Canvas, rect: Rect, target: ClickTarget, interactive: bool, ink: Color) {
        let hovered = self.hovered.as_ref() == Some(&target);
        self.liquid.button_with(
            canvas,
            target.clone(),
            rect,
            rect.height() * 0.5,
            ButtonStyle::themed(ButtonRole::Icon),
            hovered,
            interactive,
            |c, r| {
                draw_icon_back_chevron(c, r.center_x() - 0.5, r.center_y(), 12.0, ink);
            },
        );
        if interactive {
            self.register_btn(rect, rect.height() * 0.5, target);
        }
    }

    fn draw_workspace_tab_bar(&mut self, canvas: &Canvas, rect: Rect, pad_x: f32, interactive: bool) -> (Rect, Rect) {
        let tab_bar_y = rect.top + TAB_PAD_Y;
        let tab_h = TAB_HEIGHT;
        let btn_w = 42.0;
        let gap = 4.0;
        let tabs_left = rect.left + pad_x;
        let tabs_total_w = 4.0 * btn_w + 3.0 * gap; // 180px
        let toolbar_left = tabs_left + tabs_total_w + 12.0; // padding-left: 192px 对齐原版 CSS

        // 顶部页签右侧空白头区：点击直接进入设置（各页的右侧按钮后注册，优先于空白头区命中）
        let header_blank = Rect::from_xywh(
            toolbar_left - 4.0,
            rect.top + 6.0,
            (rect.right - toolbar_left - 8.0).max(40.0),
            tab_h + 12.0,
        );
        // 文件暂存和剪贴板工具栏随页面滑动，等控件命中与画面重新对齐后再开放空白处。
        let toolbar_in_motion = matches!(self.active_tab, 1 | 2) && self.workspace_push.is_some();
        if interactive && !toolbar_in_motion {
            self.register_btn(header_blank, 14.0, ClickTarget::WorkspaceHeaderToSettings);
        }

        let boxes: Vec<_> = (0..4)
            .map(|i| {
                control_geometry(Rect::from_xywh(
                    tabs_left + i as f32 * (btn_w + gap),
                    tab_bar_y,
                    btn_w,
                    tab_h,
                ))
            })
            .collect();
        let visible = Rect::from_xywh(tabs_left, tab_bar_y, tabs_total_w, tab_h);
        let pose = if interactive && self.liquid.enabled() {
            self.liquid.tabs("workspace.tabs", boxes, visible, self.active_tab, true)
        } else {
            None
        };

        if let Some(pose) = pose {
            // 精致凹槽玻璃轨道 + 满血液态水滴 + 图标按透镜覆盖度实时点亮（绝无拖影灰框与死灰块）。
            let dock = Rect::from_xywh(tabs_left - 3.0, tab_bar_y - 3.0, tabs_total_w + 6.0, tab_h + 6.0);
            let icons = self.assets.clone();
            let hovered = self.hovered.clone();
            render_liquid_tabs(canvas, &pose, Some((dock, 20.0)), |c, i, brect, focus| {
                let is_hov = !pose.moving && hovered == Some(ClickTarget::WorkspaceTab(i));
                let muted = if is_hov {
                    theme::text(TextRole::Secondary)
                } else {
                    theme::text(TextRole::Muted)
                };
                let col = crate::ui::lerp_color(muted, theme::text(TextRole::Primary), focus);
                icons.icons.draw_workspace_tab(c, i, brect.center_x(), brect.center_y(), col);
            });
            for i in 0..4 {
                let bx = tabs_left + i as f32 * (btn_w + gap);
                let brect = Rect::from_xywh(bx, tab_bar_y, btn_w, tab_h);
                if interactive {
                    self.register_btn(brect, 17.0, ClickTarget::WorkspaceTab(i));
                }
            }
        } else {
            // 经典模式：保持原版单层流动圆形高亮背景（#28282d）与图标按压回弹。
            let hl_l = tabs_left + self.tab_slider.left.value;
            let hl_r = tabs_left + self.tab_slider.right.value;
            let hl_rect = Rect::new(hl_l, tab_bar_y, hl_r.max(hl_l + 12.0), tab_bar_y + tab_h);
            theme::draw_surface(canvas, hl_rect, 17.0, SurfaceRole::ActivePill);

            for i in 0..4 {
                let bx = tabs_left + i as f32 * (btn_w + gap);
                let brect = Rect::from_xywh(bx, tab_bar_y, btn_w, tab_h);
                let active = self.active_tab == i;
                let hov = self.hovered == Some(ClickTarget::WorkspaceTab(i));
                if !active && hov {
                    theme::draw_surface(canvas, brect, 17.0, SurfaceRole::HoverSurface);
                }
                canvas.save();
                canvas.translate((brect.center_x(), brect.center_y()));
                let press = self.tab_press[i].value;
                canvas.scale((press, press));
                canvas.translate((-brect.center_x(), -brect.center_y()));
                self.assets.icons.draw_workspace_tab(
                    canvas,
                    i,
                    brect.center_x(),
                    brect.center_y(),
                    if active { theme::text(TextRole::Primary) } else { theme::text(TextRole::Muted) },
                );
                canvas.restore();
                if interactive {
                    self.register_btn(brect, 17.0, ClickTarget::WorkspaceTab(i));
                }
            }
        }

        let toolbar_rect = Rect::new(
            toolbar_left,
            tab_bar_y,
            rect.right - pad_x,
            tab_bar_y + tab_h,
        );
        let body = Rect::new(
            rect.left + pad_x,
            tab_bar_y + tab_h + TAB_PAD_Y,
            rect.right - pad_x,
            rect.bottom - WORKSPACE_BOTTOM,
        );
        (toolbar_rect, body)
    }

    /// 560 DIP 主岛工作区（严格对齐原版 screenshot 1/2 与 island-design.css：纯黑平铺 + 顶部共享单行工具栏）
    fn render_workspace(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        store: &ConfigStore,
        quota: &QuotaStore,
        clipboard: &ClipboardStore,
        shelf: &FileShelfStore,
        live: &LiveSources,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        hub: &AgentHub,
        mail: &MailStore,
        interactive: bool,
    ) {
        // The quota provider owns this workspace page, including its selector and account details.
        let _quota = (self.active_tab == 3).then(|| UiCtx::current().in_slot(PluginSlot::DetailCard).enter());
        let pad_x = 18.0;
        let detail = Rect::new(rect.left + pad_x, rect.top + 14.0, rect.right - pad_x, rect.bottom - 16.0);
        if self.active_tab == 0 && self.overview_sub != OverviewSubView::Main {
            let live_hits = interactive && (!self.board_content.active() || self.board_content.incoming_opacity() > 0.7);
            if let Some(fresh) = freeze_page(rect, LayerKind::ExpandedPanel, |c| {
                self.render_tab_overview(c, detail, store, quota, live, mon, hw, hub, mail, live_hits);
            }) {
                self.paint_workspace_page(canvas, fresh);
            }
            return;
        }
        if self.active_tab == 2 && self.clip_image_preview.is_some() {
            let live_hits = interactive && (!self.board_content.active() || self.board_content.incoming_opacity() > 0.7);
            if let Some(fresh) = freeze_page(rect, LayerKind::ExpandedPanel, |c| {
                self.render_clip_image_preview(c, detail, clipboard, live_hits);
            }) {
                self.paint_workspace_page(canvas, fresh);
            }
            return;
        }
        if self.active_tab == 3 && (self.board_account.is_some() || self.board_statistics) {
            let live_hits = interactive && (!self.board_content.active() || self.board_content.incoming_opacity() > 0.7);
            if let Some(fresh) = freeze_page(rect, LayerKind::ExpandedPanel, |c| self.render_board_detail(c, detail, store, quota, live_hits)) {
                self.paint_workspace_page(canvas, fresh);
            }
            return;
        }

        // 概览首页与剪贴板列表在非横向切页时，将顶部 4 页签栏与列表一并冻入帧快照，
        // 进入子卡片（邮件/天气/设备/音乐/剪贴板看图）时可随 ContentMorph 一同光学模糊退场与焦点回归。
        if matches!(self.active_tab, 0 | 2) && self.workspace_push.is_none() {
            let live_hits = interactive && (!self.board_content.active() || self.board_content.incoming_opacity() > 0.7);
            if let Some(fresh) = freeze_page(rect, LayerKind::ExpandedPanel, |c| {
                let (toolbar_rect, body) = self.draw_workspace_tab_bar(c, rect, pad_x, live_hits);
                if self.active_tab == 0 {
                    self.render_tab_overview(c, body, store, quota, live, mon, hw, hub, mail, live_hits);
                } else {
                    self.render_tab_clipboard(c, toolbar_rect, body, clipboard, live_hits);
                }
            }) {
                self.paint_workspace_page(canvas, fresh);
            }
            return;
        }

        let (toolbar_rect, body) = self.draw_workspace_tab_bar(canvas, rect, pad_x, interactive);
        let live_hits = interactive && self.workspace_push.is_none()
            && (!self.board_content.active() || self.board_content.incoming_opacity() > 0.7);
        // Tab 3（额度/用量）在静止或「额度↔用量」切换时，将顶部「额度/用量 · 统计 · 配置」工具栏固定在页头直绘，
        // 避免切页动画期间工具栏跟着冻结页面滑出再回退经典滑块，彻底杜绝多次切换跳动 Bug。
        let keep_quota_toolbar = self.active_tab == 3 && (self.workspace_push.is_none() || self.board_mode_push);
        if keep_quota_toolbar {
            self.render_tab_quota_toolbar(canvas, toolbar_rect, interactive);
        }
        if let Some(fresh) = freeze_page(rect, LayerKind::ExpandedPanel, |c| match self.active_tab {
            0 => self.render_tab_overview(c, body, store, quota, live, mon, hw, hub, mail, live_hits),
            1 => self.render_tab_shelf(c, toolbar_rect, body, shelf, live_hits),
            2 => self.render_tab_clipboard(c, toolbar_rect, body, clipboard, live_hits),
            _ if keep_quota_toolbar => self.render_tab_quota_body(c, body, store, quota, live_hits),
            _ => self.render_tab_quota(c, toolbar_rect, body, store, quota, live_hits),
        }) {
            self.paint_workspace_page(canvas, fresh);
        }
    }

    fn paint_workspace_page(&mut self, canvas: &Canvas, fresh: FrozenPage) {
        let composite = if self.board_content.active() {
            freeze_page(self.main_shell_rect, LayerKind::ExpandedPanel, |c| self.board_content.paint(c, self.main_shell_rect, fresh.clone()))
        } else if let Some(exchange) = &self.workspace_push {
            let header_exclude = if self.board_mode_push {
                Rect::from_xywh(fresh.bounds.left, fresh.bounds.top, fresh.bounds.width(), 54.0)
            } else {
                Rect::from_xywh(fresh.bounds.left + 14.0, fresh.bounds.top + 10.0, 188.0, 42.0)
            };
            freeze_page(fresh.bounds, LayerKind::ExpandedPanel, |c| {
                c.save();
                c.clip_rect(header_exclude, ClipOp::Difference, false);
                let _coverage_clip = crate::graphics::liquidglass::clip_rect(c, header_exclude, ClipOp::Difference, false);
                exchange.draw(c, &fresh);
                c.restore();
            })
        } else { None };
        let displayed = composite.unwrap_or(fresh);
        displayed.draw(canvas, (0.0, 0.0), InkFrame::SHARP);
        self.workspace_picture = Some(displayed);
    }

    /// Tab 0 · 概览（主视图 + 原生收件箱/正文阅读/外设电量/天气子视图）
    fn render_tab_overview(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        store: &ConfigStore,
        quota: &QuotaStore,
        live: &LiveSources,
        mon: &SystemMonitor,
        hw: &HardwareSnapshot,
        hub: &AgentHub,
        mail: &MailStore,
        interactive: bool,
    ) {
        let slot = if self.overview_sub == OverviewSubView::Main { PluginSlot::OverviewRow } else { PluginSlot::DetailCard };
        let _plugin = UiCtx::current().in_slot(slot).enter();
        match self.overview_sub.clone() {
            OverviewSubView::TodayTokens => {
                self.render_today_card(canvas, body, quota, interactive);
                return;
            }
            OverviewSubView::MailInbox => {
                self.render_overview_mail_inbox(canvas, body, mail, interactive);
                return;
            }
            OverviewSubView::MailReader {
                account_id,
                uid,
                subject,
                from,
                from_addr,
                date,
                otp,
                attachments_count,
                body: content,
                html,
                inline_images,
            } => {
                self.render_overview_mail_reader(
                    canvas,
                    body,
                    &account_id,
                    uid,
                    &subject,
                    &from,
                    &from_addr,
                    &date,
                    otp.as_deref(),
                    attachments_count,
                    &content,
                    &html,
                    &inline_images,
                    interactive,
                );
                return;
            }
            OverviewSubView::Devices => {
                self.render_overview_devices(canvas, body, live, interactive);
                return;
            }
            OverviewSubView::Weather => {
                self.render_overview_weather(canvas, body, store, live, interactive);
                return;
            }
            OverviewSubView::Monitor => {
                self.render_overview_monitor(canvas, body, &store.cfg.monitor.card, mon, hw, interactive);
                return;
            }
            OverviewSubView::Todo => { self.render_todos(canvas, body, store, interactive); return; }
            OverviewSubView::Timer(pomo) => { self.render_timer_detail(canvas, body, store, live, pomo, interactive); return; }
            OverviewSubView::Music => { self.render_music_detail(canvas, body, live, interactive); return; }
            OverviewSubView::Main => {}
        }

        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        // Only the tabs are fixed. The activity row scrolls with the widgets
        // without becoming a draggable entry in the saved widget order.
        use overview_sort::Row;
        let viewport = body;
        let rows = self.overview_rows(store, live.music.active);
        let content_h = OVERVIEW_ACTIVITY_HEIGHT + rows.iter().copied().map(Row::height).sum::<f32>();
        self.overview_scroll_max = (content_h - viewport.height()).max(0.0);
        self.overview_scroll = self.overview_scroll.min(self.overview_scroll_max);
        self.overview_clip = Some(viewport);
        canvas.save();
        canvas.clip_rect(viewport, ClipOp::Intersect, false);
        let coverage = crate::graphics::liquidglass::clip_rect(canvas, viewport, ClipOp::Intersect, false);
        let y = viewport.top - self.overview_scroll;
        if self.overview_scroll < OVERVIEW_ACTIVITY_HEIGHT {
            self.draw_overview_activity(canvas, body, y, store, live, hub, quota, interactive);
        }

        let draw_hairline = |canvas: &Canvas, ly: f32| {
            let mut p = Paint::default();
            p.set_color(theme::divider());
            canvas.draw_line((body.left + OVERVIEW_TEXT_INSET, ly), (body.right - 4.0, ly), &p);
        };

        for frame in self.overview_frames(canvas, viewport, &rows, interactive) {
            let r = frame.rect;
            if frame.divider { draw_hairline(canvas, r.top); }
            if frame.lift > 0.0 { overview_sort::draw_lift(canvas, r, frame.lift); }
            match frame.row {
                Row::Music => {
                    if self.hovered == Some(ClickTarget::OverviewMusicRow) {
                        theme::draw_surface(canvas, r, 13.0, SurfaceRole::HoverSurface);
                    }
                    let cover = Rect::from_xywh(r.left + 4.0, r.center_y() - 12.0, 24.0, 24.0);
                    draw_cover(canvas, cover, live.music_media.artwork());
                    fonts.draw_text_centered_y(canvas, &live.music.title, r.left + OVERVIEW_TEXT_INSET, r.center_y(), r.width() - 80.0,
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                    if interactive { self.register_btn(r, 14.0, ClickTarget::OverviewMusicRow); }
                }
                Row::Focus | Row::Timer => {
                    self.draw_timer_overview(canvas, r, store, live, frame.row == Row::Focus, interactive);
                }
                Row::Tokens => {
                    let hov = self.hovered == Some(ClickTarget::OverviewTokenRow);
                    if hov {
                        theme::draw_surface(canvas, r, 14.0, SurfaceRole::HoverSurface);
                    }
                    draw_icon_braces(canvas, r.left + 16.0, r.center_y(), 17.0, theme::accent(AccentRole::Cyan));
                    fonts.draw_text(
                        canvas,
                        "今日 Token",
                        r.left + OVERVIEW_TEXT_INSET,
                        r.top + 11.0,
                        220.0,
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
                    );
                    let sub = if quota.usage.ready { format!("输出 {}", Self::format_compact_tokens(quota.today_all_output)) }
                        else { "等待读取用量".into() };
                    fonts.draw_text(
                        canvas,
                        &sub,
                        r.left + OVERVIEW_TEXT_INSET,
                        r.top + 33.0,
                        220.0,
                        &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
                    );
                    let val = if quota.usage.ready { Self::format_compact_tokens(quota.today_all_tokens) } else { "—".into() };
                    fonts.draw_text_centered_y(
                        canvas,
                        &val,
                        r.right - 130.0,
                        r.center_y(),
                        104.0,
                        &StyleContext::current().text(TextScale::ProminentReading, TextInk::Role(TextRole::Primary)).align(TextAlign::Right),
                    );
                    if interactive {
                        self.register_btn(r, 14.0, ClickTarget::OverviewTokenRow);
                    }
                }
                Row::Monitor => {
                    self.draw_monitor_overview_row(canvas, r, &store.cfg.monitor.card, mon, hw, interactive);
                }
                Row::Weather => {
                    let hov = self.hovered == Some(ClickTarget::OverviewWeatherRow);
                    if hov {
                        let style = StyleContext::current().controls().hovering_card();
                        theme::draw_styled_surface(canvas, r, 14.0, style);
                    }
                    weather::draw_weather_row_icon(canvas, r, &live.weather, self.weather_time_s, hov && !self.reduced_motion);
                    fonts.draw_text(
                        canvas,
                        "天气",
                        r.left + OVERVIEW_TEXT_INSET,
                        r.top + 11.0,
                        220.0,
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
                    );
                    let sub = if live.weather.loaded && live.weather.error.is_some() {
                        format!("{}  上次天气  {}", live.weather.city, live.weather.condition)
                    } else if let Some(today) = live.weather.daily.first().filter(|day| day.day_label == "今天") {
                        format!("{}  {}–{}  {}", live.weather.condition, crate::weather_api::degrees(today.low_c), crate::weather_api::degrees(today.high_c), live.weather.city)
                    } else if live.weather.loaded {
                        format!("{}  {}", live.weather.condition, live.weather.city)
                    } else if live.weather_loading() {
                        format!("{}  正在获取天气…", live.weather.city)
                    } else {
                        let status = live.weather.error.map_or("天气暂不可用", |error| error.message());
                        format!("{}  {status}", live.weather.city)
                    };
                    fonts.draw_text(
                        canvas,
                        &sub,
                        r.left + OVERVIEW_TEXT_INSET,
                        r.top + 33.0,
                        260.0,
                        &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Secondary)),
                    );
                    if live.weather.loaded {
                        let spark = Rect::from_xywh(r.right - 128.0, r.center_y() - 9.0, 60.0, 18.0);
                        weather::draw_temperature_curve(canvas, spark, &live.weather.hourly_temps, false, false);
                        fonts.draw_text_centered_y(
                            canvas,
                            &crate::weather_api::degrees(live.weather.temp_c),
                            r.right - 64.0,
                            r.center_y(),
                            38.0,
                            &weather::summary_reading(TextRole::Primary).align(TextAlign::Right),
                        );
                    } else {
                        fonts.draw_text_centered_y(
                            canvas,
                            "—",
                            r.right - 64.0,
                            r.center_y(),
                            38.0,
                            &weather::summary_reading(TextRole::Tertiary).align(TextAlign::Right),
                        );
                    }
                    if interactive {
                        self.register_btn(r, 14.0, ClickTarget::OverviewWeatherRow);
                    }
                }
                Row::Todo => {
                    self.draw_todo_overview(canvas, r, store, interactive);
                }
                Row::Devices => {
                    let hov = self.hovered == Some(ClickTarget::OverviewDeviceRow);
                    if hov {
                        theme::draw_surface(canvas, r, 14.0, SurfaceRole::HoverSurface);
                    }
                    draw_icon_battery(canvas, r.left + 16.0, r.center_y(), 17.0, theme::accent(AccentRole::Green));
                    fonts.draw_text_centered_y(
                        canvas,
                        "设备电量",
                        r.left + OVERVIEW_TEXT_INSET,
                        r.center_y(),
                        200.0,
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
                    );
                    let connected = live.connected_devices().len();
                    let dev_val = if connected > 0 {
                        format!("{connected} 台")
                    } else {
                        format!("{} 台", live.devices.len())
                    };
                    fonts.draw_text_centered_y(
                        canvas,
                        &dev_val,
                        r.right - 110.0,
                        r.center_y(),
                        84.0,
                        &StyleContext::current().text(TextScale::ProminentReading, TextInk::Role(TextRole::Primary)).align(TextAlign::Right),
                    );
                    if interactive {
                        self.register_btn(r, 14.0, ClickTarget::OverviewDeviceRow);
                    }
                }
                Row::Mail => {
                    let hov = self.hovered == Some(ClickTarget::OverviewMailRow);
                    if hov {
                        theme::draw_surface(canvas, r, 14.0, SurfaceRole::HoverSurface);
                    }
                    draw_icon_mail(canvas, r.left + 16.0, r.center_y(), 17.0, theme::text(TextRole::Secondary));
                    fonts.draw_text_centered_y(
                        canvas,
                        "邮件",
                        r.left + OVERVIEW_TEXT_INSET,
                        r.center_y(),
                        200.0,
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
                    );
                    let unread = mail.unread_count;
                    let mail_val = if unread > 0 {
                        format!("{unread} 封未读")
                    } else {
                        "无未读".into()
                    };
                    fonts.draw_text_centered_y(
                        canvas,
                        &mail_val,
                        r.right - 150.0,
                        r.center_y(),
                        124.0,
                        &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)).align(TextAlign::Right),
                    );
                    if interactive {
                        self.register_btn(r, 14.0, ClickTarget::OverviewMailRow);
                    }
                }
            }
            overview_sort::draw_accessory(canvas, r, frame.lift);
        }
        self.overview_clip = None;
        drop(coverage);
        canvas.restore();
        self.scrollbars.draw(canvas, ScrollArea::Overview, viewport, content_h, self.overview_scroll, interactive);
    }

    fn draw_overview_activity(&mut self, canvas: &Canvas, body: Rect, y: f32, store: &ConfigStore,
        live: &LiveSources, hub: &AgentHub, quota: &QuotaStore, interactive: bool) {
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let av_rect = Rect::from_xywh(body.left, y + 4.0, 32.0, 32.0);
        if interactive && live.pets.get(&store.cfg.pet).is_some() { self.pet_avatar_rect = Some(av_rect); }
        if let Some(image) = &live.pet_avatar {
            canvas.save();
            canvas.clip_rrect(RRect::new_oval(av_rect), ClipOp::Intersect, true);
            crate::pet_sprite::draw_part(canvas, image, None, av_rect);
            canvas.restore();
        } else {
            crate::primitives::draw_pet_paw(canvas, av_rect.center_x(), av_rect.center_y(), theme::text(TextRole::Secondary));
        }
        if store.cfg.out {
            let mut ring = Paint::default();
            ring.set_anti_alias(true);
            ring.set_style(skia_safe::paint::Style::Stroke);
            ring.set_stroke_width(1.0);
            ring.set_color(StyleContext::current().accent_pair(AccentRole::Purple).border);
            canvas.draw_oval(av_rect, &ring);
        }

        let drawer = (!self.drawer_rows.is_empty()).then(|| Rect::from_xywh(body.right - 78.0, av_rect.center_y() - 13.0, 78.0, 26.0));
        if let Some(button) = drawer {
            self.draw_frameless_btn(canvas, button, &format!("活动 {}", self.drawer_rows.len()), theme::accent(AccentRole::Blue),
                self.hovered == Some(ClickTarget::ActivityDrawer));
            if interactive { self.register_btn(button, 13.0, ClickTarget::ActivityDrawer); }
        }
        let right_edge = drawer.map_or(body.right, |button| button.left - 8.0);
        let hud = hub.summary();
        let x = body.left + OVERVIEW_TEXT_INSET;
        let progress = crate::agent_progress::display_progress(&hud, self.original_progress(), &quota.usage);
        if let Some(progress) = progress {
            let agent = progress.agent.map(AgentHub::agent_display_name).unwrap_or("Agent");
            let phase = if progress.waiting { "等待处理" } else { "运行中" };
            let color = if progress.waiting { theme::accent(AccentRole::Orange) } else { theme::text(TextRole::Primary) };
            let step = progress.step.trim();
            let detail = store.cfg.detailed && !step.is_empty() && step != phase;
            let head_y = if detail { av_rect.center_y() - 9.0 } else { av_rect.center_y() };
            fonts.draw_text_centered_y(canvas, &format!("{agent}  {phase}"), x, head_y,
                (right_edge - x - if progress.since.is_some() { 72.0 } else { 0.0 }).max(0.0),
                &StyleContext::current().text(TextScale::Heading, TextInk::Color(color)));
            if detail {
                fonts.draw_text_centered_y(canvas, step, x, av_rect.center_y() + 10.0,
                    (right_edge - x - 4.0).max(0.0), &StyleContext::current().text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));
            }
            if let Some(since) = progress.since {
                let elapsed = crate::agent_hub::now_ms().saturating_sub(since) / 1000;
                let timer = if elapsed >= 3600 {
                    format!("{}:{:02}:{:02}", elapsed / 3600, elapsed / 60 % 60, elapsed % 60)
                } else { format!("{:02}:{:02}", elapsed / 60, elapsed % 60) };
                fonts.draw_text_centered_y(canvas, &timer, right_edge - 72.0, head_y, 68.0,
                    &StyleContext::current().text(TextScale::Reading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
            }
            if interactive {
                if let Some(sid) = progress.jump_session.map(str::to_owned) {
                    let row_r = Rect::from_xywh(x - 2.0, y, right_edge - x + 2.0, 40.0);
                    self.register_btn(row_r, 14.0, ClickTarget::AgentJumpSession(sid));
                }
            }
        } else {
            fonts.draw_text_centered_y(canvas, "摸鱼中", x, av_rect.center_y(),
                (right_edge - x).max(0.0), &StyleContext::current().text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        }
    }

    /// 概览子视图 1：轻量收件箱（极简 `<` 返回 + 克制深灰玻璃验证码芯片 + 对角展开直达设置完整邮箱）
    fn render_overview_mail_inbox(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        mail: &MailStore,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        let hdr_h = 30.0;
        let back_r = Rect::from_xywh(body.left, body.top + 1.0, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back_r, ClickTarget::OverviewBack, interactive);

        let title_x = back_r.right + 10.0;
        let title_spec = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let title_w = fonts.measure_width("收件箱", &title_spec).ceil() + 2.0;
        fonts.draw_text_centered_y(canvas, "收件箱", title_x, back_r.center_y(), title_w, &title_spec);
        if mail.unread_count > 0 {
            let badge_txt = format!("{}", mail.unread_count);
            let badge_spec = design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center);
            let bw = (fonts.measure_width(&badge_txt, &badge_spec).ceil() + 12.0).max(20.0);
            let badge_r = Rect::from_xywh(title_x + title_w + 6.0, back_r.center_y() - 9.0, bw, 18.0);
            theme::draw_surface(canvas, badge_r, 9.0, SurfaceRole::NestedCard);
            fonts.draw_text_centered_y(canvas, &badge_txt, badge_r.left, badge_r.center_y(), badge_r.width(), &badge_spec);
        }

        // 右上角：中性细线条对角展开按钮（直达 设置→邮件）+ 仅未读胶囊
        let open_tgt = ClickTarget::MailOpenSettings(None);
        let expand_r = Rect::from_xywh(body.right - 28.0, body.top + 1.0, 28.0, 28.0);
        let expand_hov = self.hovered.as_ref() == Some(&open_tgt);
        self.liquid.button_with(
            canvas,
            open_tgt.clone(),
            expand_r,
            14.0,
            ButtonStyle::themed(ButtonRole::Icon),
            expand_hov,
            interactive,
            |c, r| {
                draw_icon_expand_diag(
                    c,
                    r.center_x(),
                    r.center_y(),
                    14.0,
                    if expand_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) },
                );
            },
        );
        if interactive {
            self.register_btn(expand_r, 14.0, open_tgt);
        }

        let filt_r = Rect::from_xywh(expand_r.left - 66.0, body.top + 2.0, 58.0, 26.0);
        let filt_hov = self.hovered == Some(ClickTarget::MailToggleUnreadOnly);
        let filter_style = ButtonStyle::themed(if self.mail_unread_only { ButtonRole::Accent(AccentRole::Blue) } else { ButtonRole::Glass });
        let filt_ink = filter_style.foreground;
        self.liquid.button_with(
            canvas,
            ClickTarget::MailToggleUnreadOnly,
            filt_r,
            13.0,
            filter_style,
            filt_hov,
            interactive,
            |c, r| {
                fonts.draw_text_centered_y(
                    c,
                    "仅未读",
                    r.left,
                    r.center_y(),
                    r.width(),
                    &design_ctx.text(TextScale::Label, TextInk::Color(filt_ink)).align(TextAlign::Center),
                );
            },
        );
        if interactive {
            self.register_btn(filt_r, 13.0, ClickTarget::MailToggleUnreadOnly);
        }

        let mut sep_paint = Paint::default();
        sep_paint.set_color(theme::divider());
        canvas.draw_line((body.left, body.top + hdr_h + 6.0), (body.right, body.top + hdr_h + 6.0), &sep_paint);

        let list_rect = Rect::new(body.left, body.top + hdr_h + 10.0, body.right, body.bottom);
        let items: Vec<_> = mail
            .entries
            .iter()
            .filter(|m| !self.mail_unread_only || !m.seen)
            .take(120)
            .collect();

        if items.is_empty() {
            fonts.draw_text_centered_y(
                canvas,
                if self.mail_unread_only { "暂无未读邮件" } else { "暂无邮件" },
                list_rect.left,
                list_rect.center_y(),
                list_rect.width(),
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Center),
            );
            return;
        }

        let row_h = 62.0;
        let content_h = items.len() as f32 * row_h;
        let max_scroll = (content_h - list_rect.height()).max(0.0);
        self.mail_scroll = self.mail_scroll.clamp(0.0, max_scroll);

        let clip = Rect::new(list_rect.left - 10.0, list_rect.top, list_rect.right + 10.0, list_rect.bottom + 6.0);
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);

        let hovered_row = match self.hovered.as_ref() {
            Some(ClickTarget::MailOpenLetter(account, uid)) =>
                items.iter().position(|mail| &mail.account_id == account && mail.uid == *uid),
            Some(ClickTarget::MailCopyOtp(code)) =>
                items.iter().position(|mail| mail.otp.as_ref() == Some(code)),
            _ => None,
        };
        for (i, m) in items.iter().enumerate() {
            let ry = list_rect.top + i as f32 * row_h - self.mail_scroll;
            if ry + row_h < list_rect.top || ry > list_rect.bottom {
                continue;
            }
            let r = Rect::from_xywh(list_rect.left, ry, list_rect.width() - 6.0, row_h);
            let open_letter = ClickTarget::MailOpenLetter(m.account_id.clone(), m.uid);
            let hov = self.hovered.as_ref() == Some(&open_letter);
            if notifications::group_separator_visible(i, hovered_row) {
                canvas.draw_line((r.left + 16.0, ry), (r.right - 4.0, ry), &sep_paint);
            }
            if hov {
                theme::draw_surface(canvas, r.with_inset((0.0, 1.0)), 12.0, SurfaceRole::HoverSurface);
            }

            if !m.seen {
                let mut dot = Paint::default();
                dot.set_anti_alias(true);
                dot.set_color(theme::accent(AccentRole::Blue));
                canvas.draw_circle((r.left + 8.0, ry + 18.0), 3.1, &dot);
            }

            let tx = r.left + 18.0;
            let date_w = 78.0;
            fonts.draw_text(
                canvas,
                &m.from_name,
                tx,
                ry + 9.0,
                (r.width() - 26.0 - date_w).max(120.0),
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)).emphasized(!m.seen),
            );
            fonts.draw_text(
                canvas,
                &m.date_label,
                r.right - date_w - 6.0,
                ry + 10.0,
                date_w,
                &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Right),
            );

            let mut subj_right = r.right - 8.0;
            let mut otp_hit: Option<(Rect, ClickTarget)> = None;
            if let Some(code) = &m.otp {
                let copied = self.mail_otp_copied.as_ref().is_some_and(|(c, _)| c == code);
                let num_w = fonts.measure_width(code, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))).ceil();
                let chip_w = (num_w + 38.0).clamp(78.0, 114.0);
                let otp_r = Rect::from_xywh(r.right - chip_w - 6.0, ry + 30.0, chip_w, 22.0);
                let otp_tgt = ClickTarget::MailCopyOtp(code.clone());
                let otp_hov = self.hovered.as_ref() == Some(&otp_tgt);
                draw_code_chip(canvas, fonts, otp_r, code, copied, otp_hov);
                if interactive && otp_r.top >= list_rect.top && otp_r.bottom <= list_rect.bottom {
                    otp_hit = Some((otp_r, otp_tgt));
                }
                subj_right = otp_r.left - 8.0;
            }

            let tw = (subj_right - tx).max(120.0);
            fonts.draw_text(
                canvas,
                &m.subject,
                tx,
                ry + 27.0,
                tw,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)),
            );
            fonts.draw_text(
                canvas,
                &m.snippet,
                tx,
                ry + 43.0,
                tw,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)),
            );

            let mut visible_row = r;
            if interactive && visible_row.intersect(list_rect) {
                self.register_context_row(visible_row, open_letter.clone());
            }
            self.register_visible_row(r, list_rect, 12.0, open_letter, interactive);
            if let Some((otp_r, otp_tgt)) = otp_hit {
                self.register_visible_row(otp_r, list_rect, 11.0, otp_tgt, interactive);
            }
        }
        drop(_optics);
        canvas.restore();
        self.scrollbars.draw(canvas, ScrollArea::Mail, list_rect, content_h, self.mail_scroll, interactive);
    }

    /// 概览子视图 2：轻量邮件正文阅读器（支持拖动选字 + Ctrl+C；顶部克制验证码芯片 + 对角展开直达设置阅读）
    #[allow(clippy::too_many_arguments)]
    fn render_overview_mail_reader(
        &mut self,
        canvas: &Canvas,
        body: Rect,
        account_id: &str,
        uid: u64,
        subject: &str,
        from: &str,
        from_addr: &str,
        date: &str,
        otp: Option<&str>,
        attachments_count: usize,
        content: &str,
        html: &str,
        inline_images: &serde_json::Value,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        let hdr_h = 30.0;
        let back_r = Rect::from_xywh(body.left, body.top + 1.0, 28.0, 28.0);
        self.draw_back_icon_btn(canvas, back_r, ClickTarget::OverviewBack, interactive);

        // 右侧控件（从右向左排布）：对角展开按钮 → 验证码芯片（若有）→ 复制选中 / 轻提示（若有）
        let mut right_edge = body.right;
        let open_tgt = ClickTarget::MailOpenSettings(Some((account_id.to_owned(), uid)));
        let expand_r = Rect::from_xywh(right_edge - 28.0, body.top + 1.0, 28.0, 28.0);
        let expand_hov = self.hovered.as_ref() == Some(&open_tgt);
        self.liquid.button_with(
            canvas,
            open_tgt.clone(),
            expand_r,
            14.0,
            ButtonStyle::themed(ButtonRole::Icon),
            expand_hov,
            interactive,
            |c, r| {
                draw_icon_expand_diag(
                    c,
                    r.center_x(),
                    r.center_y(),
                    14.0,
                    if expand_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) },
                );
            },
        );
        if interactive {
            self.register_btn(expand_r, 14.0, open_tgt);
        }
        right_edge = expand_r.left - 8.0;

        if let Some(code) = otp {
            let copied = self.mail_otp_copied.as_ref().is_some_and(|(c, _)| c == code);
            let num_w = fonts.measure_width(code, &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Primary))).ceil();
            let chip_w = (num_w + 40.0).clamp(82.0, 118.0);
            let otp_r = Rect::from_xywh(right_edge - chip_w, body.top + 3.0, chip_w, 24.0);
            let tgt = ClickTarget::MailCopyOtp(code.to_string());
            let hov = self.hovered.as_ref() == Some(&tgt);
            draw_code_chip(canvas, fonts, otp_r, code, copied, hov);
            if interactive {
                self.register_btn(otp_r, 12.0, tgt);
            }
            right_edge = otp_r.left - 8.0;
        }

        if let Some((toast, _)) = &self.mail_copy_toast {
            let spec = design_ctx.text(TextScale::Label, TextInk::Accent(crate::design::roles::AccentRole::Green)).align(TextAlign::Center);
            let tw = (fonts.measure_width(toast, &spec).ceil() + 16.0).min(110.0);
            let tr = Rect::from_xywh(right_edge - tw, body.top + 3.0, tw, 24.0);
            draw_surface(canvas, tr, 12.0, colors::with_alpha(theme::accent(AccentRole::Green), 0.14), 0.0);
            fonts.draw_text_centered_y(canvas, toast, tr.left, tr.center_y(), tr.width(), &spec);
            right_edge = tr.left - 8.0;
        } else if self.mail_body_view.has_selection() {
            let sel_r = Rect::from_xywh(right_edge - 66.0, body.top + 3.0, 66.0, 24.0);
            let sel_hov = self.hovered == Some(ClickTarget::MailCopySelected);
            let style = ButtonStyle::themed(ButtonRole::Accent(AccentRole::Blue));
            self.liquid.button_with(
                canvas,
                ClickTarget::MailCopySelected,
                sel_r,
                12.0,
                style,
                sel_hov,
                interactive,
                |c, r| {
                    fonts.draw_text_centered_y(
                        c,
                        "复制选中",
                        r.left,
                        r.center_y(),
                        r.width(),
                        &design_ctx.text(TextScale::Label, style.label_ink()).align(TextAlign::Center),
                    );
                },
            );
            if interactive {
                self.register_btn(sel_r, 12.0, ClickTarget::MailCopySelected);
            }
            right_edge = sel_r.left - 8.0;
        }

        // 发件人面包屑
        let crumb_x = back_r.right + 10.0;
        let crumb_w = (right_edge - crumb_x).max(40.0);
        fonts.draw_text_centered_y(
            canvas,
            from,
            crumb_x,
            back_r.center_y(),
            crumb_w,
            &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Secondary)),
        );

        let mut sep = Paint::default();
        sep.set_color(theme::divider());
        canvas.draw_line((body.left, body.top + hdr_h + 6.0), (body.right, body.top + hdr_h + 6.0), &sep);

        let mut y = body.top + hdr_h + 15.0;
        let subj_spec = design_ctx.text(TextScale::Title, TextInk::Role(TextRole::Primary)).max_lines(2);
        y += fonts.draw_text(canvas, if subject.is_empty() { "无主题" } else { subject },
            body.left + 4.0, y, body.width() - 8.0, &subj_spec) + 6.0;

        // 发件人地址（可点击复制） + 日期 + 附件数
        let addr_display = if !from_addr.is_empty() { from_addr } else { from };
        let addr_tgt = ClickTarget::MailCopyAddr(addr_display.to_owned());
        let addr_hov = self.hovered.as_ref() == Some(&addr_tgt);
        let addr_spec = design_ctx.text(TextScale::Caption, TextInk::Color(if addr_hov { theme::accent(AccentRole::Blue) } else { theme::text(TextRole::Secondary) }));
        let addr_w = fonts.measure_width(addr_display, &addr_spec).ceil().min(body.width() * 0.56);
        let addr_r = Rect::from_xywh(body.left + 4.0, y - 2.0, addr_w + 6.0, 19.0);
        if addr_hov {
            theme::draw_surface(canvas, addr_r, 6.0, SurfaceRole::NestedCard);
        }
        fonts.draw_text_centered_y(canvas, addr_display, body.left + 4.0, addr_r.center_y(), addr_w + 2.0, &addr_spec);
        if interactive && !addr_display.is_empty() {
            self.register_btn(addr_r, 6.0, addr_tgt);
        }

        let mut tail = format!("  ·  {date}");
        if attachments_count > 0 {
            tail.push_str(&format!("  ·  {attachments_count} 个附件"));
        }
        let tail_x = addr_r.right + 2.0;
        fonts.draw_text_centered_y(
            canvas,
            &tail,
            tail_x,
            addr_r.center_y(),
            (body.right - 4.0 - tail_x).max(20.0),
            &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Tertiary)),
        );
        y = addr_r.bottom + 9.0;

        canvas.draw_line((body.left + 4.0, y), (body.right - 4.0, y), &sep);
        y += 10.0;

        // 正文区：使用纯原生 Skia 富文本排版（支持 HTML 语义结构、可点击链接/按钮、表格卡、折叠引用与跨段拖选 Ctrl+C）
        let vp = Rect::new(body.left + 4.0, y, body.right - 4.0, body.bottom);
        let key = format!("ov:{account_id}:{uid}:{}:{}", html.len(), content.len());
        let html_opt = (!html.is_empty()).then_some(html);
        self.mail_body_view.sync(fonts, &key, html_opt, content, Some(inline_images), vp.width() - 8.0, 12.5);
        let max_s = (self.mail_body_view.height() - vp.height()).max(0.0);
        self.mail_body_scroll = self.mail_body_scroll.clamp(0.0, max_s);
        let content_h = self.mail_body_view.paint(
            canvas,
            fonts,
            skia_safe::Point::new(vp.left, vp.top),
            vp,
            self.mail_body_scroll,
        );
        self.scrollbars.draw(canvas, ScrollArea::MailBody, vp, content_h, self.mail_body_scroll, interactive);
    }

    fn draw_clear_button(&mut self, canvas: &Canvas, rect: Rect, target: ClickTarget, enabled: bool, interactive: bool) {
        let hovered = enabled && self.hovered.as_ref() == Some(&target);
        let ink = if enabled { theme::text(TextRole::Secondary) } else { theme::text(TextRole::Tertiary) };
        self.liquid.button_with(canvas, target.clone(), rect, 16.0, ButtonStyle::themed(ButtonRole::Icon),
            hovered, enabled && interactive, |c, r| {
                self.clear_hold.paint_circle(&target, c, r, self.reduced_motion, false, |c| {
                    draw_icon_trash(c, r.center_x(), r.center_y(), 14.5, ink);
                });
            });
        if interactive {
            self.register_btn(rect, 16.0, if enabled { target } else { ClickTarget::PassiveToolbarControl });
        }
    }

    fn render_tab_shelf(
        &mut self,
        canvas: &Canvas,
        toolbar: Rect,
        body: Rect,
        shelf: &FileShelfStore,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let chosen = shelf.selected_count();
        let count = if chosen > 0 { format!("已选 {chosen} / {}", shelf.entries.len()) }
            else { format!("{} 项", shelf.entries.len()) };

        let clear = Rect::from_xywh(toolbar.right - 32.0, toolbar.center_y() - 16.0, 32.0, 32.0);
        self.draw_clear_button(canvas, clear, ClickTarget::ShelfClear, !shelf.entries.is_empty(), interactive);
        let mut right = clear.left - 3.0;
        let mut button = |view: &mut Self, width, label: &str, target: ClickTarget| {
            let rect = Rect::from_xywh(right - width, toolbar.top, width, toolbar.height());
            right = rect.left - 3.0;
            let hovered = view.hovered.as_ref() == Some(&target);
            let style = ButtonStyle::themed(if label.is_empty() { ButtonRole::Icon } else { ButtonRole::Glass });
            let radius = rect.width().min(rect.height()) * 0.5;
            view.liquid.button_with(canvas, target.clone(), rect, radius, style, hovered, interactive, |c, r| {
                match &target {
                    ClickTarget::ShelfRefresh => draw_icon_refresh(c, r.center_x(), r.center_y(), 15.0, theme::text(TextRole::Primary)),
                    ClickTarget::ShelfCopySelectedPaths => draw_shelf_copy_path(c, r.center_x(), r.center_y()),
                    _ => {
                        fonts.draw_text_centered_y(c, label, r.left, r.center_y(), r.width(),
                            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
                    }
                }
            });
            if interactive { view.register_btn(rect, radius, target); }
        };
        button(self, 32.0, "", ClickTarget::ShelfRefresh);
        if chosen > 0 { button(self, 32.0, "", ClickTarget::ShelfCopySelectedPaths); }
        if shelf.entries.iter().any(|entry| entry.available) {
            button(self, 64.0, if chosen > 0 { "复制选中" } else { "复制全部" }, ClickTarget::ShelfCopySelected);
        }
        button(self, 55.0, "+ 添加", ClickTarget::ShelfAddFiles);

        let show_status = !shelf.status_msg.is_empty();
        let status_label = if show_status { shelf.status_msg.as_str() } else { count.as_str() };
        let status_w = if chosen > 0 {
            (right - toolbar.left - 28.0).max(55.0)
        } else {
            (right - toolbar.left - 6.0).max(78.0)
        };
        let status_role = if show_status { TextInk::Accent(AccentRole::Blue) } else { TextInk::Role(TextRole::Secondary) };
        fonts.draw_text_centered_y(canvas, status_label, toolbar.left, toolbar.center_y(), status_w,
            &design_ctx.text(TextScale::Caption, status_role));
        if chosen > 0 {
            let cancel_x = (toolbar.left + fonts.measure_width(status_label, &design_ctx.text(TextScale::Caption, status_role)).min(status_w) + 4.0)
                .min(right - 26.0);
            let cancel = Rect::from_xywh(cancel_x, toolbar.center_y() - 12.0, 24.0, 24.0);
            let target = ClickTarget::ShelfClearSelection;
            self.liquid.button_with(canvas, target.clone(), cancel, 12.0, ButtonStyle::themed(ButtonRole::Icon),
                self.hovered.as_ref() == Some(&target), interactive, |c, r| {
                    draw_icon_close(c, r.center_x(), r.center_y(), 9.0, theme::text(TextRole::Secondary));
                });
            if interactive { self.register_btn(cancel.with_outset((2.0, 2.0)), 14.0, target); }
        }

        if shelf.entries.is_empty() {
            let cy = body.center_y();
            draw_icon_folder_outline(canvas, body.center_x(), cy - 23.0, 25.0, theme::text(TextRole::Secondary));
            fonts.draw_text_centered_y(canvas, "拖入文件，随取随用", body.left, cy + 5.0, body.width(),
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)).align(TextAlign::Center));
            fonts.draw_text_centered_y(canvas, "也可以点击添加", body.left, cy + 26.0, body.width(),
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
            return;
        }

        let clip = Rect::new(body.left - 10.0, body.top, body.right + 10.0, body.bottom + 6.0);
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
        let row_h = 52.0;
        let max_scroll = (shelf.entries.len() as f32 * row_h - body.height()).max(0.0);
        self.shelf_scroll = self.shelf_scroll.clamp(0.0, max_scroll);
        let hover = match self.row_hover_target() {
            Some(ClickTarget::ShelfRow(i) | ClickTarget::ShelfToggle(i) | ClickTarget::ShelfCopyPath(i)
                | ClickTarget::ShelfReveal(i) | ClickTarget::ShelfCopyOne(i) | ClickTarget::ShelfRemove(i)) => Some(*i),
            _ => None,
        };
        for (i, entry) in shelf.entries.iter().enumerate() {
            let y = body.top + i as f32 * row_h - self.shelf_scroll;
            let row = Rect::from_xywh(body.left, y, body.width(), row_h - 4.0);
            let mut row_hit = row;
            if !row_hit.intersect(body) { continue; }
            let hovered = hover == Some(i);
            let recent = !entry.selected && shelf.is_recent(entry);
            let radius = 12.0;
            if entry.selected || hovered {
                let role = if entry.selected { SurfaceRole::SelectedCard } else { SurfaceRole::HoverSurface };
                theme::draw_surface(canvas, row, radius, role);
            }
            if interactive {
                self.register_context_row_in(row, radius, ClickTarget::ShelfContext(entry.path.clone()), body);
                self.register_btn_in(row, radius, ClickTarget::ShelfRow(i), body);
            }

            if entry.available {
                let check = Rect::from_xywh(row.left + 2.0, row.center_y() - 14.0, 28.0, 28.0);
                self.draw_todo_checkbox(canvas, check, body, ClickTarget::ShelfToggle(i),
                    crate::todo::TodoPriority::Normal, if entry.selected { 1.0 } else { 0.0 }, interactive);
            }
            let icon = Rect::from_xywh(row.left + 35.0, row.center_y() - 17.0, 34.0, 34.0);
            if let Some(image) = shelf.icon(entry) {
                canvas.draw_image_rect_with_sampling_options(image, None, icon.with_inset((4.0, 4.0)),
                    SamplingOptions::from(CubicResampler::mitchell()), &Paint::default());
            } else {
                draw_shelf_fallback(canvas, entry, icon.center_x(), icon.center_y());
            }

            let x = icon.right + 9.0;
            if notifications::group_separator_visible(i, hover) && !entry.selected && !shelf.entries[i - 1].selected {
                notifications::hairline(canvas, row, x - row.left, theme::divider());
            }
            let mut content_right = row.right - 10.0;
            if hovered || entry.selected {
                let mut right = row.right - 6.0;
                let mut action = |view: &mut Self, width, label: &str, target: ClickTarget| {
                    let rect = Rect::from_xywh(right - width, row.center_y() - 14.0, width, 28.0);
                    right = rect.left - 4.0;
                    let remove = matches!(target, ClickTarget::ShelfRemove(_));
                    let style = ButtonStyle::themed(if remove { ButtonRole::Icon } else { ButtonRole::Glass });
                    let ink = style.foreground;
                    let hover = view.hovered.as_ref() == Some(&target);
                    view.liquid.button_with(canvas, target.clone(), rect, 14.0, style, hover, interactive, |c, r| {
                        if remove {
                            draw_icon_close(c, r.center_x(), r.center_y(), 9.0, theme::accent(AccentRole::Red));
                        } else {
                            fonts.draw_text_centered_y(c, label, r.left, r.center_y(), r.width(),
                                &design_ctx.text(TextScale::Caption, TextInk::Color(ink)).align(TextAlign::Center));
                        }
                    });
                    view.register_visible_row(rect, body, 14.0, target, interactive);
                };
                action(self, 28.0, "", ClickTarget::ShelfRemove(i));
                if entry.available {
                    let group = entry.selected && chosen > 1;
                    action(self, if group { 64.0 } else { 44.0 }, if group { "复制选中" } else { "复制" }, ClickTarget::ShelfCopyOne(i));
                    action(self, 44.0, "定位", ClickTarget::ShelfReveal(i));
                    action(self, 64.0, if group { "选中路径" } else { "复制路径" }, ClickTarget::ShelfCopyPath(i));
                }
                content_right = right - 5.0;
            }
            let mut text_right = content_right;
            if recent {
                let label = design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary));
                let label_width = fonts.measure_width("刚加入", &label).ceil() + 2.0;
                let label_x = content_right - label_width;
                let mut dot = Paint::default();
                dot.set_anti_alias(true).set_color(theme::accent(AccentRole::Blue));
                canvas.draw_circle((label_x - 8.0, row.center_y()), 3.0, &dot);
                fonts.draw_text_centered_y(canvas, "刚加入", label_x, row.center_y(), label_width, &label);
                text_right = label_x - 20.0;
            }
            let name_w = (text_right - x).max(1.0);
            let name_role = if entry.available { TextRole::Primary } else { TextRole::Secondary };
            fonts.draw_text(canvas, &entry.name, x, row.top + 7.0, name_w,
                &design_ctx.text(TextScale::Body, TextInk::Role(name_role)).emphasized(entry.selected));
            let detail = if !entry.available { "原文件已移动或无法访问".into() }
                else if entry.is_dir || entry.ext.is_empty() { FileShelfStore::format_size(entry.size, entry.is_dir) }
                else { format!("{}  {}", entry.ext, FileShelfStore::format_size(entry.size, false)) };
            fonts.draw_text(canvas, &detail, x, row.top + 25.0, name_w,
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));

        }
        drop(_optics);
        canvas.restore();
        self.scrollbars.draw(canvas, ScrollArea::Shelf, body, max_scroll + body.height(), self.shelf_scroll, interactive);
    }

    fn render_tab_clipboard(
        &mut self,
        canvas: &Canvas,
        toolbar: Rect,
        body: Rect,
        clipboard: &ClipboardStore,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        // 顶部同排（方案 A1）：
        // - 常态左侧单行状态/反馈，右侧 3 枚液态圆钮（搜索 / 暂停 / 清空）；
        // - 点击搜索后向左平滑延展为晶透搜索胶囊，结果数/操作反馈内嵌胶囊右侧，列表零跳动；
        // - 点击清空后向左展开 Slide to Confirm 滑动确认轨。
        let btn_y = toolbar.center_y() - 16.0;
        let clr_btn = Rect::from_xywh(toolbar.right - 32.0, btn_y, 32.0, 32.0);
        let rec_btn = Rect::from_xywh(clr_btn.left - 36.0, btn_y, 32.0, 32.0);
        let search_collapsed = Rect::from_xywh(rec_btn.left - 36.0, btn_y, 32.0, 32.0);
        let search_expanded = Rect::from_xywh(
            toolbar.left,
            btn_y,
            (rec_btn.left - 6.0 - toolbar.left).max(120.0),
            32.0,
        );
        let s_open = self.clip_search_open.x.clamp(0.0, 1.04);
        let c_open = self.clip_clear_slide.open_progress();
        let filtered = clipboard.filtered_indices(&self.clip_query);

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum ClipStatusTone {
            Neutral,
            Success,
            Warning,
        }
        let (status, status_tone) = if !clipboard.status_msg.is_empty() {
            let tone = if clipboard.status_msg.contains("暂停") {
                ClipStatusTone::Warning
            } else if clipboard.status_msg.contains("复制")
                || clipboard.status_msg.contains("粘贴")
                || clipboard.status_msg.contains("继续")
            {
                ClipStatusTone::Success
            } else {
                ClipStatusTone::Neutral
            };
            (clipboard.status_msg.clone(), tone)
        } else if !clipboard.enabled {
            (format!("{} 条 · 已暂停", filtered.len()), ClipStatusTone::Warning)
        } else {
            (format!("{} 条记录", filtered.len()), ClipStatusTone::Neutral)
        };
        let secondary_ink = theme::text(TextRole::Secondary);
        let status_color = match status_tone {
            ClipStatusTone::Success => theme::accent(AccentRole::Green),
            ClipStatusTone::Warning => theme::accent(AccentRole::Orange),
            ClipStatusTone::Neutral => secondary_ink,
        };
        let draw_toolbar_status = |canvas: &Canvas, max_w: f32, alpha: f32| {
            if alpha <= 0.02 || max_w < 24.0 {
                return;
            }
            let x0 = toolbar.left + 4.0;
            let cy = toolbar.center_y();
            let col = colors::with_alpha(status_color, (status_color.a() as f32 / 255.0) * alpha);
            let text_x = match status_tone {
                ClipStatusTone::Success => {
                    draw_icon_check(canvas, x0 + 6.0, cy, 12.0, col);
                    x0 + 16.0
                }
                ClipStatusTone::Warning => {
                    let mut dot = Paint::default();
                    dot.set_anti_alias(true)
                        .set_color(crate::graphics::surface::ink(col));
                    canvas.draw_circle((x0 + 4.0, cy), 3.0, &dot);
                    x0 + 12.0
                }
                ClipStatusTone::Neutral => x0,
            };
            let avail_w = (max_w - (text_x - x0)).max(20.0);
            let emphasized = status_tone != ClipStatusTone::Neutral;
            fonts.draw_text_centered_y(
                canvas,
                &status,
                text_x,
                cy,
                avail_w,
                &design_ctx.text(TextScale::Caption, TextInk::Color(col)).emphasized(emphasized),
            );
        };

        // 1. 滑动清空确认轨展开态（覆盖右侧按钮区，向左液态舒展至 224×40）
        if self.clip_clear_slide.visible() {
            let left_fade = 1.0 - liquid_smooth(0.15, 0.55, c_open);
            draw_toolbar_status(canvas, (toolbar.width() - 230.0).max(40.0), left_fade);
            let rail_w = 224.0_f32.min(toolbar.width());
            let rail_height = 40.0;
            self.clip_clear_slide.paint(
                canvas,
                fonts,
                toolbar.right,
                toolbar.center_y() - rail_height * 0.5,
                rail_w,
                rail_height,
                self.reduced_motion,
                "右滑清空全部",
            );
            if interactive {
                let rail = self.clip_clear_slide.rail_rect();
                self.register_btn(rail, rail.height() * 0.5, ClickTarget::PassiveToolbarControl);
            }
        } else {
            // 常态左侧唯一状态/提示位（搜索栏展开时淡出，绝不与列表区重复显示）
            let status_fade = 1.0 - liquid_smooth(0.04, 0.36, s_open);
            draw_toolbar_status(
                canvas,
                (search_collapsed.left - toolbar.left - 8.0).max(40.0),
                status_fade,
            );

            // 搜索控件：收起为 32×32 液态放大镜圆钮；点击后液态拉伸为通透玻璃搜索胶囊
            let search_left = liquid_mix(search_collapsed.left, search_expanded.left, s_open);
            let search_r = Rect::from_ltrb(
                search_left,
                btn_y,
                search_collapsed.right,
                btn_y + 32.0,
            );
            self.clip_search_rect = search_r;

            if s_open <= 0.03 {
                let s_hov = self.hovered == Some(ClickTarget::ClipSearchBox);
                self.liquid.button_with(
                    canvas,
                    ClickTarget::ClipSearchBox,
                    search_collapsed,
                    16.0,
                    ButtonStyle::ghost(),
                    s_hov,
                    interactive,
                    |c, r| {
                        draw_icon_search(
                            c,
                            r.center_x(),
                            r.center_y(),
                            14.0,
                            if s_hov { theme::text(TextRole::Primary) } else { secondary_ink },
                        );
                    },
                );
                if interactive {
                    self.register_btn(search_collapsed, 16.0, ClickTarget::ClipSearchBox);
                }
            } else {
                // 晶透液态搜索胶囊（展开期平滑拉伸 + 聚焦柔蓝高光边 + 内嵌结果数/短反馈）
                theme::draw_surface(canvas, search_r, 16.0, SurfaceRole::ControlWell);
                let mut border = Paint::default();
                border.set_anti_alias(true);
                border.set_style(skia_safe::paint::Style::Stroke);
                border.set_stroke_width(1.1);
                border.set_color(if self.clip_search_focused {
                    colors::with_alpha(theme::accent(AccentRole::Blue), 0.72 * s_open.min(1.0))
                } else {
                    crate::graphics::surface::separator(36)
                });
                let search_path = crate::graphics::shape::outline(search_r, 16.0);
                canvas.draw_path(&search_path, &border);

                canvas.save();
                canvas.clip_path(&search_path, ClipOp::Intersect, true);
                draw_icon_search(
                    canvas,
                    search_r.left + 15.5,
                    search_r.center_y(),
                    13.5,
                    if self.clip_search_focused { theme::accent(AccentRole::Blue) } else { theme::text(TextRole::Secondary) },
                );

                // 搜索态胶囊内右侧紧凑状态/计数，替代额外状态行，彻底避免列表上下跳动。
                let close_alpha = liquid_smooth(0.55, 0.94, s_open);
                let search_badge = if !clipboard.status_msg.is_empty() {
                    let short = if clipboard.status_msg.contains("复制") {
                        "已复制".to_string()
                    } else if clipboard.status_msg.contains("粘贴") {
                        "已粘贴".to_string()
                    } else if clipboard.status_msg.contains("删除") {
                        "已删除".to_string()
                    } else if clipboard.status_msg.contains("暂停") {
                        "已暂停".to_string()
                    } else if clipboard.status_msg.contains("继续") {
                        "已继续".to_string()
                    } else {
                        clipboard.status_msg.clone()
                    };
                    Some((short, status_color))
                } else if !self.clip_query.is_empty() {
                    Some((format!("{} 条", filtered.len()), theme::text(TextRole::Tertiary)))
                } else {
                    None
                };
                let badge_reserve = if close_alpha > 0.05 {
                    if let Some((ref badge_text, badge_col)) = search_badge {
                        let badge_spec = design_ctx.text(TextScale::Label, TextInk::Color(colors::with_alpha(badge_col, close_alpha)));
                        let bw = fonts.measure_width(badge_text, &badge_spec).min(68.0);
                        let bx = search_r.right - 29.0 - bw;
                        if bx > search_r.left + 72.0 {
                            fonts.draw_text_centered_y(
                                canvas,
                                badge_text,
                                bx,
                                search_r.center_y(),
                                bw + 2.0,
                                &badge_spec,
                            );
                            bw + 10.0
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };

                let content_alpha = liquid_smooth(0.28, 0.80, s_open);
                if content_alpha > 0.02 {
                    let display_q = if self.clip_query.is_empty() && self.clip_ime_composing.is_empty() {
                        "搜索文本或文件名".to_string()
                    } else if self.clip_ime_composing.is_empty() {
                        self.clip_query.clone()
                    } else {
                        format!("{}[{}]", self.clip_query, self.clip_ime_composing)
                    };
                    let is_placeholder = self.clip_query.is_empty() && self.clip_ime_composing.is_empty();
                    let text_col = colors::with_alpha(
                        if is_placeholder { theme::text(TextRole::Tertiary) } else { theme::text(TextRole::Primary) },
                        content_alpha,
                    );
                    let query_max_w = (search_r.width() - 56.0 - badge_reserve).max(16.0);
                    fonts.draw_text_centered_y(
                        canvas,
                        &display_q,
                        search_r.left + 29.0,
                        search_r.center_y(),
                        query_max_w,
                        &design_ctx.text(TextScale::Body, TextInk::Color(text_col)),
                    );
                    if self.clip_search_focused && self.caret_blink.visible() {
                        let tw = if is_placeholder {
                            0.0
                        } else {
                            fonts.measure_width(&display_q, &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary)))
                        };
                        let cx = (search_r.left + 30.0 + tw).min(search_r.right - 28.0 - badge_reserve);
                        text_field::draw_caret(canvas, cx, search_r.center_y(), 15.0, content_alpha);
                    }
                }
                canvas.restore();

                if interactive {
                    self.register_btn(search_r, 16.0, ClickTarget::ClipSearchBox);
                }

                // 右侧清空/收起微型液态圆滴 ×（有词时先清词，空词时收起搜索栏）
                if close_alpha > 0.05 {
                    let xr = Rect::from_xywh(search_r.right - 25.0, search_r.center_y() - 10.5, 21.0, 21.0);
                    let x_hov = self.hovered == Some(ClickTarget::ClipClearQuery);
                    self.liquid.button_with(
                        canvas,
                        ClickTarget::ClipClearQuery,
                        xr,
                        10.5,
                        ButtonStyle::ghost(),
                        x_hov,
                        interactive,
                        |c, r| {
                            draw_icon_close(
                                c,
                                r.center_x(),
                                r.center_y(),
                                8.5,
                                colors::with_alpha(
                                    if x_hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) },
                                    close_alpha,
                                ),
                            );
                        },
                    );
                    if interactive {
                        self.register_btn(xr, 10.5, ClickTarget::ClipClearQuery);
                    }
                }
            }

            // 暂停/恢复记录圆钮
            let rec_hov = self.hovered == Some(ClickTarget::ClipToggleRecord);
            self.liquid.button_with(
                canvas,
                ClickTarget::ClipToggleRecord,
                rec_btn,
                16.0,
                ButtonStyle::ghost(),
                rec_hov,
                interactive,
                |c, r| {
                    if clipboard.enabled {
                        draw_icon_pause(
                            c,
                            r.center_x(),
                            r.center_y(),
                            12.0,
                            if rec_hov { theme::text(TextRole::Primary) } else { secondary_ink },
                        );
                    } else {
                        draw_icon_play(c, r.center_x(), r.center_y(), 12.0, theme::accent(AccentRole::Orange));
                    }
                },
            );
            if interactive {
                self.register_btn(rec_btn, 16.0, ClickTarget::ClipToggleRecord);
            }

            // 清空记录圆钮，点击后展开 Slide to Confirm。
            let clear_enabled = !clipboard.items.is_empty();
            let clr_hov = clear_enabled && self.hovered == Some(ClickTarget::ClipClearAll);
            self.liquid.button_with(
                canvas,
                ClickTarget::ClipClearAll,
                clr_btn,
                16.0,
                ButtonStyle::ghost(),
                clr_hov,
                interactive && clear_enabled,
                |c, r| {
                    let col = if clr_hov {
                        theme::accent(AccentRole::Red)
                    } else if clear_enabled {
                        secondary_ink
                    } else {
                        theme::opacity(theme::text(TextRole::Secondary), 0.34)
                    };
                    draw_icon_trash(c, r.center_x(), r.center_y(), 14.5, col);
                },
            );
            if interactive {
                let target = if clear_enabled { ClickTarget::ClipClearAll } else { ClickTarget::PassiveToolbarControl };
                self.register_btn(clr_btn, 16.0, target);
            }
        }

        // 列表区固定从 body.top 开始，任何提示出现或消失都不会引起列表上下跳动。
        let list_rect = body;
        if filtered.is_empty() {
            self.clip_scroll = 0.0;
            self.clip_scroll_max = 0.0;
            self.clip_select_view.clear();
            let cy = list_rect.center_y();
            if !self.clip_query.is_empty() {
                draw_icon_search(canvas, list_rect.center_x(), cy - 22.0, 22.0, secondary_ink);
                fonts.draw_text_centered_y(
                    canvas,
                    "没有匹配的记录",
                    list_rect.left,
                    cy + 6.0,
                    list_rect.width(),
                    &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)).align(TextAlign::Center),
                );
                fonts.draw_text_centered_y(
                    canvas,
                    "换个关键词试试，或点击 × 清除筛选",
                    list_rect.left,
                    cy + 27.0,
                    list_rect.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(secondary_ink)).align(TextAlign::Center),
                );
            } else {
                self.assets.icons.draw_workspace_tab(canvas, 2, list_rect.center_x(), cy - 22.0, secondary_ink);
                fonts.draw_text_centered_y(
                    canvas,
                    "剪贴板还是空的",
                    list_rect.left,
                    cy + 6.0,
                    list_rect.width(),
                    &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)).align(TextAlign::Center),
                );
                fonts.draw_text_centered_y(
                    canvas,
                    "复制的文本、图片与文件会自动收录在这里",
                    list_rect.left,
                    cy + 27.0,
                    list_rect.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(secondary_ink)).align(TextAlign::Center),
                );
            }
            return;
        }

        if self.clip_selected_idx >= filtered.len() {
            self.clip_selected_idx = filtered.len().saturating_sub(1);
        }

        // 若有展开条目，先同步 SelectableText 以获取精确高度与实时选区状态。
        let expand_text_w = (list_rect.width() - 68.0).max(120.0);
        let expand_spec = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Primary));
        let expanded_visible = self
            .clip_expanded_id
            .as_deref()
            .and_then(|eid| filtered.iter().copied().find(|&idx| clipboard.items[idx].id == eid));
        let mut expanded_vp_h = 0.0_f32;
        if let Some(exp_idx) = expanded_visible {
            let exp_item = &clipboard.items[exp_idx];
            let body_text = clip_expanded_body(exp_item);
            self.clip_select_view
                .sync(fonts, &exp_item.id, &body_text, expand_text_w, &expand_spec);
            let full_h = self.clip_select_view.height();
            expanded_vp_h = full_h.clamp(22.0, 112.0);
            self.clip_expand_scroll_max = (full_h - expanded_vp_h).max(0.0);
            self.clip_expand_scroll = self.clip_expand_scroll.clamp(0.0, self.clip_expand_scroll_max);
        } else if self.clip_select_view.has_selection() {
            self.clip_select_view.clear();
            self.clip_expand_scroll = 0.0;
            self.clip_expand_scroll_max = 0.0;
        }

        const COLLAPSED_H: f32 = 56.0;
        let mut row_heights = Vec::with_capacity(filtered.len());
        let mut total_h = 0.0_f32;
        let mut sel_span = (0.0_f32, 0.0_f32);
        for (row_idx, &item_idx) in filtered.iter().enumerate() {
            let item = &clipboard.items[item_idx];
            let expanded = self.clip_expanded_id.as_deref() == Some(item.id.as_str());
            let h = if expanded {
                44.0 + expanded_vp_h + 26.0
            } else {
                COLLAPSED_H
            };
            if row_idx == self.clip_selected_idx {
                sel_span = (total_h, total_h + h);
            }
            row_heights.push(h);
            total_h += h;
        }

        let max_scroll = (total_h - list_rect.height()).max(0.0);
        self.clip_scroll_max = max_scroll;
        if self.clip_scroll_to_selected {
            self.clip_scroll_to_selected = false;
            if sel_span.0 < self.clip_scroll {
                self.clip_scroll = sel_span.0;
            } else if sel_span.1 > self.clip_scroll + list_rect.height() {
                self.clip_scroll = sel_span.1 - list_rect.height();
            }
        }
        self.clip_scroll = self.clip_scroll.clamp(0.0, max_scroll);

        let hover_wash = theme::surface_style(SurfaceRole::HoverSurface).fill;
        let expand_wash = theme::surface_style(SurfaceRole::NestedCard).fill;
        let press_wash = theme::surface_style(SurfaceRole::ActivePill).fill;
        let hairline_col = theme::separator(22);
        let muted_hint_ink = theme::text(TextRole::Muted);

        // 无框平铺流列表：去掉逐行外框，仅靠极细内缩发丝线分隔；左右预留 6px 供液态按钮果冻溢出。
        let clip = Rect::new(list_rect.left - 6.0, list_rect.top, list_rect.right + 6.0, list_rect.bottom);
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
        let mut cursor_y = list_rect.top - self.clip_scroll;
        let mut prev_highlighted = false;
        let mut prev_is_image = false;
        for (row_idx, &item_idx) in filtered.iter().enumerate() {
            let item = &clipboard.items[item_idx];
            let row_h = row_heights[row_idx];
            let row = Rect::from_xywh(list_rect.left, cursor_y, list_rect.width(), row_h);
            cursor_y += row_h;

            let expanded = self.clip_expanded_id.as_deref() == Some(item.id.as_str());
            let row_hov = matches!(
                self.row_hover_target(),
                Some(ClickTarget::ClipRowCopy(id))
                    | Some(ClickTarget::ClipRowCopyBtn(id))
                    | Some(ClickTarget::ClipRowPaste(id))
                    | Some(ClickTarget::ClipRowExpand(id))
                    | Some(ClickTarget::ClipRowDelete(id))
                    | Some(ClickTarget::ClipRowImage(id))
                    if id == &item.id
            );
            let kbd_sel = self.clip_kbd_active && row_idx == self.clip_selected_idx;
            let copied_alpha = self
                .clip_copied_feedback
                .as_ref()
                .filter(|(fid, _)| fid == &item.id)
                .map_or(0.0, |(_, ttl)| (*ttl / 0.35).clamp(0.0, 1.0));
            let copied_active = copied_alpha > 0.01;
            let highlighted = row_hov || expanded || copied_active || kbd_sel;
            let is_image = item.kind == "image";

            let mut row_hit = row;
            if !row_hit.intersect(list_rect) {
                prev_highlighted = highlighted;
                prev_is_image = is_image;
                continue;
            }

            // 极细内缩发丝线：对齐文本起始列，悬停/展开/复制/图片相邻时自动隐去，杜绝杂乱线条。
            if row_idx > 0 && !highlighted && !prev_highlighted && !prev_is_image {
                let mut line = Paint::default();
                line.set_anti_alias(false);
                line.set_color(hairline_col);
                let line_left = row.left + if is_image { 64.0 } else { 44.0 };
                canvas.draw_line((line_left, row.top), (row.right - 12.0, row.top), &line);
            }
            prev_highlighted = highlighted;
            prev_is_image = is_image;

            let title_spec = design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Primary));
            let collapsed_title = clip_collapsed_title(item);
            let expandable = !is_image
                && ((item.kind == "files" && item.files.len() > 1)
                    || item.text.contains('\n')
                    || fonts.measure_width(&collapsed_title, &title_spec) > (list_rect.width() - 120.0));
            let row_pressed = self.pressed.as_ref() == Some(&ClickTarget::ClipRowCopy(item.id.clone()));
            let has_sel = expanded && self.clip_select_view.has_selection();
            let sel_chars = if has_sel {
                self.clip_select_view
                    .selected_text()
                    .map_or(0, |s| s.trim().chars().count())
            } else {
                0
            };
            let show_actions = row_hov || kbd_sel || expanded;

            let wash_rect = row.with_inset((0.0, 1.5));
            let radius = 13.0;
            // 仅收起态注册整行点击复制；展开态保留正文区域给鼠标拖选，复制操作由顶部液态按钮承担。
            if interactive {
                if expanded {
                    self.register_context_row_in(wash_rect, radius, ClickTarget::ClipRowCopy(item.id.clone()), list_rect);
                } else {
                    self.register_btn_in(wash_rect, radius, ClickTarget::ClipRowCopy(item.id.clone()), list_rect);
                }
            }

            // 仅交互/激活行浮现柔和底色（无静止外框，无多余边框）。
            let bg = if row_pressed {
                Some(press_wash)
            } else if copied_active {
                Some(colors::with_alpha(theme::accent(AccentRole::Green), 0.095 * copied_alpha))
            } else if expanded {
                Some(expand_wash)
            } else if row_hov || kbd_sel {
                Some(hover_wash)
            } else {
                None
            };
            if let Some(fill) = bg {
                draw_surface(canvas, wash_rect, radius, fill, 0.0);
            }
            if kbd_sel && !copied_active {
                let mut ring = Paint::default();
                ring.set_anti_alias(true)
                    .set_style(skia_safe::paint::Style::Stroke)
                    .set_stroke_width(1.0)
                    .set_color(colors::with_alpha(theme::accent(AccentRole::Blue), 0.55));
                canvas.draw_path(&outline(wash_rect.with_inset((0.5, 0.5)), 12.5), &ring);
            }

            // 右侧行内液态玻璃操作钮（完整复用 self.liquid 弹簧果冻与光学折射手感）。
            let header_cy = if expanded { row.top + 22.0 } else { row.center_y() };
            let mut actions_left = row.right - 8.0;
            if show_actions {
                // 1. 删除 ×
                let del_rect = Rect::from_xywh(actions_left - 28.0, header_cy - 14.0, 28.0, 28.0);
                actions_left = del_rect.left - 4.0;
                let del_target = ClickTarget::ClipRowDelete(item.id.clone());
                let del_hov = self.hovered.as_ref() == Some(&del_target);
                self.liquid.button_with(
                    canvas,
                    del_target.clone(),
                    del_rect,
                    14.0,
                    ButtonStyle::ghost(),
                    del_hov,
                    interactive,
                    |c, r| {
                        draw_icon_close(
                            c,
                            r.center_x(),
                            r.center_y(),
                            9.0,
                            if del_hov { theme::accent(AccentRole::Red) } else { secondary_ink },
                        );
                    },
                );
                if interactive {
                    self.register_btn_in(del_rect, 14.0, del_target, list_rect);
                }

                // 2. 粘贴（未选中文本时为蓝色液态主操作，选中文本时退让给「复制选中」）
                let paste_rect = Rect::from_xywh(actions_left - 46.0, header_cy - 14.0, 46.0, 28.0);
                actions_left = paste_rect.left - 5.0;
                let paste_target = ClickTarget::ClipRowPaste(item.id.clone());
                let paste_hov = self.hovered.as_ref() == Some(&paste_target);
                let paste_style = ButtonStyle::themed(if has_sel { ButtonRole::Glass } else { ButtonRole::Accent(AccentRole::Blue) });
                let paste_ink = paste_style.foreground;
                self.liquid.button_with(
                    canvas,
                    paste_target.clone(),
                    paste_rect,
                    14.0,
                    paste_style,
                    paste_hov,
                    interactive,
                    |c, r| {
                        fonts.draw_text_centered_y(
                            c,
                            "粘贴",
                            r.left,
                            r.center_y(),
                            r.width(),
                            &design_ctx.text(TextScale::Label, TextInk::Color(paste_ink)).align(TextAlign::Center),
                        );
                    },
                );
                if interactive {
                    self.register_btn_in(paste_rect, 14.0, paste_target, list_rect);
                }

                // 3. 复制 / 复制选中 / 已复制
                let (copy_lbl, copy_w, role, emphasized) = if copied_active {
                    ("已复制", 52.0, ButtonRole::Accent(AccentRole::Green), true)
                } else if has_sel {
                    ("复制选中", 66.0, ButtonRole::Accent(AccentRole::Blue), true)
                } else {
                    ("复制", 46.0, ButtonRole::Glass, false)
                };
                let copy_style = ButtonStyle::themed(role);
                let copy_ink = copy_style.foreground;
                let copy_rect = Rect::from_xywh(actions_left - copy_w, header_cy - 14.0, copy_w, 28.0);
                actions_left = copy_rect.left - 5.0;
                let copy_target = ClickTarget::ClipRowCopyBtn(item.id.clone());
                let copy_hov = self.hovered.as_ref() == Some(&copy_target);
                self.liquid.button_with(
                    canvas,
                    copy_target.clone(),
                    copy_rect,
                    14.0,
                    copy_style,
                    copy_hov,
                    interactive,
                    |c, r| {
                        fonts.draw_text_centered_y(
                            c,
                            copy_lbl,
                            r.left,
                            r.center_y(),
                            r.width(),
                            &design_ctx.text(TextScale::Caption, TextInk::Color(copy_ink)).emphasized(emphasized).align(TextAlign::Center),
                        );
                    },
                );
                if interactive {
                    self.register_btn_in(copy_rect, 14.0, copy_target, list_rect);
                }

                // 4. 全文 / 收起
                if expandable {
                    let exp_rect = Rect::from_xywh(actions_left - 40.0, header_cy - 14.0, 40.0, 28.0);
                    actions_left = exp_rect.left - 4.0;
                    let exp_target = ClickTarget::ClipRowExpand(item.id.clone());
                    let exp_hov = self.hovered.as_ref() == Some(&exp_target);
                    let exp_lbl = if expanded { "收起" } else { "全文" };
                    self.liquid.button_with(
                        canvas,
                        exp_target.clone(),
                        exp_rect,
                        14.0,
                        ButtonStyle::ghost(),
                        exp_hov,
                        interactive,
                        |c, r| {
                            fonts.draw_text_centered_y(
                                c,
                                exp_lbl,
                                r.left,
                                r.center_y(),
                                r.width(),
                                &design_ctx.text(TextScale::Caption, TextInk::Color(if exp_hov { theme::text(TextRole::Primary) } else { secondary_ink }))
                                .align(TextAlign::Center),
                            );
                        },
                    );
                    if interactive {
                        self.register_btn_in(exp_rect, 14.0, exp_target, list_rect);
                    }
                }
            } else if copied_active {
                let badge = Rect::from_xywh(row.right - 56.0, header_cy - 12.0, 48.0, 24.0);
                actions_left = badge.left - 6.0;
                let green = theme::accent(AccentRole::Green);
                let ink = crate::primitives::draw_status_pill(canvas, badge, green,
                    theme::opacity(green, 0.16), 0.0, copied_alpha);
                fonts.draw_text_centered_y(
                    canvas,
                    "已复制",
                    badge.left,
                    badge.center_y(),
                    badge.width(),
                    &design_ctx.text(TextScale::Label, TextInk::Color(ink))
                        .align(TextAlign::Center),
                );
            }

            // 左侧主视觉：图片显示 44×34 圆角缩略图（双击查看原图），文本/链接/文件显示无框极简矢量图标。
            let text_x = if is_image {
                let thumb = Rect::from_xywh(row.left + 10.0, header_cy - 17.0, 44.0, 34.0);
                let thumb_target = ClickTarget::ClipRowImage(item.id.clone());
                let thumb_hov = self.hovered.as_ref() == Some(&thumb_target);
                let thumb_pressed = self.pressed.as_ref() == Some(&thumb_target);
                let img = clipboard.image_for(item);
                draw_clip_image_thumb(canvas, thumb, img.as_ref(), thumb_hov, thumb_pressed, self.reduced_motion);
                if interactive {
                    self.register_btn_in(thumb, 8.0, thumb_target, list_rect);
                }
                thumb.right + 11.0
            } else {
                draw_clip_lead_glyph(canvas, row.left + 22.0, header_cy, item, copied_alpha, secondary_ink);
                row.left + 44.0
            };

            if expanded {
                // 展开态顶部元信息
                let meta_w = (actions_left - 8.0 - text_x).max(60.0);
                let meta = clip_item_meta(item, true);
                fonts.draw_text_centered_y(
                    canvas,
                    &meta,
                    text_x,
                    header_cy,
                    meta_w,
                    &design_ctx.text(TextScale::Caption, TextInk::Color(secondary_ink)),
                );

                // 展开态正文：无沉重嵌套黑框，仅用一条极轻左侧竖线引导 + 原生 SelectableText 可拖选局部复制。
                let body_top = row.top + 44.0;
                let body_vp = Rect::from_xywh(row.left + 56.0, body_top, expand_text_w, expanded_vp_h);
                let guide_x = row.left + 44.0;
                let mut guide = Paint::default();
                guide.set_anti_alias(true).set_color(if has_sel {
                    theme::accent(AccentRole::Blue)
                } else {
                    theme::separator(28)
                });
                canvas.draw_round_rect(
                    Rect::from_xywh(guide_x, body_top + 1.0, 2.0, (expanded_vp_h - 2.0).max(8.0)),
                    1.0,
                    1.0,
                    &guide,
                );
                let mut body_clip = body_vp;
                if !body_clip.intersect(list_rect) {
                    body_clip = Rect::new_empty();
                }
                self.clip_select_view.paint(
                    canvas,
                    fonts,
                    Point::new(body_vp.left, body_vp.top),
                    body_clip,
                    self.clip_expand_scroll,
                );

                let text_track = Rect::new(body_vp.left, body_vp.top, row.right - 3.0, body_vp.bottom);
                self.scrollbars.draw(canvas, ScrollArea::ClipBody, text_track, self.clip_select_view.height(),
                    self.clip_expand_scroll, interactive);

                let hint = if has_sel {
                    format!("已选中 {sel_chars} 字 · 点击「复制选中」或 Ctrl+C")
                } else {
                    "拖选正文可局部复制 · 双击选词".to_string()
                };
                fonts.draw_text(
                    canvas,
                    &hint,
                    body_vp.left,
                    body_vp.bottom + 6.0,
                    expand_text_w,
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if has_sel { theme::accent(AccentRole::Blue) } else { muted_hint_ink })),
                );
            } else {
                let text_right = if show_actions || copied_active {
                    actions_left - 8.0
                } else {
                    row.right - 12.0
                };
                let text_w = (text_right - text_x).max(80.0);
                fonts.draw_text(
                    canvas,
                    &collapsed_title,
                    text_x,
                    row.top + 9.0,
                    text_w,
                    &title_spec,
                );
                let meta = if is_image && row_hov {
                    format!("{} · 双击缩略图查看", clip_item_meta(item, false))
                } else {
                    clip_item_meta(item, false)
                };
                fonts.draw_text(
                    canvas,
                    &meta,
                    text_x,
                    row.top + 31.0,
                    text_w,
                    &design_ctx.text(TextScale::Caption, TextInk::Color(secondary_ink)),
                );
            }
        }
        drop(_optics);
        canvas.restore();

        let track = Rect::new(list_rect.left, list_rect.top, list_rect.right + 10.0, list_rect.bottom);
        self.scrollbars.draw(canvas, ScrollArea::Clipboard, track, total_h, self.clip_scroll, interactive);
    }

    /// 剪贴板图片双击后的岛内轻量 Quick Look 查看子视图。
    fn render_clip_image_preview(
        &mut self,
        canvas: &Canvas,
        detail: Rect,
        clipboard: &ClipboardStore,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let Some(id) = self.clip_image_preview.clone() else {
            return;
        };
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let secondary_ink = theme::text(TextRole::Secondary);
        let item = clipboard.items.iter().find(|it| it.id == id);

        // 顶部操作条：返回 ‹ + 图片信息 | 复制图片 + 系统查看
        let header_h = 34.0;
        let back_rect = Rect::from_xywh(detail.left, detail.top + 2.0, 30.0, 30.0);
        self.draw_back_icon_btn(canvas, back_rect, ClickTarget::ClipImageBack, interactive);

        let copied_active = self
            .clip_copied_feedback
            .as_ref()
            .is_some_and(|(fid, ttl)| fid == &id && *ttl > 0.01);

        let open_rect = Rect::from_xywh(detail.right - 72.0, detail.top + 3.0, 72.0, 28.0);
        let open_target = ClickTarget::ClipImageOpenExternal(id.clone());
        let open_hov = self.hovered.as_ref() == Some(&open_target);
        let style = ButtonStyle::themed(ButtonRole::Accent(AccentRole::Blue));
        self.liquid.button_with(
            canvas,
            open_target.clone(),
            open_rect,
            14.0,
            style,
            open_hov,
            interactive,
            |c, r| {
                fonts.draw_text_centered_y(
                    c,
                    "系统查看",
                    r.left,
                    r.center_y(),
                    r.width(),
                    &design_ctx.text(TextScale::Label, style.label_ink())
                        .align(TextAlign::Center),
                );
            },
        );
        if interactive {
            self.register_btn(open_rect, 14.0, open_target);
        }

        let copy_rect = Rect::from_xywh(open_rect.left - 76.0, detail.top + 3.0, 70.0, 28.0);
        let copy_target = ClickTarget::ClipImageCopy(id.clone());
        let copy_hov = self.hovered.as_ref() == Some(&copy_target);
        let (copy_lbl, role) = if copied_active {
            ("已复制", ButtonRole::Accent(AccentRole::Green))
        } else {
            ("复制图片", ButtonRole::Glass)
        };
        let copy_style = ButtonStyle::themed(role);
        let copy_ink = copy_style.foreground;
        self.liquid.button_with(
            canvas,
            copy_target.clone(),
            copy_rect,
            14.0,
            copy_style,
            copy_hov,
            interactive,
            |c, r| {
                fonts.draw_text_centered_y(
                    c,
                    copy_lbl,
                    r.left,
                    r.center_y(),
                    r.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(copy_ink)).emphasized(copied_active)
                        .align(TextAlign::Center),
                );
            },
        );
        if interactive {
            self.register_btn(copy_rect, 14.0, copy_target);
        }

        let info_x = back_rect.right + 10.0;
        let info_w = (copy_rect.left - 10.0 - info_x).max(60.0);
        let (title, meta) = if let Some(it) = item {
            (
                clip_collapsed_title(it),
                clip_item_meta(it, true),
            )
        } else {
            ("图片已移除".to_string(), "按 Esc 或点击返回".to_string())
        };
        fonts.draw_text(
            canvas,
            &title,
            info_x,
            detail.top + 1.0,
            info_w,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
        );
        fonts.draw_text(
            canvas,
            &meta,
            info_x,
            detail.top + 18.0,
            info_w,
            &design_ctx.text(TextScale::Caption, TextInk::Color(secondary_ink)),
        );

        // 主图片舞台区
        let stage = Rect::new(detail.left, detail.top + header_h + 10.0, detail.right, detail.bottom);
        theme::draw_surface(canvas, stage, 16.0, SurfaceRole::NestedCard);

        if interactive {
            self.register_btn(stage, 16.0, ClickTarget::ClipImageCanvas(id));
        }

        let img = item.and_then(|it| clipboard.image_for(it));
        if let Some(image) = img {
            let pad = stage.with_inset((12.0, 12.0));
            let iw = image.width().max(1) as f32;
            let ih = image.height().max(1) as f32;
            let scale = (pad.width() / iw).min(pad.height() / ih).min(1.0);
            let dw = (iw * scale).max(1.0);
            let dh = (ih * scale).max(1.0);
            let dst = Rect::from_xywh(
                pad.center_x() - dw * 0.5,
                pad.center_y() - dh * 0.5,
                dw,
                dh,
            );
            canvas.save();
            canvas.clip_path(&outline(dst, 10.0), ClipOp::Intersect, true);
            canvas.draw_image_rect_with_sampling_options(
                &image,
                None,
                dst,
                SamplingOptions::from(CubicResampler::mitchell()),
                &Paint::default(),
            );
            canvas.restore();
        } else {
            fonts.draw_text_centered_y(
                canvas,
                "图片文件不存在或无法预览",
                stage.left,
                stage.center_y(),
                stage.width(),
                &design_ctx.text(TextScale::Caption, TextInk::Color(secondary_ink)).align(TextAlign::Center),
            );
        }
    }


    /// 340px 链接预览卡（遵守群岛视觉设计规范：浅色底网站图标、标题+地址各一行、悬停只变标题色、右侧复制地址）
    fn sync_link_card_height(&mut self, links: &LinkActivityStore, main_w: f32) {
        self.link_card_height = LINK_CARD_H
            + if links.choosing { 50.0 } else { 0.0 }
            + if links.feedback.is_empty() { 0.0 } else { 24.0 };
        if self.mode == IslandMode::LinkCard {
            self.shell.retarget(self.pose_for_mode(self.mode, main_w));
        }
    }

    fn render_link_card(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        links: &LinkActivityStore,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let Some(link) = &links.viewing else { return };
        let assets = self.assets.clone();
        let fonts = &assets.fonts;

        let row = Rect::from_xywh(rect.left + 10.0, rect.top + 10.0, rect.width() - 20.0, LINK_ROW_H);
        let hovered = self.hovered == Some(ClickTarget::LinkOpenViewing);
        if hovered {
            let role = if self.pressed == Some(ClickTarget::LinkOpenViewing) { SurfaceRole::ActivePill } else { SurfaceRole::HoverSurface };
            theme::draw_surface(canvas, row, 22.0, role);
        }
        let cy = row.center_y();
        let icon = Rect::from_xywh(row.left + 12.0, cy - 19.0, 38.0, 38.0);
        draw_favicon_badge(canvas, icon, link, true);
        let tx = icon.right + 12.0;
        let arrow_x = row.right - 18.0 + if hovered && !links.choosing { 2.0 } else { 0.0 };
        let tw = (row.right - 36.0 - tx).max(1.0);
        fonts.draw_text_centered_y(canvas, &link.title, tx, cy - 9.5, tw,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text_centered_y(canvas, &link.url, tx, cy + 10.5, tw,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Tertiary)));
        canvas.save();
        if links.choosing { canvas.rotate(90.0, Some((arrow_x, cy).into())); }
        draw_icon_chevron_right(canvas, arrow_x, cy, 12.0,
            theme::text(if hovered || links.choosing { TextRole::Primary } else { TextRole::Tertiary }));
        canvas.restore();
        if interactive {
            self.register_btn(row, 22.0, ClickTarget::LinkOpenViewing);
        }

        let mut bottom = row.bottom;
        if let Some(client) = link.client.as_ref().filter(|_| links.choosing) {
            let separator = Rect::from_xywh(row.left + 14.0, bottom, row.width() - 28.0, 1.0);
            draw_surface(canvas, separator, 0.5, theme::divider(), 0.0);
            let width = (row.width() - 24.0) * 0.5;
            for (i, (target, text)) in [
                (ClickTarget::LinkOpenClient, format!("{}打开", client.name)),
                (ClickTarget::LinkOpenBrowser, "浏览器打开".into()),
            ].into_iter().enumerate() {
                let button = Rect::from_xywh(row.left + 8.0 + (width + 8.0) * i as f32, bottom + 10.0, width, 36.0);
                let hover = self.hovered.as_ref() == Some(&target);
                let style = ButtonStyle::themed(if i == 0 { ButtonRole::Solid } else { ButtonRole::Glass });
                let ink = style.foreground;
                self.liquid.button_with(canvas, target.clone(), button, 16.0, style, hover, interactive, |c, r| {
                    fonts.draw_text_centered_y(c, &text, r.left, r.center_y(), r.width(),
                        &design_ctx.text(TextScale::Label, TextInk::Color(ink)).align(TextAlign::Center));
                });
                if interactive { self.register_btn(button, 16.0, target); }
            }
            bottom += 50.0;
        }
        if !links.feedback.is_empty() {
            fonts.draw_text_centered_y(canvas, &links.feedback, row.left + 12.0, bottom + 12.0,
                row.width() - 24.0, &design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Red)));
        }
    }

    fn approval_preview(ask: &crate::agent_hub::PendingAskView) -> (&str, TextSpec) {
        let preview = if ask.detail.is_empty() { &ask.tool_name } else { &ask.detail };
        let mut spec = StyleContext::current()
            .text(TextScale::Heading, TextInk::Role(TextRole::Primary)).monospace();
        spec.max_lines = None;
        (preview, spec)
    }

    fn approval_height(&self, ask: &crate::agent_hub::PendingAskView) -> f32 {
        let (preview, spec) = Self::approval_preview(ask);
        let width = (self.viewport.1 - self.viewport.0).min(424.0);
        let text_h = self.assets.fonts.text_height(preview, (width - 40.0).max(1.0), &spec);
        let chrome = if ask.can_decide { 110.0 } else { 68.0 };
        chrome + text_h.ceil().clamp(36.0, 230.0)
    }

    /// The card opens the original session. Only the two explicit decisions
    /// may authorize or reject a blocking operation.
    fn render_agent_ask_card(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        hub: &AgentHub,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        self.question_anchor = None;
        let ask = self.active_ask(hub);
        let Some(ask) = ask else {
            self.render_activity_card(canvas, rect, false);
            return;
        };
        if !ask.questions.is_empty() {
            self.draw_questions(canvas, rect, &ask, interactive);
            return;
        }
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let pad = 14.0;
        let left = rect.left + 52.0;
        let active = interactive && !ask.sending;
        if active {
            self.register_btn(rect, 32.0, ClickTarget::AgentAskDecision(ask.key(), "answer"));
        }

        assets.icons.draw_agent(canvas, &ask.agent, rect.left + 27.0, rect.top + 26.0, 18.0,
            crate::quota_data::agent_style(&ask.agent).1);
        let title = format!("{} · {}", AgentHub::agent_display_name(&ask.agent), ask.summary);
        let sub = [ask.project.as_str(), ask.tool_name.as_str()].into_iter()
            .filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let width = (rect.right - left - 20.0).max(1.0);
        fonts.draw_text_centered_y(canvas, &title, left, rect.top + 19.0, width,
            &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        fonts.draw_text_centered_y(canvas, &sub, left, rect.top + 36.0, width,
            &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)));

        let (preview, spec) = Self::approval_preview(&ask);
        let bottom = rect.bottom - if ask.can_decide { 58.0 } else { 16.0 };
        if bottom > rect.top + 52.0 && rect.width() > 40.0 {
            let area = Rect::new(rect.left + 20.0, rect.top + 52.0, rect.right - 20.0, bottom);
            let full_h = fonts.text_height(preview, area.width(), &spec).ceil();
            self.notice_list(canvas, area, full_h, active, |view, visible| {
                let y = visible.top + ((visible.height() - full_h) * 0.5).max(0.0) - view.notice_scroll;
                fonts.draw_text(canvas, preview, visible.left, y, visible.width(), &spec);
            });
        }
        if !ask.can_decide { return; }

        let width = ((rect.width() - 2.0 * pad - 10.0) * 0.5).max(1.0);
        let radius = concentric_radius(32.0, pad, width, 36.0);
        for (x, label, dec, role) in [
            (rect.left + pad, "拒绝", "deny", ButtonRole::Glass),
            (rect.right - pad - width, "允许执行", "allow", ButtonRole::Solid),
        ] {
            let r = Rect::from_xywh(x, rect.bottom - pad - 36.0, width, 36.0);
            let target = ClickTarget::AgentAskDecision(ask.key(), dec);
            let hovered = self.hovered.as_ref() == Some(&target);
            let style = ButtonStyle::themed(role);
            let ink = if dec == "deny" { TextInk::Accent(AccentRole::Red) } else { style.label_ink() };
            self.liquid.button_with(canvas, target.clone(), r, radius, style, hovered, active, |c, br| {
                fonts.draw_text_centered_y(c, label, br.left, br.center_y(), br.width(),
                    &design_ctx.text(TextScale::Label, ink).align(TextAlign::Center));
            });
            if active { self.register_btn(r, radius, target); }
        }
    }

    /// 444px 独立下载汇总面板（按来源筛选 + 进度条 + 速率 + 真实暂停/继续/取消与定位文件）
    fn render_download_card(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        downloads: &DownloadStore,
        interactive: bool,
    ) {
        let design_ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        let snap = downloads.snapshot();
        let pad = 16.0;

        let filters = [("all", "全部"), ("web", "浏览器"), ("idm", "IDM"), ("shell", "文件")];
        let mut fx = rect.left + pad + 2.0;
        let fy = rect.top + 14.0;
        let mut filter_rects = Vec::with_capacity(filters.len());
        for (_, label) in filters {
            let tw = fonts.measure_width(label, &design_ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary))) + 18.0;
            filter_rects.push(Rect::from_xywh(fx, fy, tw, 26.0));
            fx += tw + 4.0;
        }
        let sel_idx = filters.iter().position(|(k, _)| *k == self.download_filter);
        let bar_r = Rect::from_xywh(
            rect.left + pad - 2.0,
            fy - 2.0,
            (fx - 4.0) - (rect.left + pad) + 4.0,
            30.0,
        );
        theme::draw_surface(canvas, bar_r, 15.0, SurfaceRole::ControlWell);
        let pose = if interactive && self.liquid.enabled() && sel_idx.is_some() {
            let boxes = filter_rects.iter().copied().map(control_geometry).collect();
            self.liquid.tabs("download.filter", boxes, bar_r, sel_idx.unwrap_or(0), true)
        } else {
            None
        };
        if let Some(pose) = pose {
            let hovered = self.hovered.clone();
            render_liquid_tabs(canvas, &pose, Some((bar_r, 15.0)), |c, i, fr, focus| {
                let (key, label) = filters[i];
                let hov = !pose.moving && hovered == Some(ClickTarget::DownloadFilter(key.into()));
                let base = if hov { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) };
                let col = crate::ui::lerp_color(base, theme::text(TextRole::Primary), focus);
                fonts.draw_text_centered_y(
                    c,
                    label,
                    fr.left,
                    fr.center_y(),
                    fr.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(col)).emphasized(focus > 0.5).align(TextAlign::Center),
                );
            });
            for (i, (key, _)) in filters.iter().enumerate() {
                if interactive {
                    self.register_btn(filter_rects[i], 13.0, ClickTarget::DownloadFilter((*key).into()));
                }
            }
        } else {
            for (i, (key, label)) in filters.iter().enumerate() {
                let fr = filter_rects[i];
                let active = Some(i) == sel_idx;
                let tgt = ClickTarget::DownloadFilter((*key).into());
                let hov = self.hovered == Some(tgt.clone());
                if active || hov {
                    theme::draw_surface(canvas, fr, 13.0, if active { SurfaceRole::ActivePill } else { SurfaceRole::ControlWell });
                }
                fonts.draw_text_centered_y(
                    canvas,
                    label,
                    fr.left,
                    fr.center_y(),
                    fr.width(),
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if active { theme::text(TextRole::Primary) } else { theme::text(TextRole::Secondary) })).emphasized(active)
                        .align(TextAlign::Center),
                );
                if interactive {
                    self.register_btn(fr, 13.0, tgt);
                }
            }
        }

        // 右上角打开对应管理器按钮
        if sel_idx.is_none() {
            let mgr_r = Rect::from_xywh(rect.right - pad - 68.0, fy, 68.0, 26.0);
            let tgt = ClickTarget::DownloadOpenManager(self.download_filter.clone());
            self.draw_frameless_btn(
                canvas,
                mgr_r,
                "打开来源",
                theme::accent(AccentRole::Blue),
                self.hovered == Some(tgt.clone()),
            );
            if interactive {
                self.register_btn(mgr_r, 13.0, tgt);
            }
        } else {
            let count = snap.tasks.iter().filter(|task| task.active()).count();
            let text = if count > 0 { format!("{count} 项进行中") } else { "最近任务".into() };
            fonts.draw_text_centered_y(canvas, &text, fx + 4.0, fy + 13.0, (rect.right - fx - 26.0).max(1.0),
                &design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary)).align(TextAlign::Right));
        }

        let filtered: Vec<_> = snap
            .tasks
            .iter()
            .filter(|t| match self.download_filter.as_str() {
                "all" => true,
                "web" => matches!(t.source.as_str(), "edge" | "chrome" | "browser" | "firefox"),
                "shell" => t.file_op(),
                source => t.source == source,
            })
            .collect();

        let top = fy + 38.0;
        let row_h = 62.0;
        let step = row_h + 8.0;
        let viewport = Rect::new(rect.left + pad, top, rect.right - pad, rect.bottom - 12.0);
        self.download_scroll_max = ((filtered.len() as f32 * step - 8.0) - viewport.height()).max(0.0);
        self.download_scroll = self.download_scroll.clamp(0.0, self.download_scroll_max);
        if filtered.is_empty() {
            fonts.draw_text_centered_y(
                canvas,
                "暂无相关任务",
                rect.left + pad,
                rect.center_y() + 12.0,
                rect.width() - pad * 2.0,
                &design_ctx.text(TextScale::Body, TextInk::Role(TextRole::Tertiary)).align(TextAlign::Center),
            );
            return;
        }

        let clip = Rect::new(viewport.left - 10.0, viewport.top, viewport.right + 10.0, viewport.bottom + 6.0);
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        let _optics = crate::graphics::liquidglass::clip_rect(canvas, clip, ClipOp::Intersect, true);
        for (index, task) in filtered.iter().enumerate() {
            let y = top + index as f32 * step - self.download_scroll;
            if y + row_h <= viewport.top || y >= viewport.bottom { continue; }
            let row = Rect::from_xywh(viewport.left, y, viewport.width(), row_h);
            if interactive {
                let mut hit = row;
                if hit.intersect(viewport) {
                    self.register_context_row(hit, ClickTarget::DownloadTaskReveal(task.source.clone(), task.id.clone()));
                }
            }
            let pct = if task.state == "complete" { 1.0 } else if task.total > 0 {
                (task.received as f32 / task.total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let accent = match task.state.as_str() {
                "complete" => theme::accent(AccentRole::Green),
                "error" => theme::accent(AccentRole::Red),
                "paused" => theme::accent(AccentRole::Orange),
                _ => theme::accent(AccentRole::Blue),
            };

            let src_tag = DownloadStore::source_label(&task.source);
            let icon_x = row.left + 26.0;
            let icon_y = row.center_y() - 3.0;
            let ink = theme::status_icon(accent);
            if task.state == "complete" { draw_icon_check(canvas, icon_x, icon_y, 18.0, ink); }
            else if task.state == "paused" { draw_icon_pause(canvas, icon_x, icon_y, 16.0, ink); }
            else { Self::transfer_icon(canvas, src_tag, icon_x, icon_y, 19.0, ink); }
            let mut right_cursor = row.right - 10.0;

            // 仅在扩展声明了能力时绘制真实控制按钮
            if task.capabilities.iter().any(|c| c == "cancel") {
                let br = Rect::from_xywh(right_cursor - 42.0, row.top + 10.0, 42.0, 22.0);
                let tgt = ClickTarget::DownloadTaskAction(task.source.clone(), task.id.clone(), "cancel");
                self.draw_frameless_btn(canvas, br, "取消", theme::accent(AccentRole::Red), self.hovered == Some(tgt.clone()));
                self.register_visible_row(br, viewport, 11.0, tgt, interactive);
                right_cursor = br.left - 4.0;
            }
            if task.capabilities.iter().any(|c| c == "pause") {
                let br = Rect::from_xywh(right_cursor - 42.0, row.top + 10.0, 42.0, 22.0);
                let tgt = ClickTarget::DownloadTaskAction(task.source.clone(), task.id.clone(), "pause");
                self.draw_frameless_btn(canvas, br, "暂停", theme::text(TextRole::Primary), self.hovered == Some(tgt.clone()));
                self.register_visible_row(br, viewport, 11.0, tgt, interactive);
                right_cursor = br.left - 4.0;
            } else if task.capabilities.iter().any(|c| c == "resume") {
                let br = Rect::from_xywh(right_cursor - 42.0, row.top + 10.0, 42.0, 22.0);
                let tgt = ClickTarget::DownloadTaskAction(task.source.clone(), task.id.clone(), "resume");
                self.draw_frameless_btn(canvas, br, "继续", theme::accent(AccentRole::Blue), self.hovered == Some(tgt.clone()));
                self.register_visible_row(br, viewport, 11.0, tgt, interactive);
                right_cursor = br.left - 4.0;
            } else if task.path.is_some() {
                let br = Rect::from_xywh(right_cursor - 44.0, row.top + 10.0, 44.0, 22.0);
                let tgt = ClickTarget::DownloadTaskReveal(task.source.clone(), task.id.clone());
                self.draw_frameless_btn(canvas, br, "定位", theme::text(TextRole::Secondary), self.hovered == Some(tgt.clone()));
                self.register_visible_row(br, viewport, 11.0, tgt, interactive);
                right_cursor = br.left - 4.0;
            }

            let name_w = (right_cursor - row.left - 55.0).max(1.0);
            fonts.draw_text(
                canvas,
                &task.name,
                row.left + 51.0,
                row.top + 8.0,
                name_w,
                &design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)),
            );

            let speed_txt = task.speed_eta();
            let size_txt = if task.total > 0 && task.state != "complete" {
                format!(
                    "{} / {}",
                    DownloadStore::format_bytes(task.received),
                    DownloadStore::format_bytes(task.total)
                )
            } else {
                DownloadStore::format_bytes(task.received)
            };
            let meta = if task.unavailable {
                format!("{src_tag} · 来源暂不可用")
            } else if task.file_op() && task.state == "stopped" {
                format!("{src_tag} · 资源管理器未确认结果")
            } else if task.file_op() && !task.active() {
                format!("资源管理器 · {src_tag}")
            } else if task.file_op() {
                if speed_txt.is_empty() { format!("资源管理器 · {src_tag}") } else { format!("{src_tag} · {speed_txt}") }
            } else if !speed_txt.is_empty() && task.state == "running" {
                if task.total == 0 { format!("{src_tag} · {size_txt} · {speed_txt}") }
                else { format!("{src_tag} · {speed_txt}") }
            } else if task.state == "complete" {
                if task.received == 0 { src_tag.to_string() } else { format!("{src_tag} · {size_txt}") }
            } else if task.state == "error" {
                format!("{src_tag} · {}", task.error.as_deref().unwrap_or("下载失败"))
            } else {
                format!("{src_tag} · {size_txt}")
            };
            fonts.draw_text(
                canvas,
                &meta,
                row.left + 51.0,
                row.top + 29.0,
                row.width() - 124.0,
                &design_ctx.text(TextScale::SmallReading, TextInk::Role(TextRole::Secondary)),
            );
            let status = match task.state.as_str() {
                _ if task.unavailable => "离线".into(),
                "complete" => "已完成".into(),
                "error" => "失败".into(),
                "cancelled" => "已取消".into(),
                "stopped" => "已结束".into(),
                "paused" => "已暂停".into(),
                _ if task.total == 0 => "进行中".into(),
                _ => format!("{}%", (pct * 100.0).floor() as u32),
            };
            fonts.draw_text(
                canvas,
                &status,
                row.right - 68.0,
                row.top + 29.0,
                54.0,
                &design_ctx.text(TextScale::SmallReading, TextInk::Color(accent)).align(TextAlign::Right),
            );

            if !task.active() && task.state != "complete" { continue; }
            let track = Rect::from_xywh(row.left + 51.0, row.bottom - 11.0, row.width() - 65.0, 4.0);
            theme::draw_surface(canvas, track, 2.0, SurfaceRole::Track);
            if pct > 0.005 {
                draw_surface(
                    canvas,
                    Rect::from_xywh(track.left, track.top, (track.width() * pct).max(4.0), 4.0),
                    2.0,
                    accent,
                    0.0,
                );
            }

        }
        drop(_optics);
        canvas.restore();
        self.scrollbars.draw(canvas, ScrollArea::Download, viewport, self.download_scroll_max + viewport.height(), self.download_scroll, interactive);
    }

    /// 独立 P0 严重警告区（最多 2 条，不抢焦点、不移动正在操作的卡片、计入原生命中区）
    fn draw_frameless_btn(&self, canvas: &Canvas, rect: Rect, label: &str, color: Color, hovered: bool) {
        let design_ctx = StyleContext::current();
        if hovered {
            theme::draw_surface(canvas, rect, rect.height() * 0.5, SurfaceRole::NestedCard);
        }
        self.assets.fonts.draw_text_centered_y(
            canvas,
            label,
            rect.left,
            rect.center_y(),
            rect.width(),
            &design_ctx.text(TextScale::Caption, TextInk::Color(if hovered { theme::text(TextRole::Primary) } else { color }))
                .align(TextAlign::Center),
        );
    }

    pub fn hit_shapes(&self) -> &[HitShape] {
        &self.hit_shapes
    }

    pub fn cursor_is_hand(&self) -> bool {
        if self.context_menu.is_open() { return self.context_menu.over_action(); }
        let hovered_clickable = match &self.hovered {
            Some(ClickTarget::Question(_, questions::Action::Open | questions::Action::Edit)) => false,
            Some(ClickTarget::MainIsland | ClickTarget::CompactTile(_)) => self.shell.accepts_compact_input(),
            Some(ClickTarget::PassiveToolbarControl | ClickTarget::ClipImageCanvas(_)) => false,
            Some(_) => true,
            None => false,
        };
        hovered_clickable
            || self.clip_clear_slide.captured()
            || self.mouse_pos.is_some_and(|(x, y)| self.clip_clear_slide.contains(x, y))
            || (self.mode == IslandMode::Workspace
                && self.active_tab == 0
                && matches!(self.overview_sub, OverviewSubView::MailReader { .. })
                && self.mail_body_view.cursor_is_hand())
            || (self.mode == IslandMode::Settings && self.settings.is_hovering_clickable())
    }

    pub(crate) fn pointer_icon(&self) -> crate::window::PointerIcon {
        if !self.context_menu.is_open() && matches!(self.hovered, Some(ClickTarget::Question(_, questions::Action::Edit))) {
            return crate::window::PointerIcon::Text;
        }
        self.cursor_is_hand().into()
    }
}

fn draw_clip_lead_glyph(
    canvas: &Canvas,
    cx: f32,
    cy: f32,
    item: &ClipboardItem,
    copied_alpha: f32,
    secondary_ink: Color,
) {
    if copied_alpha > 0.01 {
        draw_icon_check(canvas, cx, cy, 16.0, theme::opacity(theme::status_icon(theme::accent(AccentRole::Green)), copied_alpha));
        return;
    }
    match item.kind.as_str() {
        "files" => draw_icon_folder_outline(canvas, cx, cy, 16.5, theme::status_icon(theme::accent(AccentRole::Blue))),
        _ if clip_url_domain(&item.text).is_some() => {
            crate::primitives::draw_notice_icon(
                canvas,
                "link",
                cx,
                cy,
                16.0,
                theme::status_icon(theme::accent(AccentRole::Cyan)),
            );
        }
        _ => {
            let mut p = Paint::default();
            p.set_anti_alias(true)
                .set_color(crate::graphics::surface::ink(secondary_ink))
                .set_style(skia_safe::paint::Style::Stroke)
                .set_stroke_width(1.5)
                .set_stroke_cap(skia_safe::paint::Cap::Round);
            let half = 6.2;
            canvas.draw_line((cx - half, cy - 4.0), (cx + half, cy - 4.0), &p);
            canvas.draw_line((cx - half, cy), (cx + half, cy), &p);
            canvas.draw_line((cx - half, cy + 4.0), (cx + half * 0.32, cy + 4.0), &p);
        }
    }
}

fn draw_clip_image_thumb(
    canvas: &Canvas,
    rect: Rect,
    image: Option<&skia_safe::Image>,
    hovered: bool,
    pressed: bool,
    reduced_motion: bool,
) {
    canvas.save();
    if !reduced_motion && (pressed || hovered) {
        let scale = if pressed { 0.95 } else { 1.06 };
        let c = rect.center();
        canvas.translate((c.x, c.y));
        canvas.scale((scale, scale));
        canvas.translate((-c.x, -c.y));
    }
    let shape = outline(rect, 8.0);
    if let Some(img) = image {
        let iw = img.width().max(1) as f32;
        let ih = img.height().max(1) as f32;
        let target_ratio = rect.width() / rect.height().max(1.0);
        let src_ratio = iw / ih;
        let src = if src_ratio > target_ratio {
            let cw = ih * target_ratio;
            Rect::from_xywh((iw - cw) * 0.5, 0.0, cw, ih)
        } else {
            let ch = iw / target_ratio;
            Rect::from_xywh(0.0, (ih - ch) * 0.5, iw, ch)
        };
        canvas.save();
        canvas.clip_path(&shape, ClipOp::Intersect, true);
        canvas.draw_image_rect_with_sampling_options(
            img,
            Some((&src, skia_safe::canvas::SrcRectConstraint::Fast)),
            rect,
            SamplingOptions::from(CubicResampler::mitchell()),
            &Paint::default(),
        );
        if hovered {
            let mut scrim = Paint::default();
            // design-allow: color black image scrim protects the overlay magnifier
            scrim.set_anti_alias(true).set_color(colors::rgba(0, 0, 0, 176));
            canvas.draw_rect(rect, &scrim);
            draw_icon_search(canvas, rect.center_x(), rect.center_y(), 13.0, theme::text(TextRole::OnImmersive));
        }
        canvas.restore();
    } else {
        let cx = rect.center_x();
        let cy = rect.center_y();
        let mut p = Paint::default();
        p.set_anti_alias(true)
            .set_color(crate::graphics::surface::ink(theme::accent(AccentRole::Purple)))
            .set_style(skia_safe::paint::Style::Stroke)
            .set_stroke_width(1.35)
            .set_stroke_cap(skia_safe::paint::Cap::Round)
            .set_stroke_join(skia_safe::paint::Join::Round);
        let frame = Rect::from_xywh(cx - 7.0, cy - 5.5, 14.0, 11.0);
        canvas.draw_round_rect(frame, 2.0, 2.0, &p);
        let mut mtn = PathBuilder::new();
        mtn.move_to((frame.left + 2.0, frame.bottom - 2.0))
            .line_to((frame.left + 5.5, frame.top + 5.0))
            .line_to((frame.left + 8.5, frame.bottom - 3.5))
            .line_to((frame.left + 11.0, frame.top + 6.0))
            .line_to((frame.right - 1.5, frame.bottom - 2.0));
        canvas.draw_path(&mtn.detach(), &p);
    }

    if image.is_some() {
        let mut rim = Paint::default();
        rim.set_anti_alias(true)
            .set_style(skia_safe::paint::Style::Stroke)
            .set_stroke_width(0.9)
            .set_color(theme::separator(48));
        canvas.draw_path(&outline(rect.with_inset((0.45, 0.45)), 7.55), &rim);
    }
    canvas.restore();
}

fn clip_url_domain(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.contains('\n') || trimmed.contains(' ') {
        return None;
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split('@').last().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() || !host.contains('.') {
        return None;
    }
    Some(host.to_string())
}

fn clip_collapsed_title(item: &ClipboardItem) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in item.text.trim().chars() {
        if out.chars().count() >= 120 {
            break;
        }
        if ch == '\r' || ch == '\n' || ch == '\t' || ch == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.is_empty() {
        match item.kind.as_str() {
            "image" => "图片".to_string(),
            "files" => format!("{} 个文件", item.files.len()),
            _ => "(空内容)".to_string(),
        }
    } else {
        out
    }
}

fn clip_expanded_body(item: &ClipboardItem) -> String {
    if item.kind == "files" && !item.files.is_empty() {
        return item.files.iter().take(32).cloned().collect::<Vec<_>>().join("\n");
    }
    let trimmed = item.text.trim();
    if trimmed.is_empty() {
        clip_collapsed_title(item)
    } else {
        trimmed.chars().take(4000).collect()
    }
}

fn clip_item_meta(item: &ClipboardItem, expanded: bool) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    match item.kind.as_str() {
        "files" => parts.push(format!("{} 个文件", item.files.len().max(1))),
        "image" => {
            if item.image_width > 0 && item.image_height > 0 {
                parts.push(format!("PNG · {} × {}", item.image_width, item.image_height));
            } else {
                parts.push("PNG".to_string());
            }
            let sz = ClipboardStore::format_bytes(item.bytes);
            if !sz.is_empty() {
                parts.push(sz);
            }
        }
        "rich" => parts.push("富文本".to_string()),
        _ => {
            if let Some(domain) = clip_url_domain(&item.text) {
                parts.push(domain);
                if expanded {
                    parts.push(format!("{} 字", item.text.trim().chars().count()));
                }
            } else {
                let chars = item.text.trim().chars().count();
                let visual_units: usize = item.text.trim().chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
                let lines = item.text.lines().count();
                if lines > 1 {
                    parts.push(format!("{lines} 行"));
                    parts.push(format!("{chars} 字"));
                } else if visual_units > 54 || expanded {
                    parts.push(format!("{chars} 字"));
                }
            }
        }
    }
    let time = ClipboardStore::format_time(item.last_copied_at);
    if !time.is_empty() {
        parts.push(time);
    }
    if parts.is_empty() {
        "文本".to_string()
    } else {
        parts.join(" · ")
    }
}

/// 绘制浅色底网站图标（主岛链接条与 340px 预览卡共用，严格遵守视觉规范“两处均使用浅色底”）
fn draw_shelf_copy_path(canvas: &Canvas, x: f32, y: f32) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(theme::text(TextRole::Primary))
        .set_style(skia_safe::paint::Style::Stroke).set_stroke_width(1.35);
    canvas.draw_round_rect(Rect::from_xywh(x - 3.0, y - 6.0, 9.0, 10.0), 2.0, 2.0, &paint);
    let mut back = PathBuilder::new();
    back.move_to((x - 6.0, y - 3.0)).line_to((x - 6.0, y + 7.0)).line_to((x + 3.0, y + 7.0));
    canvas.draw_path(&back.detach(), &paint);
    canvas.draw_line((x - 1.0, y - 1.0), (x + 4.0, y - 1.0), &paint);
}

fn draw_shelf_fallback(canvas: &Canvas, file: &crate::file_shelf_store::FileShelfEntry, x: f32, y: f32) {
    if file.available && file.is_dir {
        draw_icon_folder_outline(canvas, x, y, 19.0, theme::accent(AccentRole::Blue));
        return;
    }
    let ink = if file.available { theme::text(TextRole::Secondary) } else { theme::accent(AccentRole::Orange) };
    if file.available && matches!(file.ext.as_str(), "JS" | "TS" | "JSON" | "HTML" | "CSS" | "RS" | "PY" | "CS" | "CPP" | "YAML" | "TOML") {
        draw_icon_braces(canvas, x, y, 17.0, ink);
        return;
    }
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(ink).set_style(skia_safe::paint::Style::Stroke)
        .set_stroke_width(1.4).set_stroke_cap(skia_safe::paint::Cap::Round)
        .set_stroke_join(skia_safe::paint::Join::Round);
    if file.available && matches!(file.ext.as_str(), "MP3" | "WAV" | "FLAC" | "AAC" | "OGG" | "M4A") {
        canvas.draw_line((x + 0.5, y + 4.0), (x + 0.5, y - 7.0), &paint);
        canvas.draw_line((x + 0.5, y - 7.0), (x + 6.0, y - 5.0), &paint);
        paint.set_style(skia_safe::paint::Style::Fill);
        canvas.draw_oval(Rect::from_xywh(x - 6.0, y + 1.5, 7.5, 5.5), &paint);
        return;
    }
    let mut path = PathBuilder::new();
    path.move_to((x - 6.0, y - 8.0)).line_to((x + 1.5, y - 8.0))
        .line_to((x + 6.0, y - 3.5)).line_to((x + 6.0, y + 8.0))
        .line_to((x - 6.0, y + 8.0)).close();
    path.move_to((x + 1.5, y - 8.0)).line_to((x + 1.5, y - 3.5)).line_to((x + 6.0, y - 3.5));
    canvas.draw_path(&path.detach(), &paint);
    if !file.available { draw_icon_close(canvas, x, y + 2.0, 6.0, ink); }
}

fn draw_completion_check(canvas: &Canvas, cx: f32, cy: f32, size: f32, fraction: f32) {
    if fraction <= 0.0 { return; }
    let a = (cx - size * 0.19, cy + size * 0.02);
    let b = (cx - size * 0.05, cy + size * 0.14);
    let c = (cx + size * 0.2, cy - size * 0.15);
    let mut path = PathBuilder::new();
    path.move_to(a);
    if fraction < 0.34 {
        let t = fraction / 0.34;
        path.line_to((lerp(a.0, b.0, t), lerp(a.1, b.1, t)));
    } else {
        let t = (fraction - 0.34) / 0.66;
        path.line_to(b);
        path.line_to((lerp(b.0, c.0, t), lerp(b.1, c.1, t)));
    }
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(theme::accent(AccentRole::Green));
    paint.set_style(skia_safe::paint::Style::Stroke);
    paint.set_stroke_width(2.0);
    paint.set_stroke_cap(skia_safe::paint::Cap::Round);
    paint.set_stroke_join(skia_safe::paint::Join::Round);
    canvas.draw_path(&path.detach(), &paint);
}

fn link_hint_text(link: &LinkNotice) -> (&'static str, TextSpec, TextSpec) {
    let design_ctx = StyleContext::current();
    let action = if link.client.as_ref().is_some_and(|client| client.is_quark_share) { "打开分享" } else { "已复制" };
    (action, design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)), design_ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Green)))
}

fn draw_favicon_badge(
    canvas: &Canvas,
    rect: Rect,
    link: &LinkNotice,
    expanded: bool,
) {
    let (cx, cy) = (rect.center_x(), rect.center_y());
    let (size, image_radius) = if expanded { (22.0_f32, 5.0) } else { (14.0, 3.0) };
    if let Some(img) = &link.favicon {
        theme::draw_surface(canvas, rect, rect.height() * 0.5, SurfaceRole::Thumb);
        let scale = size / img.width().max(img.height()) as f32;
        let (w, h) = (img.width() as f32 * scale, img.height() as f32 * scale);
        let dst = Rect::from_xywh(cx - w * 0.5, cy - h * 0.5, w, h);
        let bounds = Rect::from_xywh(cx - size * 0.5, cy - size * 0.5, size, size);
        canvas.save();
        canvas.clip_path(&outline(bounds, image_radius), ClipOp::Intersect, true);
        canvas.draw_image_rect_with_sampling_options(img, None, dst, icon_sampling(), &Paint::default());
        canvas.restore();
    } else if expanded {
        let role = if link.client.is_some() { AccentRole::Purple } else { AccentRole::Blue };
        let badge = StyleContext::current().accent_pair(role);
        let (fill, ink) = (badge.bg_tint, badge.fg);
        draw_surface(canvas, rect, rect.height() * 0.5, fill, 0.0);
        crate::primitives::draw_notice_icon(canvas, "link", cx, cy, 19.0, ink);
    } else {
        crate::primitives::draw_notice_icon(canvas, "link", cx, cy, size, theme::text(TextRole::Link));
    }
}

#[cfg(test)]
mod transition_tests {
    use super::*;
    use crate::window::DualHost;
    use skia_safe::surfaces;

    #[test]
    fn only_a_liquid_glass_pair_uses_side_optics_during_split_and_merge() {
        use crate::graphics::surface::{with_shell_render, ShellRender};
        use ShellMaterial::{DarkGlass, LiquidGlass, Plain};

        let home = Rect::from_xywh(100.0, 12.0, 230.0, 38.0);
        let seat = Rect::from_xywh(338.0, 13.0, 87.0, 36.0);
        for (global, side, shared) in [(Plain, LiquidGlass, false), (DarkGlass, LiquidGlass, false),
            (LiquidGlass, Plain, false), (LiquidGlass, DarkGlass, false), (LiquidGlass, LiquidGlass, true)]
        {
            let mut cfg = crate::config::AppConfig::default();
            cfg.set_shell_material(side);
            cfg.copy_global_glass(Region::SideIsland);
            cfg.set_shell_material(global);
            crate::design::context::with_glass_config(cfg.glass_config().for_rendering(), || {
                let main = UiCtx::from_config(&cfg, Region::MainCapsule);
                for reverse in [false, true] {
                    let mut motion = crate::motion::LiquidFlow::idle_separated(true);
                    motion.trigger(reverse, true);
                    motion.step(0.23, false);
                    let actual = IslandView::side_flow_geometry(main, &motion, home, seat);
                    assert_eq!(actual.field.is_some(), shared);
                    if !shared {
                        let old = motion.geometry(home, seat);
                        assert!(actual.path == old.path && actual.drop_path == old.drop_path);
                        assert_eq!(actual.icon_center_x, old.icon_center_x);
                    }
                    with_shell_render(ShellRender::DarkFallback, || {
                        let fallback = UiCtx::from_config(&cfg, Region::MainCapsule);
                        assert!(IslandView::side_flow_geometry(fallback, &motion, home, seat).field.is_none());
                    });
                }
            });
        }
    }

    #[test]
    fn mixed_glass_flow_preserves_the_main_capsule_during_split_and_merge() {
        use crate::graphics::{backdrop, surface};
        let mut config = crate::config::AppConfig::default();
        // Regional differences apply only while the global liquid material is active.
        config.set_shell_material(ShellMaterial::DarkGlass);
        config.copy_global_glass(Region::MainCapsule);
        config.set_shell_material(ShellMaterial::LiquidGlass);
        let home = Rect::from_xywh(130.0, 10.0, 264.0, 36.0);
        let mut raster = surfaces::raster_n32_premul((530, 64)).unwrap();
        crate::design::context::with_glass_config(config.glass_config().for_rendering(), || {
            let main = UiCtx::from_config(&config, Region::MainCapsule);
            for x in [20.0, 404.0] {
                let seat = Rect::from_xywh(x, 10.0, 100.0, 36.0);
                for (reverse, time, separated) in [(false, 0.2, false), (false, 0.52, true), (false, 0.7, true),
                    (true, 0.01, true), (true, 0.15, false)]
                {
                    let mut motion = crate::motion::LiquidFlow::idle_separated(false);
                    motion.trigger(reverse, false);
                    motion.step(time, false);
                    let flow = IslandView::side_flow_geometry(main, &motion, home, seat);
                    assert!(flow.field.is_none());
                    raster.canvas().clear(Color::TRANSPARENT);
                    let (_, shells) = backdrop::collect(|| surface::with_live_backdrop(true, || {
                        main.scope(|| IslandView::draw_side_flow_shell(raster.canvas(), &flow, main, false, false))
                    }));
                    let pixels = raster.peek_pixels().unwrap();
                    assert_eq!(pixels.get_color((262, 28)).a(), 110, "main changed at {time}");
                    assert_eq!(shells.len(), if separated { 2 } else { 1 }, "time={time}");
                    if separated {
                        assert!(pixels.get_color((seat.center_x() as i32, 28)).a() < 40, "side lost glass at {time}");
                    }
                }
            }
        });
    }

    #[test]
    fn outer_todo_list_uses_seat_arrival_and_stays_in_the_drawer_when_space_is_tight() {
        use crate::activity_engine::{ActivityTone, Priority};
        use crate::todo::{TodoList, TodoPriority, LIST_ACTIVITY};
        let mut engine = ActivityEngine::new();
        let occupied = crate::activity_sources::new_notice(&mut engine, "existing", ActivityKind::DeviceCharging,
            Priority::P2, Presentation::Ongoing, "耳机".into(), "80%".into(), String::new(),
            ActivityTone::Charging.marker(), Some(0.8), 0.0);
        engine.mark_baseline(&occupied.id, occupied.epoch);
        engine.upsert(occupied);
        engine.tick(0.0, false, false, false, false);
        let mut list = TodoList::default();
        list.add("清单", TodoPriority::Normal, None, 0);
        ActivitySourcesBridge::new().sync_todos(&mut engine, &Default::default(), &list, 0);
        let layout = engine.tick(0.0, false, false, false, false);
        assert_eq!(layout.right_visible, ["existing", LIST_ACTIVITY]);

        let mut view = IslandView::new(AssetLibrary::load(), 264.0);
        view.main_shell_rect = view.compact_base_rect(264.0);
        let narrow = (view.viewport.0, view.main_shell_rect.right + 105.0);
        let seated = seats::arrange(view.main_shell_rect, narrow, &layout, &engine, &view.assets.fonts);
        assert!(seated.iter().all(|seat| seat.id != LIST_ACTIVITY));
        assert!(drawer::records(&engine, &seated).iter().any(|item| item.id == LIST_ACTIVITY));
        view.tick_side_flow(0.016, &engine, &layout, &[], true);
        assert!(view.side_arrivals.contains_key(LIST_ACTIVITY));
        assert!(!view.splitting_side(LIST_ACTIVITY));
    }

    #[test]
    fn off_mode_todo_waits_for_home_splits_and_opens_the_list() {
        use crate::todo::{TodoPriority, LIST_ACTIVITY, WIDGET};
        let dir = std::env::temp_dir().join(format!("ciallo-todo-side-{}-{}", std::process::id(), crate::todo::now_ms()));
        let paths = crate::config::DataPaths::for_program(dir.clone(), Some(dir.join("profile")));
        let mut store = ConfigStore::load_from(paths);
        for (id, plugin) in &mut store.cfg.plugins { plugin.on = id == crate::todo::ID; }
        store.cfg.multi_island = true;
        store.cfg.dnd = false;
        store.cfg.hide_in_fullscreen = false;
        store.cfg.sound = false;
        store.cfg.capsule.set_mode(WIDGET, "off");
        let mut app = crate::AppHost::with_store(false, store);
        app.sync_reduced_motion(false);
        let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, 330)).unwrap();
        let width = app.store.main_island_width_dip();
        app.island.snap_mode(IslandMode::Workspace, width);
        app.store.todos.add("检查收据", TodoPriority::Normal, None, crate::todo::now_ms());
        step_ms(&mut app, &mut surface, 32);
        app.island.set_mode(IslandMode::Archipelago, width);
        let mut saw_split = false;
        for _ in 0..90 {
            step_ms(&mut app, &mut surface, 16);
            if app.island.awaiting_home_arrival() {
                assert!(!app.island.splitting_side(LIST_ACTIVITY));
                assert!(!app.island.buttons.iter().any(|zone| zone.target == ClickTarget::SideActivity(LIST_ACTIVITY.into())));
            }
            saw_split |= app.island.splitting_side(LIST_ACTIVITY);
        }
        assert!(saw_split);
        let seat = hit_rect(&app, ClickTarget::SideActivity(LIST_ACTIVITY.into()));
        click_at(&mut app, seat.center_x(), seat.center_y());
        assert_eq!(app.island.mode, IslandMode::Workspace);
        assert_eq!(app.island.active_tab, 0);
        assert_eq!(app.island.overview_sub, OverviewSubView::Todo);
        assert!(app.island.side_focus.as_ref().is_some_and(|flight| flight.item.id == LIST_ACTIVITY));
        drop(app);
        if dir.exists() { std::fs::remove_dir_all(dir).unwrap(); }
    }

    pub(super) fn test_host() -> (crate::AppHost, skia_safe::Surface) {
        let mut app = crate::AppHost::new(false);
        app.sync_reduced_motion(false);
        app.live.music = Default::default();
        app.links.banner = None;
        app.mail.active_otp = None;
        app.engine.active_banner = None;
        let surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, ISLAND_CANVAS_H as i32))
            .expect("offscreen surface");
        (app, surface)
    }

    #[test]
    fn weather_clock_advances_only_for_focused_visible_weather() {
        let (mut app, _) = test_host();
        let island = &mut app.island;
        island.mode = IslandMode::Workspace;
        island.active_tab = 0;
        island.overview_sub = OverviewSubView::Weather;
        assert!(!island.tick_weather_animation(0.016, true, true, false));
        island.set_window_focus(true);
        assert!(island.tick_weather_animation(0.016, true, true, false));
        let time = island.weather_time_s;
        assert!(!island.tick_weather_animation(0.016, true, true, true));
        assert!(!island.tick_weather_animation(0.016, false, true, false));
        island.reduced_motion = true;
        assert!(!island.tick_weather_animation(0.016, true, true, false));
        island.reduced_motion = false;
        island.active_tab = 1;
        assert!(!island.tick_weather_animation(0.016, true, true, false));
        island.active_tab = 0;
        island.mode = IslandMode::Archipelago;
        assert!(!island.tick_weather_animation(0.016, true, true, false));
        island.mode = IslandMode::Workspace;
        island.overview_sub = OverviewSubView::Main;
        assert!(!island.tick_weather_animation(0.016, true, true, false));
        island.hovered = Some(ClickTarget::OverviewWeatherRow);
        assert!(!island.tick_weather_animation(0.016, true, false, false));
        island.set_window_focus(false);
        assert!(!island.tick_weather_animation(0.016, true, true, false));
        assert_eq!(island.weather_time_s, time);
        island.set_window_focus(true);
        assert!(island.tick_weather_animation(0.016, true, true, false));
        assert!(island.weather_time_s > time);
    }

    fn step_frame(app: &mut crate::AppHost, surface: &mut skia_safe::Surface, dt: f32) {
        app.tick(dt, &[]);
        app.render_island(surface.canvas(), 1.0);
    }

    fn step_ms(app: &mut crate::AppHost, surface: &mut skia_safe::Surface, ms: u32) {
        let frames = (ms as f32 / 16.0).ceil().max(1.0) as u32;
        let dt = (ms as f32 / 1000.0) / frames as f32;
        for _ in 0..frames {
            step_frame(app, surface, dt);
        }
    }

    #[test]
    fn translation_drop_uses_main_island_and_honors_the_plugin_switch() {
        let (mut app, mut surface) = test_host();
        let switch = |app: &mut crate::AppHost, on| {
            app.store.cfg.plugins.entry("translation".to_string()).or_default().on = on;
        };
        switch(&mut app, true);
        app.sync_reduced_motion(true);
        step_ms(&mut app, &mut surface, 32);
        assert!(app.island.file_drop_targets().text_main.is_some());
        app.on_island_input(InputEvent::TextDragHover(true));
        step_ms(&mut app, &mut surface, 32);
        assert!(app.island.text_hover);
        assert!(app.island.shell.to.w >= 202.0);
        app.on_island_input(InputEvent::TextDragHover(false));
        assert!(!app.island.text_hover);
        assert!(matches!(app.island.translation.phase, crate::translation::Phase::Idle));

        // Exercise the real drop and error path without sending data to a public service.
        app.on_island_input(InputEvent::TextDropped("文".repeat(5_001)));
        step_ms(&mut app, &mut surface, 48);
        assert_eq!(app.island.mode, IslandMode::Translation);
        assert!(matches!(app.island.translation.phase, crate::translation::Phase::Error(_)));
        assert_eq!(app.island.shell.to.w, translation_card::WIDTH);
        let rows = app.island.overview_rows(&app.store, false);
        app.on_island_input(InputEvent::KeyEscape);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert!(app.island.translation.source.is_empty());
        assert_eq!(app.island.overview_rows(&app.store, false), rows);
        switch(&mut app, false);
        step_ms(&mut app, &mut surface, 48);
        assert!(app.island.file_drop_targets().text_main.is_none());
        assert!(app.island.file_drop_targets().main.is_some());
        app.on_island_input(InputEvent::TextDropped("hello".into()));
        assert!(matches!(app.island.translation.phase, crate::translation::Phase::Idle));
    }

    struct ClearFixture(std::path::PathBuf);

    impl ClearFixture {
        fn new(app: &mut crate::AppHost) -> Self {
            // Offscreen press tests should not depend on a fullscreen app on the host desktop.
            app.store.cfg.hide_in_fullscreen = false;
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("ciallo-press-hold-{}-{}",
                std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("original.txt"), "fixture").unwrap();
            app.clipboard = ClipboardStore::load(&dir, None);
            app.clipboard.items.push(serde_json::from_str(r#"{"id":"fixture","text":"fixture"}"#).unwrap());
            app.shelf = FileShelfStore::load(&dir, None);
            assert_eq!(app.shelf.add_paths(vec![dir.join("original.txt").to_string_lossy().into_owned()]), 1);
            app.shelf.status_msg.clear();
            Self(dir)
        }
    }

    impl Drop for ClearFixture {
        fn drop(&mut self) {
            for name in ["original.txt", "clipboard-history.json", "file-shelf.json"] {
                let _ = std::fs::remove_file(self.0.join(name));
            }
            let _ = std::fs::remove_dir_all(self.0.join("clipboard-images"));
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    fn click_at(app: &mut crate::AppHost, x: f32, y: f32) {
        app.on_island_input(InputEvent::MouseDown(x, y));
        app.on_island_input(InputEvent::MouseUp(x, y));
    }

    fn hit_rect(app: &crate::AppHost, target: ClickTarget) -> Rect {
        app.island.buttons.iter().find(|zone| zone.target == target)
            .unwrap_or_else(|| panic!("missing {target:?}")).hit.bounds()
    }

    #[test]
    fn today_token_header_only_has_back_button() {
        let (mut app, mut surface) = test_host();
        let page = Rect::from_xywh(24.0, 24.0, 400.0, 350.0);
        app.island.render_today_card(surface.canvas(), page, &app.quota, true);
        let back = hit_rect(&app, ClickTarget::OverviewBack);
        assert_eq!(app.island.hit_test_buttons(back.center_x(), back.center_y()), Some(ClickTarget::OverviewBack));
        for zone in &app.island.buttons {
            let bounds = zone.hit.bounds();
            if bounds.top < back.bottom && bounds.bottom > back.top {
                assert_eq!(zone.target, ClickTarget::OverviewBack);
            }
        }
    }

    #[test]
    fn quota_paging_tracks_visible_rows_and_honors_reduced_motion() {
        let (mut app, mut surface) = test_host();
        app.quota.seed_monitor_preview();
        app.store.cfg.agent_panel = ["codex", "agy", "claude", "dsh", "omp", "reasonix"]
            .into_iter().map(str::to_owned).collect();
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        app.island.select_tab(3);
        step_ms(&mut app, &mut surface, 720);
        let first = ClickTarget::QuotaAccount("codex:local".into());
        let next = ClickTarget::QuotaAccount("claude:local".into());
        let row = hit_rect(&app, first.clone());
        app.island.flip_quota_page(true);
        step_ms(&mut app, &mut surface, 48);
        let leaving = hit_rect(&app, first.clone());
        let entering = hit_rect(&app, next.clone());
        assert!(leaving.width() < row.width() && leaving.right < entering.left);
        step_ms(&mut app, &mut surface, 800);
        assert_eq!(hit_rect(&app, next), row);
        app.sync_reduced_motion(true);
        app.island.flip_quota_page(false);
        step_frame(&mut app, &mut surface, 0.016);
        assert_eq!(hit_rect(&app, first), row);
        app.on_island_input(InputEvent::MouseDown(row.center_x(), row.center_y()));
        app.on_island_input(InputEvent::PointerCaptureLost);
        assert!(app.island.quota_drag.is_none());
    }

    #[test]
    fn quota_switch_is_visible_only_for_eligible_accounts_and_uses_button_capture() {
        let (mut app, mut surface) = test_host();
        app.quota.seed_monitor_preview();
        app.store.cfg.agent_panel = vec!["codex".into()];
        app.store.cfg.liquid_controls = true;
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        app.island.select_tab(3);
        step_ms(&mut app, &mut surface, 720);
        let switch = ClickTarget::QuotaSwitch("101".into());
        assert!(!app.island.buttons.iter().any(|zone| zone.target == switch));
        let tracked = app.quota.agents.iter_mut().flat_map(|a| &mut a.accounts)
            .find(|a| a.id == "101").unwrap();
        tracked.cached = false;
        tracked.switch_id = Some("101".into());
        step_frame(&mut app, &mut surface, 0.016);
        let rect = hit_rect(&app, switch.clone());
        assert_eq!(app.island.hit_test_buttons(rect.center_x(), rect.center_y()), Some(switch));
        app.on_island_input(InputEvent::MouseDown(rect.center_x(), rect.center_y()));
        assert!(app.island.liquid.captured());
        app.on_island_input(InputEvent::PointerCaptureLost);
        assert!(!app.island.liquid.captured());
    }

    #[test]
    fn overview_empty_and_completed_todos_keep_the_row_but_no_quick_action() {
        let (mut app, mut surface) = test_host();
        app.sync_reduced_motion(true);
        app.store.cfg.plugins.entry("todo".into()).or_default().on = true;
        app.store.cfg.capsule.set_mode(crate::todo::WIDGET, "open");
        app.store.cfg.overview_order = vec!["todo".into(), "tokens".into()];
        app.store.todos = Default::default();
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        app.render_island(surface.canvas(), 1.0);
        let row = hit_rect(&app, ClickTarget::OverviewTodoRow);
        let x = row.right - 126.0;
        let y = row.center_y();
        assert_eq!(app.island.hit_test_buttons(x, y), Some(ClickTarget::OverviewTodoRow));
        assert!(app.store.todos.add("核对账单", crate::todo::TodoPriority::Normal, None, 10));
        let id = app.store.todos.open().next().unwrap().id;
        app.render_island(surface.canvas(), 1.0);
        assert_eq!(app.island.hit_test_buttons(x, y), Some(ClickTarget::Todo(todo::Action::CompleteOverview(id))));
        app.store.todos.toggle(id, 20);
        app.render_island(surface.canvas(), 1.0);
        assert_eq!(hit_rect(&app, ClickTarget::OverviewTodoRow), row);
        assert_eq!(app.island.hit_test_buttons(x, y), Some(ClickTarget::OverviewTodoRow));
    }

    #[test]
    fn overview_activity_scrolls_with_widgets_and_leaves_no_header_hits() {
        let (mut app, mut surface) = test_host();
        app.sync_reduced_motion(true);
        let width = app.store.main_island_width_dip();
        app.store.cfg.overview_order = vec!["tokens".into()];
        for id in ["weather", "todo", "monitor", "device-battery", "pomodoro", "countdown"] {
            app.store.cfg.plugins.entry(id.into()).or_default().on = true;
        }
        for key in ["widget:tokens", "widget:inbox", "plugin:weather", "plugin:device-battery",
            crate::todo::WIDGET, MONITOR_WIDGET, crate::config::POMODORO_WIDGET, crate::config::COUNTDOWN_WIDGET] {
            app.store.cfg.capsule.set_mode(key, "open");
        }
        app.hub.ingest_hook("claude", &serde_json::json!({
            "session_id": "scroll", "hook_event_name": "PreToolUse", "tool_name": "Edit",
            "cwd": "C:/Preview/Ciallo", "tool_input": {"file_path":"src/main.rs"}
        }), None);
        app.island.sync_timer_geometry(&app.store, &app.live, width);
        app.island.snap_mode(IslandMode::Workspace, width);
        app.render_island(surface.canvas(), 1.0);
        let row = ClickTarget::AgentJumpSession("scroll".into());
        let jump = hit_rect(&app, row.clone());
        let tabs = hit_rect(&app, ClickTarget::WorkspaceTab(0));
        let token = hit_rect(&app, ClickTarget::OverviewTokenRow);
        let view = app.island.overview_viewport;
        assert!(app.island.overview_scroll_max >= OVERVIEW_ACTIVITY_HEIGHT);
        assert_eq!(token.top, view.top + OVERVIEW_ACTIVITY_HEIGHT);
        for offset in [18.0, OVERVIEW_ACTIVITY_HEIGHT, 0.0] {
            let delta = (app.island.overview_scroll - offset) / 42.0;
            app.on_island_input(InputEvent::MouseWheel(delta));
            app.render_island(surface.canvas(), 1.0);
            assert_eq!(hit_rect(&app, ClickTarget::WorkspaceTab(0)), tabs);
            let first = hit_rect(&app, ClickTarget::OverviewTokenRow);
            assert!((first.top - (token.top - offset)).abs() < 0.01);
            assert_ne!(app.island.hit_test_buttons(jump.center_x(), view.top - 1.0), Some(row.clone()));
            if offset == OVERVIEW_ACTIVITY_HEIGHT {
                assert!(!app.island.buttons.iter().any(|button| button.target == row));
                assert_eq!(app.island.hit_test_buttons(jump.center_x(), jump.center_y()), Some(ClickTarget::OverviewTokenRow));
            } else {
                let clipped = hit_rect(&app, row.clone());
                assert_eq!(clipped.top, view.top);
                assert_eq!(clipped.bottom, jump.bottom - offset);
            }
        }
        // A clipped circle keeps its original center for dragging, but not its hidden hit area.
        let avatar = Rect::from_xywh(view.left, view.top - 18.0, 36.0, 36.0);
        app.island.pet_avatar_rect = Some(avatar);
        assert!(app.island.pet_avatar_at(avatar.center_x(), view.top - 1.0).is_none());
        assert_eq!(app.island.pet_avatar_at(avatar.center_x(), view.top + 1.0), Some(avatar));
        app.island.pet_avatar_rect = Some(avatar.with_offset((0.0, -19.0)));
        assert!(app.island.pet_avatar_rect().is_none());
    }

    #[test]
    fn overview_long_press_moves_weather_and_preserves_short_click() {
        let dir = std::env::temp_dir().join(format!("ciallo-reorder-{}-{}", std::process::id(), crate::todo::now_ms()));
        let paths = || crate::config::DataPaths::for_program(dir.clone(), Some(dir.join("profile")));
        let mut store = ConfigStore::load_from(paths());
        for plugin in store.cfg.plugins.values_mut() { plugin.on = false; }
        store.cfg.plugins.entry("weather".into()).or_default().on = true;
        store.cfg.capsule.set_mode("widget:tokens", "open");
        store.cfg.capsule.set_mode("plugin:weather", "open");
        let mut app = crate::AppHost::with_store(false, store);
        app.sync_reduced_motion(false);
        let mut surface = surfaces::raster_n32_premul((ISLAND_CANVAS_W as i32, ISLAND_CANVAS_H as i32)).unwrap();
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        step_ms(&mut app, &mut surface, 64);
        let tokens = hit_rect(&app, ClickTarget::OverviewTokenRow);
        let weather = hit_rect(&app, ClickTarget::OverviewWeatherRow);
        let x = weather.center_x();
        assert!(weather.top > tokens.top);
        for cancel in [true, false] {
            app.on_island_input(InputEvent::MouseDown(x, weather.center_y()));
            step_ms(&mut app, &mut surface, 440);
            assert!(app.island.wants_pointer_capture());
            app.on_island_input(InputEvent::MouseMove(x, tokens.center_y() + 15.0));
            step_ms(&mut app, &mut surface, 100);
            if cancel { app.on_island_input(InputEvent::KeyEscape); }
            if !cancel {
                if let Some(path) = std::env::var_os("CIALLO_SORT_PREVIEW") {
                    let mut preview = surfaces::raster_n32_premul((1200, 865)).unwrap();
                    let canvas = preview.canvas();
                    canvas.clear(Color::from_rgb(52, 63, 82));
                    canvas.scale((2.0, 2.0));
                    canvas.translate((300.0 - CENTER_X, 10.0));
                    app.render_island(canvas, 2.0);
                    let png = preview.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, None).unwrap();
                    std::fs::write(path, png.as_bytes()).unwrap();
                }
            }
            app.on_island_input(InputEvent::MouseUp(x, tokens.center_y() + 15.0));
            step_ms(&mut app, &mut surface, 500);
            assert!(!app.island.wants_pointer_capture());
            assert_eq!(app.island.overview_sub, OverviewSubView::Main);
            let moved = hit_rect(&app, ClickTarget::OverviewWeatherRow);
            assert!((moved.top - if cancel { weather.top } else { tokens.top }).abs() < 1.0);
        }
        click_at(&mut app, x, tokens.center_y());
        assert_eq!(app.island.overview_sub, OverviewSubView::Weather);
        drop(app);
        let restored = ConfigStore::load_from(paths());
        let order = serde_json::to_value(&restored.cfg).unwrap();
        let keys = order["overviewOrder"].as_array().unwrap();
        assert!(keys.iter().position(|key| key == "weather").unwrap()
            < keys.iter().position(|key| key == "tokens").unwrap());
        drop(restored);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn open_clear_tab(app: &mut crate::AppHost, surface: &mut skia_safe::Surface, target: &ClickTarget) -> Rect {
        app.island.select_tab(if *target == ClickTarget::ShelfClear { 1 } else { 2 });
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        step_ms(app, surface, 250);
        app.island.buttons.iter().find(|button| button.target == *target).unwrap().hit.bounds()
    }

    #[test]
    fn resting_shelf_draws_glyphs_without_tiles_and_keeps_selection_feedback() {
        let (mut app, mut surface) = test_host();
        app.shelf.entries = vec![crate::file_shelf_store::FileShelfEntry {
            path: "sample.txt".into(), name: "sample.txt".into(), ext: "TXT".into(),
            size: 20, is_dir: false, available: true, selected: false, modified: None,
        }];
        let toolbar = Rect::from_wh(500.0, 36.0);
        let body = Rect::from_xywh(0.0, 40.0, 500.0, 120.0);
        for selected in [false, true] {
            app.shelf.entries[0].selected = selected;
            surface.canvas().clear(Color::TRANSPARENT);
            app.island.render_tab_shelf(surface.canvas(), toolbar, body, &app.shelf, false);
            let pixels = surface.peek_pixels().unwrap();
            let alpha = |x, y| pixels.get_color((x, y)).a();
            assert_eq!(alpha(7, 50) > 0, selected, "only selection should fill a resting row");
            if !selected {
                assert_eq!(alpha(52, 49), 0, "no second surface behind the file");
                assert!((54..74).any(|y| (40..64).any(|x| alpha(x, y) > 0)), "keep the fallback glyph");
            }
        }
    }

    #[test]
    fn resting_downloads_draw_the_status_without_an_icon_well_or_row_box() {
        let (mut app, mut surface) = test_host();
        app.downloads.seed_preview_sample();
        surface.canvas().clear(Color::TRANSPARENT);
        app.island.render_download_card(surface.canvas(), Rect::from_wh(444.0, 268.0), &app.downloads, false);
        let pixels = surface.peek_pixels().unwrap();
        let alpha = |x, y| pixels.get_color((x, y)).a();
        assert_eq!(alpha(21, 80), 0, "resting download background");
        assert_eq!(alpha(42, 67), 0, "no disk behind the status glyph");
        assert!((70..90).any(|y| (31..53).any(|x| alpha(x, y) > 0)), "keep the transfer glyph");
    }

    #[test]
    fn shelf_checkbox_has_its_own_contact_and_leaves_the_file_icon_draggable() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        app.store.cfg.liquid_controls = true;
        open_clear_tab(&mut app, &mut surface, &ClickTarget::ShelfClear);
        let row = hit_rect(&app, ClickTarget::ShelfRow(0));
        let check = hit_rect(&app, ClickTarget::ShelfToggle(0));
        assert_ne!(app.island.hit_test_buttons(row.left + 0.25, row.top + 0.25),
            Some(ClickTarget::ShelfRow(0)), "the transparent corner cannot open the file");
        assert_eq!(app.island.hit_test_buttons(row.center_x(), row.center_y()), Some(ClickTarget::ShelfRow(0)));
        let (x, y) = (check.center_x(), check.center_y());
        app.on_island_input(InputEvent::MouseDown(x, y));
        assert!(app.island.todo.checkbox_press_animating());
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert_eq!(app.shelf.selected_count(), 1);
        // A drag which ends over the same checkbox must not undo the selection.
        app.on_island_input(InputEvent::MouseDown(x, y));
        app.on_island_input(InputEvent::MouseMove(x + 20.0, y));
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert_eq!(app.shelf.selected_count(), 1);
        app.on_island_input(InputEvent::MouseDown(row.left + 44.0, y));
        assert!(app.island.shelf_press.is_some(), "the file icon starts a file drag");
        app.on_island_input(InputEvent::PointerCaptureLost);
        assert_eq!(app.shelf.selected_count(), 1);
    }

    #[test]
    fn shelf_actions_capture_the_drag_and_release_outside_without_acting() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        app.store.cfg.liquid_controls = true;
        open_clear_tab(&mut app, &mut surface, &ClickTarget::ShelfClear);
        let row = hit_rect(&app, ClickTarget::ShelfRow(0));
        for target in [ClickTarget::ShelfRemove(0), ClickTarget::ShelfCopyOne(0),
            ClickTarget::ShelfReveal(0), ClickTarget::ShelfCopyPath(0), ClickTarget::ShelfClear,
            ClickTarget::ShelfClearSelection] {
            if target == ClickTarget::ShelfClearSelection {
                let check = hit_rect(&app, ClickTarget::ShelfToggle(0));
                click_at(&mut app, check.center_x(), check.center_y());
            }
            app.on_island_input(InputEvent::MouseMove(row.center_x(), row.center_y()));
            step_frame(&mut app, &mut surface, 0.016);
            let action = hit_rect(&app, target.clone());
            app.on_island_input(InputEvent::MouseDown(action.center_x(), action.center_y()));
            assert!(app.island.liquid.captured(), "{target:?} must respond to pull");
            app.on_island_input(InputEvent::MouseMove(row.center_x(), row.bottom + 26.0));
            step_ms(&mut app, &mut surface, 80);
            assert_eq!(hit_rect(&app, target.clone()), action);
            app.on_island_input(InputEvent::MouseUp(row.center_x(), row.bottom + 26.0));
            assert!(!app.island.wants_pointer_capture());
            assert_eq!(app.shelf.entries.len(), 1);
            assert!(app.shelf.status_msg.is_empty());
        }
        assert_eq!(app.shelf.selected_count(), 1);
    }

    #[test]
    fn clipboard_row_actions_survive_drag_off_row_and_window_until_release_or_cancel() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        app.store.cfg.liquid_controls = true;
        let row = open_clear_tab(&mut app, &mut surface, &ClickTarget::ClipRowCopy("fixture".into()));
        let delete = ClickTarget::ClipRowDelete("fixture".into());
        for cancel in [false, true] {
            app.on_island_input(InputEvent::MouseMove(row.center_x(), row.center_y()));
            step_frame(&mut app, &mut surface, 0.016);
            let button = hit_rect(&app, delete.clone());
            app.island.workspace_opened_by_hover = true;
            app.on_island_input(InputEvent::MouseDown(button.center_x(), button.center_y()));
            assert!(app.island.liquid.captured());
            app.on_island_input(InputEvent::MouseMove(row.right + 40.0, row.bottom + 10.0));
            step_frame(&mut app, &mut surface, 0.016);
            assert_eq!(hit_rect(&app, delete.clone()), button);
            app.on_island_input(InputEvent::MouseLeave);
            step_ms(&mut app, &mut surface, 350);
            assert_eq!(app.island.mode, IslandMode::Workspace);
            assert_eq!(hit_rect(&app, delete.clone()), button);
            app.on_island_input(if cancel { InputEvent::PointerCaptureLost } else {
                InputEvent::MouseUp(row.right + 40.0, row.bottom + 10.0)
            });
            step_frame(&mut app, &mut surface, 0.016);
            assert!(!app.island.wants_pointer_capture());
            assert!(!app.island.buttons.iter().any(|b| b.target == delete));
            assert_eq!(app.clipboard.items.len(), 1);
        }
    }

    #[test]
    fn press_hold_short_release_rolls_back_and_shows_page_hint() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        let target = ClickTarget::ShelfClear;
        let rect = open_clear_tab(&mut app, &mut surface, &target);
        let (x, y) = (rect.center_x(), rect.center_y());
        app.on_island_input(InputEvent::MouseDown(x, y));
        step_ms(&mut app, &mut surface, 340);
        let before = app.island.clear_hold.frame(&target, false).unwrap().progress;
        assert!(before > 0.0 && before < 1.0);
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert!(!app.island.wants_pointer_capture());
        assert_eq!(&app.shelf.status_msg, SHELF_CLEAR_HINT);
        assert!((1.8..=2.0).contains(&app.shelf.status_ttl));
        step_ms(&mut app, &mut surface, 60);
        let retreat = app.island.clear_hold.frame(&target, false).unwrap().progress;
        assert!(retreat > 0.0 && retreat < before);
        step_ms(&mut app, &mut surface, 700);
        assert!(app.island.clear_hold.frame(&target, false).is_none());
        assert_eq!(app.shelf.entries.len(), 1);
    }

    #[test]
    fn press_hold_sliding_out_of_circle_cancels_even_after_reentry() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        let target = ClickTarget::ShelfClear;
        let rect = open_clear_tab(&mut app, &mut surface, &target);
        let (x, y) = (rect.center_x(), rect.center_y());
        app.on_island_input(InputEvent::MouseDown(x, y));
        step_ms(&mut app, &mut surface, 320);
        app.on_island_input(InputEvent::MouseMove(rect.left + 1.0, rect.top + 1.0));
        assert!(!app.island.clear_hold_active());
        app.on_island_input(InputEvent::MouseMove(x, y));
        step_ms(&mut app, &mut surface, 720);
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert_eq!(app.shelf.entries.len(), 1);
        assert!(app.shelf.status_msg.is_empty());
    }

    #[test]
    fn press_hold_cancels_on_capture_loss_blur_and_leave() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        let target = ClickTarget::ShelfClear;
        for event in [InputEvent::PointerCaptureLost, InputEvent::WindowBlur, InputEvent::MouseLeave] {
            let rect = open_clear_tab(&mut app, &mut surface, &target);
            let (x, y) = (rect.center_x(), rect.center_y());
            app.on_island_input(InputEvent::MouseDown(x, y));
            step_ms(&mut app, &mut surface, 600);
            app.on_island_input(event);
            assert!(!app.island.clear_hold_active());
            assert!(!app.island.wants_pointer_capture());
            step_ms(&mut app, &mut surface, 220);
            assert_eq!(app.shelf.entries.len(), 1);
            assert!(app.shelf.status_msg.is_empty());
        }
    }

    #[test]
    fn press_hold_confirms_once_and_preserves_original_file() {
        let (mut app, mut surface) = test_host();
        let fixture = ClearFixture::new(&mut app);
        let target = ClickTarget::ShelfClear;
        app.sync_reduced_motion(true);
        let rect = open_clear_tab(&mut app, &mut surface, &target);
        let (x, y) = (rect.center_x(), rect.center_y());
        app.on_island_input(InputEvent::MouseDown(x, y));
        step_frame(&mut app, &mut surface, 0.016);
        step_ms(&mut app, &mut surface, 675);
        let entry = app.shelf.entries.first().cloned();
        let frame = app.island.clear_hold.frame(&target, true).unwrap();
        assert!(frame.progress < 1.0);
        assert_eq!(frame.scale, 1.0);
        step_ms(&mut app, &mut surface, 10);
        let frame = app.island.clear_hold.frame(&target, true).unwrap();
        assert_eq!(frame.progress, 1.0);
        assert!(frame.completed);
        assert_ne!(app.island.hit_test_buttons(x, y), Some(target.clone()));
        assert!(app.shelf.entries.is_empty());
        assert_eq!(app.shelf.status_msg, "已清空暂存列表（原文件保留）");
        assert_eq!(std::fs::read_to_string(fixture.0.join("original.txt")).unwrap(), "fixture");
        app.shelf.entries.push(entry.unwrap());
        step_ms(&mut app, &mut surface, 240);
        assert!(app.island.clear_hold.frame(&target, true).is_none());
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert_eq!(app.shelf.entries.len(), 1);
    }

    #[test]
    fn clipboard_search_expands_on_click_and_collapses_on_close() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        let btn = open_clear_tab(&mut app, &mut surface, &ClickTarget::ClipSearchBox);
        assert!((btn.width() - 32.0).abs() < 1.0, "idle search should be a compact 32x32 circle");
        app.on_island_input(InputEvent::MouseDown(btn.center_x(), btn.center_y()));
        app.on_island_input(InputEvent::MouseUp(btn.center_x(), btn.center_y()));
        step_ms(&mut app, &mut surface, 380);
        assert!(app.island.clip_search_focused);
        assert!(app.island.clip_search_rect.width() > 160.0, "search pill should expand liquidly on click");
        app.on_island_input(InputEvent::TextInput("abc".into()));
        assert_eq!(app.island.clip_query, "abc");
        let close = app.island.buttons.iter().find(|b| b.target == ClickTarget::ClipClearQuery).unwrap().hit.bounds();
        // First click clears query while keeping search open.
        app.on_island_input(InputEvent::MouseDown(close.center_x(), close.center_y()));
        app.on_island_input(InputEvent::MouseUp(close.center_x(), close.center_y()));
        assert!(app.island.clip_query.is_empty());
        assert!(app.island.clip_search_focused);
        // Second click collapses search smoothly back into the 32x32 circle.
        app.on_island_input(InputEvent::MouseDown(close.center_x(), close.center_y()));
        app.on_island_input(InputEvent::MouseUp(close.center_x(), close.center_y()));
        assert!(!app.island.clip_search_focused);
        step_ms(&mut app, &mut surface, 520);
        assert!(app.island.clip_search_rect.width() <= 36.0, "search pill should collapse back to circle");
    }

    #[test]
    fn clipboard_clear_slide_to_confirm_requires_threshold_and_clears_once() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        let btn = open_clear_tab(&mut app, &mut surface, &ClickTarget::ClipClearAll);
        // Click trash icon to expand Slide-to-Confirm rail.
        app.on_island_input(InputEvent::MouseDown(btn.center_x(), btn.center_y()));
        app.on_island_input(InputEvent::MouseUp(btn.center_x(), btn.center_y()));
        step_ms(&mut app, &mut surface, 420);
        assert!(app.island.clip_clear_slide.armed());
        let rail = app.island.clip_clear_slide.rail_rect();
        assert!(rail.width() >= 200.0);
        let thumb_x = rail.left + rail.height() * 0.5;
        let thumb_y = rail.center_y();
        click_at(&mut app, rail.right - 12.0, thumb_y);
        assert_eq!(app.island.mode, IslandMode::Workspace);
        assert!(app.island.clip_clear_slide.armed());

        // Partial drag (< 90%) must rebound without clearing.
        app.on_island_input(InputEvent::MouseDown(thumb_x, thumb_y));
        assert!(app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseMove(rail.left + rail.width() * 0.5, thumb_y));
        step_ms(&mut app, &mut surface, 80);
        app.on_island_input(InputEvent::MouseUp(rail.left + rail.width() * 0.5, thumb_y));
        step_ms(&mut app, &mut surface, 240);
        assert_eq!(app.clipboard.items.len(), 1);
        // Full drag (>= 90%) commits once and empties clipboard.
        app.on_island_input(InputEvent::MouseDown(thumb_x, thumb_y));
        app.on_island_input(InputEvent::MouseMove(rail.right - 8.0, thumb_y));
        step_ms(&mut app, &mut surface, 120);
        app.on_island_input(InputEvent::MouseUp(rail.right - 8.0, thumb_y));
        step_ms(&mut app, &mut surface, 320);
        assert!(app.clipboard.items.is_empty());
        assert_eq!(app.clipboard.status_msg, "已清空历史记录");
        // Smoothly auto-retracts back to idle after completion pulse.
        step_ms(&mut app, &mut surface, 1800);
        assert!(!app.island.clip_clear_slide.armed());
    }

    fn make_test_clip_png(dir: &std::path::Path, name: &str, w: i32, h: i32) -> (String, usize) {
        let img_dir = dir.join("clipboard-images");
        std::fs::create_dir_all(&img_dir).unwrap();
        let path = img_dir.join(name);
        let mut surf = surfaces::raster_n32_premul((w, h)).unwrap();
        let c = surf.canvas();
        // 渲染一张带层次感的深蓝渐变光晕与极简窗口卡片，用于真实测试图片解码与视觉预览。
        c.clear(Color::from_rgb(28, 52, 92));
        let mut band = Paint::default();
        band.set_anti_alias(true).set_color(Color::from_argb(140, 66, 134, 212));
        c.draw_circle((w as f32 * 0.85, h as f32 * 0.85), (w.max(h) as f32) * 0.65, &band);
        band.set_color(Color::from_argb(95, 132, 206, 245));
        c.draw_circle((w as f32 * 0.22, h as f32 * 0.18), (w.max(h) as f32) * 0.42, &band);

        let mut glow = Paint::default();
        glow.set_anti_alias(true).set_color(Color::from_argb(85, 255, 255, 255));
        c.draw_circle((w as f32 * 0.72, h as f32 * 0.28), (w.min(h) as f32) * 0.22, &glow);

        let card = Rect::from_xywh(
            w as f32 * 0.14,
            h as f32 * 0.24,
            w as f32 * 0.72,
            h as f32 * 0.54,
        );
        let mut card_p = Paint::default();
        card_p.set_anti_alias(true).set_color(Color::from_argb(190, 18, 26, 40));
        c.draw_round_rect(card, 18.0, 18.0, &card_p);

        let mut bar_p = Paint::default();
        bar_p.set_anti_alias(true).set_color(Color::from_argb(220, 90, 184, 255));
        c.draw_round_rect(
            Rect::from_xywh(card.left + 22.0, card.top + 26.0, card.width() * 0.42, 16.0),
            8.0,
            8.0,
            &bar_p,
        );
        bar_p.set_color(Color::from_argb(150, 235, 242, 252));
        c.draw_round_rect(
            Rect::from_xywh(card.left + 22.0, card.top + 56.0, card.width() * 0.68, 12.0),
            6.0,
            6.0,
            &bar_p,
        );
        c.draw_round_rect(
            Rect::from_xywh(card.left + 22.0, card.top + 80.0, card.width() * 0.54, 12.0),
            6.0,
            6.0,
            &bar_p,
        );

        let data = surf
            .image_snapshot()
            .encode(None, skia_safe::EncodedImageFormat::PNG, None)
            .unwrap();
        let bytes = data.as_bytes().len();
        std::fs::write(&path, data.as_bytes()).unwrap();
        (path.to_string_lossy().into_owned(), bytes)
    }

    #[test]
    fn clipboard_copy_keeps_order_and_row_position_without_layout_jump() {
        let (mut app, mut surface) = test_host();
        let fixture = ClearFixture::new(&mut app);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let (img_path, img_bytes) = make_test_clip_png(&fixture.0, "preview-sample.png", 640, 400);
        app.clipboard.items = vec![
            ClipboardItem {
                id: "item0".into(),
                kind: "text".into(),
                text: "https://www.bilibili.com/video/BV1t4TrzhELC/?spm_id_from=333.1007.tianma.1-1-1.click".into(),
                files: Vec::new(),
                image_path: String::new(),
                image_width: 0,
                image_height: 0,
                created_at: now - 15_000,
                last_copied_at: now - 15_000,
                bytes: 84,
            },
            ClipboardItem {
                id: "item_img".into(),
                kind: "image".into(),
                text: "截图 640 × 400".into(),
                files: Vec::new(),
                image_path: img_path,
                image_width: 640,
                image_height: 400,
                created_at: now - 180_000,
                last_copied_at: now - 180_000,
                bytes: img_bytes,
            },
            ClipboardItem {
                id: "item2".into(),
                kind: "text".into(),
                text: "fn main() {\n    println!(\"hello clipboard\");\n}\n// 多行代码片段，测试展开全文与局部拖选复制".into(),
                files: Vec::new(),
                image_path: String::new(),
                image_width: 0,
                image_height: 0,
                created_at: now - 14_400_000,
                last_copied_at: now - 14_400_000,
                bytes: 112,
            },
            ClipboardItem {
                id: "item3".into(),
                kind: "files".into(),
                text: "design-spec.pdf · preview.png".into(),
                files: vec!["C:\\Temp\\design-spec.pdf".into(), "C:\\Temp\\preview.png".into()],
                image_path: String::new(),
                image_width: 0,
                image_height: 0,
                created_at: now - 21_600_000,
                last_copied_at: now - 21_600_000,
                bytes: 29,
            },
        ];
        app.store.cfg.liquid_controls = true;
        app.island.select_tab(2);
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        step_ms(&mut app, &mut surface, 200);

        let row0_before = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("item0".into()))
            .unwrap().hit.bounds();
        let row1_before = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("item_img".into()))
            .unwrap().hit.bounds();

        // Hover row 1 and verify liquid row actions appear and use native liquid capture.
        app.on_island_input(InputEvent::MouseMove(row1_before.left + 120.0, row1_before.center_y()));
        step_frame(&mut app, &mut surface, 0.016);
        let copy_btn = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopyBtn("item_img".into()))
            .expect("explicit liquid copy button on hovered row")
            .hit.bounds();
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipRowPaste("item_img".into())));
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipRowDelete("item_img".into())));

        // Press and click liquid copy button on row 1: order and Y positions must NOT jump.
        app.on_island_input(InputEvent::MouseDown(copy_btn.center_x(), copy_btn.center_y()));
        assert!(app.island.liquid.captured(), "row action buttons should use native liquid glass controls");
        app.on_island_input(InputEvent::MouseUp(copy_btn.center_x(), copy_btn.center_y()));
        step_frame(&mut app, &mut surface, 0.016);

        assert_eq!(app.clipboard.items[0].id, "item0", "copying row 1 must not yank it to row 0");
        assert_eq!(app.clipboard.items[1].id, "item_img");
        assert_eq!(app.clipboard.status_msg, "已复制图片到剪贴板");
        assert_eq!(app.island.clip_copied_feedback.as_ref().map(|(id, _)| id.as_str()), Some("item_img"));

        let row0_after = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("item0".into()))
            .unwrap().hit.bounds();
        let row1_after = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("item_img".into()))
            .unwrap().hit.bounds();
        assert!((row0_after.top - row0_before.top).abs() < 0.01, "status toast must not shift list down");
        assert!((row1_after.top - row1_before.top).abs() < 0.01, "row 1 must stay anchored under cursor");

        // Optional visual capture when CIALLO_CLIPBOARD_VISUAL_DIR is provided.
        if let Ok(dir) = std::env::var("CIALLO_CLIPBOARD_VISUAL_DIR") {
            let out = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&out);
            let save_png = |app: &mut crate::AppHost, name: &str| {
                let scale = 2.0_f32;
                let w = 620;
                let h = 456;
                let mut surf = surfaces::raster_n32_premul((w * 2, h * 2)).unwrap();
                let c = surf.canvas();
                c.clear(if app.store.cfg.shell_material() == crate::config::ShellMaterial::Legacy {
                    Color::from_rgb(208, 222, 238)
                } else {
                    Color::from_rgb(34, 40, 50)
                });
                c.save();
                c.scale((scale, scale));
                c.translate((-(CENTER_X - 310.0), 16.0));
                app.render_island(c, scale);
                c.restore();
                if let Some(data) = surf.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, None) {
                    let _ = std::fs::write(out.join(name), data.as_bytes());
                }
            };

            // 1. DarkGlass frameless list + hover row 0 liquid buttons + row 1 thumbnail & copied state.
            app.store.cfg.set_shell_material(ShellMaterial::DarkGlass);
            app.store.cfg.liquid_controls = true;
            app.on_island_input(InputEvent::MouseMove(row0_before.left + 100.0, row0_before.center_y()));
            step_frame(&mut app, &mut surface, 0.016);
            save_png(&mut app, "01-darkglass-hover-liquid.png");

            // 2. DarkGlass expanded item 2 with live partial text selection + blue "复制选中" liquid button.
            app.island.clip_copied_feedback = None;
            app.clipboard.status_msg.clear();
            app.island.clip_expanded_id = Some("item2".into());
            step_frame(&mut app, &mut surface, 0.016);
            let row2_top = row1_before.bottom;
            app.on_island_input(InputEvent::MouseDown(row0_before.left + 86.0, row2_top + 66.0));
            app.on_island_input(InputEvent::MouseMove(row0_before.left + 250.0, row2_top + 66.0));
            app.on_island_input(InputEvent::MouseUp(row0_before.left + 250.0, row2_top + 66.0));
            step_frame(&mut app, &mut surface, 0.016);
            save_png(&mut app, "02-darkglass-expanded-select.png");

            // 3. DarkGlass in-island Quick Look image preview.
            app.island.clip_expanded_id = None;
            app.island.clip_select_view.clear();
            let main_w = app.store.main_island_width_dip();
            app.island.open_clip_image_preview(Some("item_img".into()), main_w);
            step_ms(&mut app, &mut surface, 380);
            save_png(&mut app, "03-darkglass-quicklook.png");
            app.island.open_clip_image_preview(None, main_w);
            step_ms(&mut app, &mut surface, 380);

            // 4. DarkGlass search pill expanded.
            app.island.clip_search_focused = true;
            app.island.clip_query = "http".into();
            step_ms(&mut app, &mut surface, 360);
            save_png(&mut app, "04-darkglass-search.png");

            // 5. Legacy light glass with expanded selection + image thumbnail.
            app.island.clip_search_focused = false;
            app.island.clip_query.clear();
            step_ms(&mut app, &mut surface, 360);
            app.store.cfg.set_shell_material(ShellMaterial::Legacy);
            app.island.clip_expanded_id = Some("item2".into());
            step_frame(&mut app, &mut surface, 0.016);
            app.on_island_input(InputEvent::MouseDown(row0_before.left + 86.0, row2_top + 66.0));
            app.on_island_input(InputEvent::MouseMove(row0_before.left + 240.0, row2_top + 66.0));
            app.on_island_input(InputEvent::MouseUp(row0_before.left + 240.0, row2_top + 66.0));
            app.on_island_input(InputEvent::MouseMove(row0_before.left + 100.0, row0_before.center_y()));
            step_frame(&mut app, &mut surface, 0.016);
            save_png(&mut app, "05-liquidglass.png");

            // 6. Plain dark material.
            app.island.clip_expanded_id = None;
            app.island.clip_select_view.clear();
            app.store.cfg.set_shell_material(ShellMaterial::Plain);
            app.on_island_input(InputEvent::MouseMove(row0_before.left + 100.0, row0_before.center_y()));
            step_frame(&mut app, &mut surface, 0.016);
            save_png(&mut app, "06-plain.png");

            // Restore state for post-expiration assertions.
            app.store.cfg.set_shell_material(ShellMaterial::DarkGlass);
            app.clipboard.copy_by_id("item_img");
            app.island.clip_copied_feedback = Some(("item_img".into(), 1.5));
            step_frame(&mut app, &mut surface, 0.016);
        }

        // After feedback expires, row positions STILL stay anchored with zero jump.
        step_ms(&mut app, &mut surface, 2000);
        assert!(app.clipboard.status_msg.is_empty());
        assert!(app.island.clip_copied_feedback.is_none());
        let row0_expired = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("item0".into()))
            .unwrap().hit.bounds();
        assert!((row0_expired.top - row0_before.top).abs() < 0.01, "expiring toast must not jump list");
    }

    #[test]
    fn clipboard_toolbar_blank_opens_settings_and_scroll_clips_row_hits() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        app.clipboard.items = (0..8)
            .map(|i| ClipboardItem {
                id: format!("clip-{i}"),
                kind: "text".into(),
                text: format!("条目 {i} · 用于验证滚动裁剪与工具栏点击隔离"),
                files: Vec::new(),
                image_path: String::new(),
                image_width: 0,
                image_height: 0,
                created_at: 1000 + i as u64,
                last_copied_at: 1000 + i as u64,
                bytes: 32,
            })
            .collect();
        app.island.select_tab(2);
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        step_ms(&mut app, &mut surface, 200);

        // Scroll down and verify clipped row hits never overlap the toolbar.
        let search_btn = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipSearchBox)
            .unwrap().hit.bounds();
        // Each rounded highlight is inset 1.5 DIP from its row. After scrolling,
        // a partially visible row can extend all the way up to the viewport edge.
        let first = hit_rect(&app, ClickTarget::ClipRowCopy("clip-0".into()));
        let list_top = first.top - 1.5;
        let right = first.right + 6.0;
        assert!(list_top >= search_btn.bottom);
        assert_ne!(
            app.island.hit_test_buttons(first.center_x(), list_top + 0.5),
            Some(ClickTarget::ClipRowCopy("clip-0".into()))
        );
        let grip_y = list_top + 16.0;
        app.on_island_input(InputEvent::MouseDown(right, grip_y));
        assert!(app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseMove(right + 120.0, grip_y + 1000.0));
        assert_eq!(app.island.clip_scroll, app.island.clip_scroll_max);
        app.on_island_input(InputEvent::MouseUp(right + 120.0, grip_y));
        assert!(app.island.clip_scroll < 0.01);
        assert!(!app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseDown(right, grip_y));
        app.on_island_input(InputEvent::PointerCaptureLost);
        assert!(!app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseWheel(-2.0));
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.clip_scroll > 0.0);
        assert!(!matches!(
            app.island.hit_test_buttons(first.center_x(), list_top - 0.5),
            Some(ClickTarget::ClipRowCopy(_))
        ));
        for b in &app.island.buttons {
            if matches!(
                b.target,
                ClickTarget::ClipRowCopy(_)
                    | ClickTarget::ClipRowCopyBtn(_)
                    | ClickTarget::ClipRowPaste(_)
                    | ClickTarget::ClipRowExpand(_)
                    | ClickTarget::ClipRowDelete(_)
                    | ClickTarget::ClipRowImage(_)
            ) {
                assert!(b.hit.bounds().top >= list_top - 0.1, "scrolled row hit leaked above list_rect");
            }
        }
        // Toolbar search button must remain clickable while list is scrolled.
        assert_eq!(
            app.island.hit_test_buttons(search_btn.center_x(), search_btn.center_y()),
            Some(ClickTarget::ClipSearchBox)
        );

        let record = hit_rect(&app, ClickTarget::ClipToggleRecord);
        let before = app.clipboard.enabled;
        click_at(&mut app, record.center_x(), record.center_y());
        assert_ne!(app.clipboard.enabled, before);
        assert_eq!(app.island.mode, IslandMode::Workspace);
        let blank = (search_btn.left - 16.0, search_btn.center_y());
        app.on_island_input(InputEvent::MouseMove(blank.0, blank.1));
        assert!(app.island.cursor_is_hand());
        click_at(&mut app, blank.0, blank.1);
        assert_eq!(app.island.mode, IslandMode::Settings);
    }

    #[test]
    fn shelf_toolbar_blank_opens_settings_after_selection_drag_and_tab_switch() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        open_clear_tab(&mut app, &mut surface, &ClickTarget::ShelfClear);

        let toggle = hit_rect(&app, ClickTarget::ShelfToggle(0));
        click_at(&mut app, toggle.center_x(), toggle.center_y());
        assert_eq!(app.shelf.selected_count(), 1);
        step_frame(&mut app, &mut surface, 0.016);
        let cancel = hit_rect(&app, ClickTarget::ShelfClearSelection);
        click_at(&mut app, cancel.center_x(), cancel.center_y());
        assert_eq!(app.shelf.selected_count(), 0);
        let refresh = hit_rect(&app, ClickTarget::ShelfRefresh);
        click_at(&mut app, refresh.center_x(), refresh.center_y());
        assert_eq!(app.shelf.status_msg, "已刷新文件状态");
        step_frame(&mut app, &mut surface, 0.016);

        let add = hit_rect(&app, ClickTarget::ShelfAddFiles);
        let blank = (add.left - 10.0, add.center_y());
        let row = hit_rect(&app, ClickTarget::ShelfRow(0));
        app.on_island_input(InputEvent::MouseDown(row.center_x(), row.center_y()));
        assert!(app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseMove(blank.0, blank.1));
        app.on_island_input(InputEvent::MouseUp(blank.0, blank.1));
        assert_eq!(app.island.mode, IslandMode::Workspace);

        let clipboard_tab = hit_rect(&app, ClickTarget::WorkspaceTab(2));
        click_at(&mut app, clipboard_tab.center_x(), clipboard_tab.center_y());
        assert_eq!(app.island.active_tab, 2);
        step_frame(&mut app, &mut surface, 0.016);
        // Page controls are moving. Releasing on the incoming toolbar cannot open Settings.
        click_at(&mut app, blank.0, blank.1);
        assert_eq!(app.island.mode, IslandMode::Workspace);
        let shelf_tab = hit_rect(&app, ClickTarget::WorkspaceTab(1));
        click_at(&mut app, shelf_tab.center_x(), shelf_tab.center_y());
        assert_eq!(app.island.active_tab, 1);
        step_ms(&mut app, &mut surface, 500);
        app.on_island_input(InputEvent::MouseMove(blank.0, blank.1));
        assert!(app.island.cursor_is_hand());
        click_at(&mut app, blank.0, blank.1);
        assert_eq!(app.island.mode, IslandMode::Settings);
    }

    #[test]
    fn empty_clipboard_and_shelf_keep_disabled_trash_and_body_inert() {
        for tab in [1, 2] {
            let (mut app, mut surface) = test_host();
            let _fixture = ClearFixture::new(&mut app);
            app.shelf.entries.clear();
            app.clipboard.items.clear();
            app.island.select_tab(tab);
            app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
            step_frame(&mut app, &mut surface, 0.016);
            let trash = hit_rect(&app, ClickTarget::PassiveToolbarControl);
            app.on_island_input(InputEvent::MouseMove(trash.center_x(), trash.center_y()));
            assert!(!app.island.cursor_is_hand());
            click_at(&mut app, trash.center_x(), trash.center_y());
            let body = app.island.main_shell_rect;
            click_at(&mut app, body.center_x(), body.center_y());
            assert_eq!(app.island.mode, IslandMode::Workspace);
        }
    }

    #[test]
    fn clipboard_expand_selective_copy_and_keyboard_navigation_work_cleanly() {
        let (mut app, mut surface) = test_host();
        let _fixture = ClearFixture::new(&mut app);
        app.clipboard.items = (0..7)
            .map(|i| ClipboardItem {
                id: format!("k-{i}"),
                kind: "text".into(),
                text: format!("第 {i} 条长文本内容，包含 alpha-beta-gamma 关键词与多段描述，用于测试展开全文、局部拖选复制与键盘上下键自动滚动。"),
                files: Vec::new(),
                image_path: String::new(),
                image_width: 0,
                image_height: 0,
                created_at: 1000 + i as u64,
                last_copied_at: 1000 + i as u64,
                bytes: 120,
            })
            .collect();
        app.island.select_tab(2);
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        step_ms(&mut app, &mut surface, 200);

        let r0 = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("k-0".into()))
            .unwrap().hit.bounds();
        let r1_before = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("k-1".into()))
            .unwrap().hit.bounds();

        // Hover row 0 and expand it.
        app.on_island_input(InputEvent::MouseMove(r0.left + 60.0, r0.center_y()));
        step_frame(&mut app, &mut surface, 0.016);
        let exp = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowExpand("k-0".into()))
            .unwrap().hit.bounds();
        app.on_island_input(InputEvent::MouseDown(exp.center_x(), exp.center_y()));
        app.on_island_input(InputEvent::MouseUp(exp.center_x(), exp.center_y()));
        step_frame(&mut app, &mut surface, 0.016);

        assert_eq!(app.island.clip_expanded_id.as_deref(), Some("k-0"));
        assert!(
            !app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipRowCopy("k-0".into())),
            "expanded row body should yield pointer events to SelectableText"
        );
        let r1_expanded = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("k-1".into()))
            .unwrap().hit.bounds();
        assert!(r1_expanded.top > r1_before.top + 20.0, "expanded row should grow and push row 1 down");

        // Drag-select a substring inside the expanded body, then click liquid "复制选中".
        let sel_y = r0.top + 52.0;
        app.on_island_input(InputEvent::MouseDown(r0.left + 64.0, sel_y));
        assert!(app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseMove(r0.left + 210.0, sel_y));
        app.on_island_input(InputEvent::MouseUp(r0.left + 210.0, sel_y));
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.clip_select_view.has_selection(), "dragging expanded text should create a selection");
        let chosen = app.island.clip_select_view.selected_text().unwrap().to_string();
        assert!(!chosen.is_empty());
        assert!(chosen.len() < app.clipboard.items[0].text.len());

        let copy_sel_btn = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopyBtn("k-0".into()))
            .unwrap().hit.bounds();
        app.on_island_input(InputEvent::MouseDown(copy_sel_btn.center_x(), copy_sel_btn.center_y()));
        assert!(app.island.clip_select_view.has_selection(), "pressing copy button must preserve text selection");
        app.on_island_input(InputEvent::MouseUp(copy_sel_btn.center_x(), copy_sel_btn.center_y()));
        step_frame(&mut app, &mut surface, 0.016);
        assert!(
            app.clipboard.status_msg.contains("已复制选中内容"),
            "unexpected status: {}",
            app.clipboard.status_msg
        );
        assert_eq!(app.clipboard.items.len(), 7, "partial copy must not duplicate history rows");

        // Collapse row 0 back and verify layout & selection reset.
        let col = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowExpand("k-0".into()))
            .unwrap().hit.bounds();
        app.on_island_input(InputEvent::MouseDown(col.center_x(), col.center_y()));
        app.on_island_input(InputEvent::MouseUp(col.center_x(), col.center_y()));
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.clip_expanded_id.is_none());
        assert!(!app.island.clip_select_view.has_selection());
        let r1_collapsed = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("k-1".into()))
            .unwrap().hit.bounds();
        assert!((r1_collapsed.top - r1_before.top).abs() < 0.5);

        // Keyboard ArrowDown navigates past viewport and scrolls automatically; Enter copies in place.
        for _ in 0..6 {
            app.on_island_input(InputEvent::KeyArrowDown);
            step_frame(&mut app, &mut surface, 0.016);
        }
        assert!(app.island.clip_kbd_active);
        assert_eq!(app.island.clip_selected_idx, 6);
        assert!(app.island.clip_scroll > 0.0, "keyboard selection should auto-scroll into view");
        app.on_island_input(InputEvent::KeyEnter);
        assert_eq!(app.island.clip_copied_feedback.as_ref().map(|(id, _)| id.as_str()), Some("k-6"));
        assert_eq!(app.clipboard.items[6].id, "k-6");
    }

    #[test]
    fn clipboard_image_thumbnail_double_click_opens_in_island_quicklook() {
        let (mut app, mut surface) = test_host();
        let fixture = ClearFixture::new(&mut app);
        let (img_path, img_bytes) = make_test_clip_png(&fixture.0, "quicklook.png", 480, 300);
        app.clipboard.items = vec![ClipboardItem {
            id: "img-0".into(),
            kind: "image".into(),
            text: "截图 480 × 300".into(),
            files: Vec::new(),
            image_path: img_path,
            image_width: 480,
            image_height: 300,
            created_at: 2000,
            last_copied_at: 2000,
            bytes: img_bytes,
        }];
        app.island.select_tab(2);
        app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        step_ms(&mut app, &mut surface, 200);

        let thumb = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowImage("img-0".into()))
            .expect("image row should expose clickable left thumbnail")
            .hit.bounds();

        // First click on thumbnail must NOT copy or flash "已复制" (prevents accidental copy during double-click).
        app.on_island_input(InputEvent::MouseDown(thumb.center_x(), thumb.center_y()));
        app.on_island_input(InputEvent::MouseUp(thumb.center_x(), thumb.center_y()));
        // Queue both clicks within the real input double-click window, independent of raster cost.
        assert!(app.island.clip_thumb_last_click.as_ref().is_some_and(|(id, _)| id == "img-0"));
        assert!(app.island.clip_image_preview.is_none());
        assert!(app.island.clip_copied_feedback.is_none(), "thumbnail first click must not trigger copied feedback");
        assert!(app.clipboard.status_msg.is_empty(), "thumbnail first click must not flash top copied toast");

        // Second quick click (double-click) opens lightweight in-island Quick Look cleanly.
        app.on_island_input(InputEvent::MouseDown(thumb.center_x(), thumb.center_y()));
        app.on_island_input(InputEvent::MouseUp(thumb.center_x(), thumb.center_y()));
        step_ms(&mut app, &mut surface, 360);
        assert_eq!(app.island.clip_image_preview.as_deref(), Some("img-0"));
        assert!(app.island.clip_copied_feedback.is_none());
        assert!(app.clipboard.status_msg.is_empty());
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipImageBack));
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipImageCopy("img-0".into())));
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipImageOpenExternal("img-0".into())));
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipImageCanvas("img-0".into())));
        let detail_header = hit_rect(&app, ClickTarget::ClipImageBack);
        click_at(&mut app, detail_header.right + 45.0, detail_header.center_y());
        assert_eq!(app.island.mode, IslandMode::Workspace);
        assert_eq!(app.island.clip_image_preview.as_deref(), Some("img-0"));

        // Esc returns smoothly back to the clipboard list, and clicking the row text area still copies the image.
        app.on_island_input(InputEvent::KeyEscape);
        step_ms(&mut app, &mut surface, 360);
        assert!(app.island.clip_image_preview.is_none());
        assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::ClipRowImage("img-0".into())));
        let row = app.island.buttons.iter()
            .find(|b| b.target == ClickTarget::ClipRowCopy("img-0".into()))
            .unwrap().hit.bounds();
        app.on_island_input(InputEvent::MouseDown(row.left + 120.0, row.center_y()));
        app.on_island_input(InputEvent::MouseUp(row.left + 120.0, row.center_y()));
        step_frame(&mut app, &mut surface, 0.016);
        assert_eq!(app.island.clip_copied_feedback.as_ref().map(|(id, _)| id.as_str()), Some("img-0"));
        assert_eq!(app.clipboard.status_msg, "已复制图片到剪贴板");
    }

    #[test]
    fn global_shortcuts_open_the_main_island_and_focus_clipboard_search() {
        use crate::shortcuts::Action;
        let (mut app, _) = test_host();
        app.store.cfg.hide_in_fullscreen = false;
        app.store.cfg.shortcuts.shortcuts_enabled = false;
        app.on_island_input(InputEvent::GlobalShortcut(Action::Island));
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        app.store.cfg.shortcuts.shortcuts_enabled = true;
        app.on_island_input(InputEvent::GlobalShortcut(Action::Island));
        assert_eq!(app.island.mode, IslandMode::Workspace);
        app.on_island_input(InputEvent::GlobalShortcut(Action::Island));
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        app.on_island_input(InputEvent::GlobalShortcut(Action::Clipboard));
        assert_eq!(app.island.mode, IslandMode::Workspace);
        assert_eq!(app.island.active_tab, 2);
        assert!(app.island.clip_search_focused);
        assert!(app.island.take_notice_focus_request());
    }

    #[test]
    fn greeting_follows_plugin_placement_and_yields_to_music_and_notices() {
        use crate::greeting::{ID, WIDGET};
        let (mut app, mut surface) = test_host();
        let width = app.store.main_island_width_dip();
        app.store.cfg.capsule.members.clear();
        app.store.cfg.hide_in_fullscreen = false;
        app.store.cfg.dnd = true;
        app.store.cfg.plugins.entry(ID.into()).or_default().on = true;
        app.sync_reduced_motion(true);
        step_frame(&mut app, &mut surface, 0.016);
        let empty = app.island.main_shell_rect;
        assert_eq!((empty.width(), empty.height(), empty.top),
            (metrics::EMPTY_ISLAND_W, metrics::EMPTY_ISLAND_H, TOP_Y));
        assert!(app.island.hit_shapes.iter().any(|hit| hit.contains(empty.center_x(), empty.center_y())));

        app.store.cfg.capsule.set_mode(WIDGET, "pin");
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.compact_key == Some(CompactKey::Widget(CompactWidget::Greeting)));
        assert_eq!(app.island.main_shell_rect.width(), width);

        app.mail.seed_preview_otp();
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.compact_key == Some(CompactKey::Notice));
        app.mail.active_otp = None;

        app.live.music.active = true;
        let music_key = app.live.music.player.placement_key();
        app.store.cfg.capsule.set_mode(music_key, "pin");
        app.live.music.compact_hidden = true;
        let layout = |app: &crate::AppHost, seconds| app.island.compact_layout(&app.store, &app.quota, &app.live, seconds, false);
        assert_eq!(layout(&app, 0).single(), Some(CompactWidget::Greeting));
        app.live.music.current_lyric = "当前歌词".into();
        app.live.music.compact_hidden = false;
        assert_eq!(layout(&app, 0).single(), Some(CompactWidget::Music));
        app.store.cfg.capsule.set_mode(WIDGET, "turn");
        let both = layout(&app, 0);
        assert!(both.fixed(CompactWidget::Music) && both.last() == Some(CompactWidget::Greeting));
        app.store.cfg.capsule.set_mode(music_key, "turn");
        app.store.cfg.capsule.spin = 5;
        assert_eq!(layout(&app, 0).single(), Some(CompactWidget::Greeting));
        assert_eq!(layout(&app, 5).single(), Some(CompactWidget::Music));

        app.live.music.active = false;
        app.store.cfg.plugins.get_mut(ID).unwrap().on = false;
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.compact_key == Some(CompactKey::Empty));
        assert_eq!(app.island.main_shell_rect, empty);
    }

    fn agent_receipt_host() -> (crate::AppHost, skia_safe::Surface) {
        let (mut app, surface) = test_host();
        app.store.cfg.hold = 3;
        app.store.cfg.dnd = false;
        app.store.cfg.sound = false;
        app.store.cfg.hide_in_fullscreen = false;
        app.store.cfg.multi_island = true;
        // 使用无桌面进程映射的测试来源，避免真实前台窗口清除回执。
        app.hub.ingest_hook("preview-agent", &serde_json::json!({
            "hook_event_name": "Stop", "session_id": "first-click", "cwd": "C:/Preview/群岛",
            "last_assistant_message": "完成了 **首击测试**。"
        }), None);
        (app, surface)
    }

    #[test]
    fn viewed_side_receipt_exits_on_collapse_without_a_source_jump() {
        let (mut app, mut surface) = agent_receipt_host();
        step_ms(&mut app, &mut surface, 4800);
        let id = "agent:done:first-click";
        let side = app.island.side_rect(id).unwrap();
        app.on_island_input(InputEvent::MouseMove(side.center_x(), side.center_y()));
        step_ms(&mut app, &mut surface, 350);
        assert!(app.engine.get(id).is_some());
        app.on_island_input(InputEvent::MouseDown(side.center_x(), side.center_y()));
        app.on_island_input(InputEvent::MouseUp(side.center_x(), side.center_y()));
        step_ms(&mut app, &mut surface, 650);
        assert_eq!(app.island.mode, IslandMode::ActivityCard);
        assert!(app.engine.get(id).is_some());
        app.on_island_input(InputEvent::KeyEscape);
        step_ms(&mut app, &mut surface, 900);
        assert!(app.engine.get(id).is_none());
        assert!(app.island.side_rect(id).is_none());
        assert!(app.hub.summary().unseen_results.is_empty());
    }

    #[test]
    fn first_press_opens_agent_side_after_its_hover_hit_moves() {
        let (mut app, mut surface) = agent_receipt_host();
        step_ms(&mut app, &mut surface, 4800);
        let side = app.island.side_rect("agent:done:first-click").unwrap();
        app.on_island_input(InputEvent::MouseMove(side.center_x(), side.center_y()));
        step_ms(&mut app, &mut surface, 300);
        let peek = app.island.side_rect("agent:done:first-click").unwrap();
        assert!(peek.height() > side.height());
        let (x, y) = (peek.center_x(), peek.bottom - 7.0);
        assert!(y > side.bottom);
        assert!(app.island.notice_preview_hits().iter().any(|hit| hit.contains(x, y)));
        app.on_island_input(InputEvent::MouseDown(x, y));
        assert!(app.island.wants_pointer_capture());
        app.on_island_input(InputEvent::MouseLeave);
        app.on_island_input(InputEvent::ExternalDrag(true));
        step_ms(&mut app, &mut surface, 350);
        assert_eq!(app.island.side_rect("agent:done:first-click"), Some(peek));
        let epoch = app.engine.get("agent:done:first-click").unwrap().epoch;
        assert!(app.hub.mark_result_seen("first-click", Some(epoch)));
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.engine.get("agent:done:first-click").is_none());
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert_eq!(app.island.mode, IslandMode::ActivityCard);
        assert!(app.island.take_notice_focus_request());
        step_ms(&mut app, &mut surface, 650);
        assert_eq!(app.island.mode, IslandMode::ActivityCard);
        assert!(app.island.side_focus.as_ref().is_some_and(|flight| flight.viewed && !flight.returning));
    }

    #[test]
    fn opens_files_in_a_grouped_receipt_even_with_a_long_reply() {
        let (mut app, mut surface) = agent_receipt_host();
        app.hub.ingest_hook("preview-agent", &serde_json::json!({
            "hook_event_name": "UserPromptSubmit", "session_id": "with-files", "cwd": "C:/Preview/群岛"
        }), None);
        for file in ["a.rs", "b.rs", "c.rs", "d.rs"] {
            app.hub.ingest_hook("preview-agent", &serde_json::json!({
                "hook_event_name":"PostToolUse","session_id":"with-files","tool_name":"Edit","tool_input":{"file_path":file}
            }), None);
        }
        app.hub.ingest_hook("preview-agent", &serde_json::json!({
            "hook_event_name":"Stop","session_id":"with-files","last_assistant_message":"已完成一段工作。\n\n".repeat(40)
        }), None);
        step_ms(&mut app, &mut surface, 5020);
        let side = app.island.side_rect("agent:results").unwrap();
        app.on_island_input(InputEvent::MouseDown(side.center_x(), side.center_y()));
        app.on_island_input(InputEvent::MouseUp(side.center_x(), side.center_y()));
        step_ms(&mut app, &mut surface, 550);
        let row = app.island.buttons.iter().find_map(|button| match &button.target {
            ClickTarget::ViewAgentReceipt(id, _) if id == "with-files" => Some(button.hit.bounds()),
            _ => None,
        }).expect("grouped result row");
        app.on_island_input(InputEvent::MouseDown(row.center_x(), row.center_y()));
        app.on_island_input(InputEvent::MouseUp(row.center_x(), row.center_y()));
        step_ms(&mut app, &mut surface, 550);
        assert_eq!(app.island.notice_agent.as_ref().map(|(id, _)| id.as_str()), Some("with-files"));
        assert!(app.island.notice_scroll_max > 0.0);
        assert_eq!(app.island.notice_scroll, 0.0);
        let more = app.island.result_files_preview_hit().expect("file chips visible without scrolling");
        app.on_island_input(InputEvent::MouseDown(more.center_x(), more.center_y()));
        app.on_island_input(InputEvent::MouseUp(more.center_x(), more.center_y()));
        step_ms(&mut app, &mut surface, 400);
        assert!(app.island.notice_files_expanded);
        assert_eq!(app.island.notice_scroll, app.island.notice_scroll_max);
    }

    #[test]
    fn first_press_opens_agent_banner_across_its_split_deadline() {
        let (mut app, mut surface) = agent_receipt_host();
        step_ms(&mut app, &mut surface, 450);
        let rect = app.island.main_shell_rect;
        let (x, y) = (rect.center_x(), rect.center_y());
        app.engine.active_banner.as_mut().unwrap().remaining_s = 0.001;
        app.on_island_input(InputEvent::MouseDown(x, y));
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.engine.active_banner.is_none());
        app.on_island_input(InputEvent::MouseUp(x, y));
        assert_eq!(app.island.mode, IslandMode::ActivityCard);
        step_ms(&mut app, &mut surface, 650);
        assert!(app.island.side_focus.as_ref().is_some_and(|flight| flight.viewed && !flight.returning));
    }

    #[test]
    fn agent_click_takes_over_a_workspace_opened_by_hover() {
        let (mut app, mut surface) = agent_receipt_host();
        step_ms(&mut app, &mut surface, 4800);
        let main = app.island.main_shell_rect;
        app.on_island_input(InputEvent::MouseMove(main.center_x(), main.center_y()));
        step_ms(&mut app, &mut surface, 350);
        assert!(app.island.workspace_opened_by_hover);
        let side = app.island.side_rect("agent:done:first-click").unwrap();
        let (x, y) = (side.center_x(), side.center_y());
        app.on_island_input(InputEvent::MouseDown(x, y));
        app.on_island_input(InputEvent::MouseLeave);
        step_ms(&mut app, &mut surface, 280);
        app.on_island_input(InputEvent::MouseUp(x, y));
        step_ms(&mut app, &mut surface, 650);
        assert_eq!(app.island.mode, IslandMode::ActivityCard);
        assert!(!app.island.workspace_opened_by_hover);
    }

    #[test]
    fn settings_back_uses_the_closing_ink_and_a_320_ms_settle() {
        let (shell, direction, duration) = main_transition(IslandMode::Settings, IslandMode::Workspace, None);
        assert_eq!(direction, FocusDirection::Close);
        assert_eq!(duration, 0.320);
        assert!(matches!(shell, ShellIntent::Settle(t) if t == duration));

        let (shell, direction, duration) = main_transition(IslandMode::Workspace, IslandMode::Settings, None);
        assert_eq!(direction, FocusDirection::Open);
        assert_eq!(duration, 0.320);
        assert!(matches!(shell, ShellIntent::Settle(t) if t == duration));
    }

    // Fixed-step CPU raster probe. No HTTP, real-time feeds or desktop capture.
    #[test]
    #[ignore = "manual release benchmark at 150% DPI"]
    fn island_p0_probe() {
        use std::hash::{DefaultHasher, Hasher};
        let (mut app, _) = test_host();
        app.store.cfg.set_shell_material(crate::config::ShellMaterial::LiquidGlass);
        app.store.cfg.liquid_shell.liquidglass_appearance.inner_all_frames = true;
        app.hw_snap = Default::default();
        app.sysmon.clock_hhmm = "12:00".into();
        let w = app.store.main_island_width_dip();
        let mut surface = surfaces::raster_n32_premul((1470, 780)).unwrap();
        let mut mask = surfaces::raster_n32_premul((1470, 780)).unwrap();
        surface.canvas().scale((1.5, 1.5));
        let dt = 1.0 / 165.0;
        let mut previous = None;
        for pass in 0..4 {
            app.island.snap_mode(IslandMode::Archipelago, w);
            for (mode, frames) in [(IslandMode::Archipelago, 1), (IslandMode::Workspace, 87),
                                    (IslandMode::Archipelago, 120)] {
                app.island.set_mode(mode, w);
                let mut times = Vec::new();
                let mut uploaded = 0i64;
                for idx in 0..frames {
                    let start = std::time::Instant::now();
                    app.island.shell.step(dt, false);
                    app.island.main_content.step(dt, false);
                    let c = surface.canvas();
                    c.clear(Color::TRANSPARENT);
                    let (_, matte) = crate::graphics::liquidglass::record(Rect::from_wh(1470.0, 780.0),
                        || app.render_island(c, 1.5));
                    times.push(start.elapsed().as_micros());
                    if pass == 0 {
                        mask.canvas().clear(Color::TRANSPARENT);
                        if let Some(m) = matte { m.draw(mask.canvas(), |_| true); }
                        let mut h = DefaultHasher::new();
                        let pixels = surface.peek_pixels().unwrap();
                        let data = pixels.bytes().unwrap();
                        h.write(data);
                        let bounds = crate::graphics::liquid_shell::ink_bounds(data, pixels.row_bytes(), [1470, 780]);
                        let dirty = previous.replace(bounds).map_or(skia_safe::IRect::from_wh(1470, 780),
                            |prev| skia_safe::IRect::join(&prev, &bounds));
                        uploaded += i64::from(dirty.width()) * i64::from(dirty.height());
                        h.write(mask.peek_pixels().unwrap().bytes().unwrap());
                        println!("pixels {frames} {idx} {:016x}", h.finish());
                    }
                }
                if pass == 0 {
                    println!("upload_pixels {frames} {uploaded} {}", frames * 1470 * 780);
                }
                if pass > 0 && frames > 1 {
                    times.sort_unstable();
                    println!("raster_us {frames} {} {} {}", times[frames/2], times[frames*95/100], times[frames-1]);
                }
            }
        }
    }

    #[test]
    fn hover_back_interrupts_home_return_mid_collapse_and_reverses_content() {
        let (mut app, mut surface) = test_host();
        step_frame(&mut app, &mut surface, 0.016);
        let pill = app.island.main_shell_rect;

        // 1. 悬停主岛触发 Workspace 展开
        app.on_island_input(InputEvent::MouseMove(pill.center_x(), pill.center_y()));
        step_ms(&mut app, &mut surface, 160);
        assert_eq!(app.island.mode, IslandMode::Workspace);
        assert!(app.island.workspace_opened_by_hover);
        assert!(app.island.shell.active);
        assert!(!app.island.shell.returning_home());

        // 2. 尚未完全展开时离开，触发 HomeReturn 收起
        step_ms(&mut app, &mut surface, 140);
        assert!(app.island.shell.active);
        app.on_island_input(InputEvent::MouseLeave);
        step_ms(&mut app, &mut surface, 280);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert!(app.island.shell.returning_home());

        // 3. 收起中途（120ms < HOME_ARRIVAL 336ms）移回主岛，应立即打断并反向切回展开
        step_ms(&mut app, &mut surface, 120);
        assert!(!app.island.shell.arrived());
        assert!(!app.island.shell.accepts_compact_input());
        let mid_pose = app.island.shell.current;
        let mid_rect = app.island.main_shell_rect;

        app.on_island_input(InputEvent::MouseMove(mid_rect.center_x(), mid_rect.center_y()));
        step_frame(&mut app, &mut surface, 0.016);

        assert_eq!(app.island.mode, IslandMode::Workspace);
        assert!(app.island.workspace_opened_by_hover);
        assert!(app.island.shell.active);
        assert!(!app.island.shell.returning_home());
        assert!(app.island.main_content.active());
        assert_eq!(app.island.main_outgoing_mode, IslandMode::Archipelago);
        assert!((app.island.shell.current.w - mid_pose.w).abs() < 40.0);
        assert!((app.island.shell.current.h - mid_pose.h).abs() < 40.0);
    }

    #[test]
    fn file_hover_uses_the_current_target_without_expanding_the_workspace() {
        let (mut app, mut surface) = test_host();
        app.shelf.entries.clear();
        app.store.cfg.multi_island = true;
        step_frame(&mut app, &mut surface, 0.016);
        let pill = app.island.main_shell_rect;
        app.on_island_input(InputEvent::ExternalDrag(true));
        app.on_island_input(InputEvent::FileDragHover(Some((pill.center_x(), pill.center_y()))));
        step_ms(&mut app, &mut surface, 200);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert_eq!(app.island.main_drop_hint.fill.value, 1.0);
        app.on_island_input(InputEvent::FileDragHover(None));
        app.on_island_input(InputEvent::ExternalDrag(false));
        step_ms(&mut app, &mut surface, 200);
        assert_eq!(app.island.main_drop_hint.fill.value, 0.0);
        assert_eq!(app.island.mode, IslandMode::Archipelago);

        app.shelf.entries.push(crate::file_shelf_store::FileShelfEntry {
            path: "C:/Preview/folder".into(), name: "folder".into(), ext: String::new(),
            size: 0, is_dir: true, available: true, selected: false, modified: None,
        });
        step_ms(&mut app, &mut surface, 1200);
        let side = app.island.drop_targets.shelf.as_ref().expect("shelf side drop target").bounds();
        app.on_island_input(InputEvent::ExternalDrag(true));
        app.on_island_input(InputEvent::FileDragHover(Some((side.center_x(), side.center_y()))));
        step_ms(&mut app, &mut surface, 300);
        let expanded = app.island.drop_targets.shelf.as_ref().unwrap().bounds();
        assert_eq!(expanded.width(), 144.0);
        assert_eq!(expanded.height(), 48.0);
        assert_eq!(app.island.side_drop_hint.fill.value, 1.0);
        assert_eq!(app.island.main_drop_hint.fill.value, 0.0);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
    }

    #[test]
    fn shelf_side_entry_keeps_its_position_when_switching_workspace_tabs() {
        let (mut app, mut surface) = test_host();
        app.store.cfg.multi_island = true;
        app.store.cfg.hide_in_fullscreen = false;
        app.store.cfg.dnd = true;
        app.shelf.entries = vec![crate::file_shelf_store::FileShelfEntry {
            path: "C:/Preview/folder".into(), name: "folder".into(), ext: String::new(),
            size: 0, is_dir: true, available: true, selected: false, modified: None,
        }];
        let click = |app: &mut crate::AppHost, rect: Rect| {
            app.on_island_input(InputEvent::MouseDown(rect.center_x(), rect.center_y()));
            app.on_island_input(InputEvent::MouseUp(rect.center_x(), rect.center_y()));
        };
        step_ms(&mut app, &mut surface, 1200);
        let seat = app.island.side_rect("file-shelf").expect("file shelf side island");
        click(&mut app, seat);
        assert_eq!((app.island.mode, app.island.active_tab), (IslandMode::Workspace, 1));
        step_frame(&mut app, &mut surface, 0.0);
        assert!((app.island.main_shell_rect.center_x() - seat.center_x()).abs() < 0.01);

        let tab = (0..32).find_map(|_| {
            step_frame(&mut app, &mut surface, 0.016);
            app.island.workspace_preview_hit(Some(2))
        }).expect("tab is clickable during the opening transition");
        let in_flight = app.island.main_shell_rect;
        assert!(in_flight.center_x() < CENTER_X - 1.0);
        click(&mut app, tab);
        assert_eq!(app.island.active_tab, 2);
        app.render_island(surface.canvas(), 1.0);
        assert!((app.island.main_shell_rect.center_x() - in_flight.center_x()).abs() < 0.01);
        assert_eq!(app.island.main_shell_rect.top, in_flight.top);
        let mut last_x = in_flight.center_x();
        for _ in 0..36 {
            step_frame(&mut app, &mut surface, 0.016);
            let x = app.island.main_shell_rect.center_x();
            assert!(x >= last_x - 0.01 && x <= CENTER_X + 0.01);
            last_x = x;
        }
        let landed = app.island.main_shell_rect;
        assert!((landed.center_x() - CENTER_X).abs() < 0.01);

        for tab in [0, 3, 1, 2] {
            let hit = app.island.workspace_preview_hit(Some(tab)).expect("workspace tab");
            click(&mut app, hit);
            assert_eq!(app.island.active_tab, tab);
            for _ in 0..5 {
                step_frame(&mut app, &mut surface, 0.016);
                let rect = app.island.main_shell_rect;
                assert!((rect.center_x() - landed.center_x()).abs() < 0.01);
                assert_eq!(rect.top, landed.top);
            }
        }
        step_ms(&mut app, &mut surface, 300);
        assert_eq!(app.island.main_shell_rect.height(), app.island.workspace_height());

        app.on_island_input(InputEvent::KeyEscape);
        app.render_island(surface.canvas(), 1.0);
        assert!((app.island.main_shell_rect.center_x() - CENTER_X).abs() < 0.01);
        step_ms(&mut app, &mut surface, 240);
        let returning_x = app.island.main_shell_rect.center_x();
        assert!(returning_x > seat.center_x() && returning_x < CENTER_X);
        step_ms(&mut app, &mut surface, 470);
        assert!((app.island.main_shell_rect.center_x() - seat.center_x()).abs() < 1.0);
        step_ms(&mut app, &mut surface, 80);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert!(app.island.side_focus.is_none());
        assert!(app.island.side_rect("file-shelf").is_some());
    }

    #[test]
    fn clicking_main_island_mid_home_return_does_not_open_settings() {
        let (mut app, mut surface) = test_host();
        step_frame(&mut app, &mut surface, 0.016);

        let main_w = app.store.main_island_width_dip();
        app.island.set_mode(IslandMode::Workspace, main_w);
        step_ms(&mut app, &mut surface, 220);
        app.island.set_mode(IslandMode::Archipelago, main_w);
        step_ms(&mut app, &mut surface, 120);
        assert!(!app.island.shell.accepts_compact_input());

        let mid_rect = app.island.main_shell_rect;
        app.on_island_input(InputEvent::MouseMove(mid_rect.center_x(), mid_rect.center_y()));
        assert!(!app.island.cursor_is_hand());
        app.on_island_input(InputEvent::MouseDown(mid_rect.center_x(), mid_rect.center_y()));
        app.on_island_input(InputEvent::MouseUp(mid_rect.center_x(), mid_rect.center_y()));
        assert_ne!(app.island.mode, IslandMode::Settings);
    }

    #[test]
    fn escape_while_hovering_workspace_stays_closed_until_mouse_leaves() {
        let (mut app, mut surface) = test_host();
        step_frame(&mut app, &mut surface, 0.016);

        let main_w = app.store.main_island_width_dip();
        let pill_center = (CENTER_X, TOP_Y + metrics::MAIN_ISLAND_H * 0.5);
        app.island.set_mode(IslandMode::Workspace, main_w);
        step_ms(&mut app, &mut surface, 200);
        app.on_island_input(InputEvent::MouseMove(pill_center.0, pill_center.1));

        // 鼠标停留在胶囊区域内按 Esc 收起，不应立刻反弹回 Workspace
        app.on_island_input(InputEvent::KeyEscape);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert!(app.island.hover_open_blocked_until_leave);
        step_ms(&mut app, &mut surface, 120);
        assert_eq!(app.island.mode, IslandMode::Archipelago);

        // 移出后再移回，应可立即打断正在进行的收起动画
        app.on_island_input(InputEvent::MouseLeave);
        step_frame(&mut app, &mut surface, 0.016);
        assert!(!app.island.hover_open_blocked_until_leave);
        app.on_island_input(InputEvent::MouseMove(pill_center.0, pill_center.1));
        step_frame(&mut app, &mut surface, 0.016);
        assert_eq!(app.island.mode, IslandMode::Workspace);
    }

    #[test]
    fn music_detail_uses_the_fixed_layout_and_only_the_next_lyric_can_seek() {
        let (mut app, mut surface) = test_host();
        let body = Rect::from_xywh(60.0, 50.0, 524.0, 234.0);
        app.island.active_tab = 0;
        app.island.overview_sub = OverviewSubView::Music;
        let pose = app.island.pose_for_mode(IslandMode::Workspace, app.store.main_island_width_dip());
        assert_eq!((pose.w, pose.h, pose.r), (560.0, 264.0, 34.0));
        let back_bounds = |view: &IslandView| view.buttons.iter().find(|button|
            button.target == ClickTarget::OverviewBack).unwrap().hit.bounds();
        app.live.music.active = true;
        app.live.music.playing = true;
        app.live.music.title = "歌曲".into();
        app.live.music.position_ms = 3000.0;
        app.live.music.duration_ms = 12000.0;
        app.live.music.lyric_offset = 250.0;
        app.live.music.current_lyric = "当前行".into();
        app.live.music.translation = "Translation".into();
        app.live.music.next_lyric = "下一句".into();
        app.live.music.active_line_index = Some(1);
        app.live.music.next_line_at = Some(5000.0);
        app.live.music_media.caps.previous = true;
        app.live.music_media.caps.toggle = true;
        app.live.music_media.caps.next = true;
        let render_music = |app: &mut crate::AppHost, surface: &mut skia_safe::Surface| {
            app.island.buttons.clear();
            surface.canvas().clear(Color::TRANSPARENT);
            app.island.render_music_detail(surface.canvas(), body, &app.live, true);
            surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap()
        };
        let idle = render_music(&mut app, &mut surface);
        assert_eq!(back_bounds(&app.island), Rect::from_xywh(body.left, body.top, 28.0, 28.0));

        // Hovering an unsupported timeline or waiting for a command does not repaint its appearance.
        app.island.mouse_pos = Some((body.center_x(), body.top + 135.0));
        app.live.music_media.busy = true;
        let waiting = render_music(&mut app, &mut surface);
        assert!(idle.as_bytes() == waiting.as_bytes());
        assert!(!app.island.buttons.iter().any(|button| button.target == ClickTarget::MusicSeek));
        assert!(!app.island.buttons.iter().any(|button| matches!(button.target, ClickTarget::MusicLyricSeek(..))));

        app.live.music_media.busy = false;
        app.live.music_media.caps.seek = true;
        render_music(&mut app, &mut surface);
        let timeline = app.island.music_timeline;
        assert_eq!((timeline.left, timeline.right), (body.left, body.right));
        assert_eq!((timeline.top, timeline.height()), (body.top + 156.0, 4.0));
        assert_eq!(app.island.hit_test_buttons(timeline.left + 8.0, timeline.center_y()), Some(ClickTarget::MusicSeek));
        assert_eq!(app.island.hit_test_buttons(timeline.right - 8.0, timeline.center_y()), Some(ClickTarget::MusicSeek));
        let track = MusicTrack::current(&app.live.music).unwrap();
        let target = ClickTarget::MusicLyricSeek(track, 4750);
        let only_lyric_hit = app.island.buttons.iter().filter(|button| matches!(button.target, ClickTarget::MusicLyricSeek(..)))
            .collect::<Vec<_>>();
        assert_eq!(only_lyric_hit.len(), 1);
        let bounds = only_lyric_hit[0].hit.bounds();
        assert_eq!((bounds.left, bounds.top), (body.left + 110.0, body.top + 114.0));
        assert_eq!(app.island.hit_test_buttons(bounds.center_x(), bounds.center_y()), Some(target));
        for (action, offset, size) in [(MusicAction::Previous, -58.0, 36.0), (MusicAction::Toggle, 0.0, 42.0), (MusicAction::Next, 58.0, 36.0)] {
            let target = ClickTarget::MusicTransport(action);
            let button = app.island.buttons.iter().find(|button| button.target == target).unwrap().hit.bounds();
            assert_eq!((button.center_x(), button.center_y(), button.width()),
                (body.center_x() + offset, timeline.bottom + 42.0, size));
            assert!(button.top > timeline.bottom && button.bottom < body.bottom);
            assert_eq!(app.island.hit_test_buttons(button.center_x(), button.center_y()), Some(target));
        }
    }

    #[test]
    fn compact_lyrics_roll_inside_the_slot_without_moving_cover_or_bars() {
        let (mut app, mut surface) = test_host();
        app.live.music.active = true;
        app.live.music.player = crate::music_controls::Player::Netease;
        app.live.music.title = "歌曲".into();
        app.live.music.current_lyric = "第一句".into();
        app.live.music.position_ms = 980.0;
        app.store.cfg.capsule.members.clear();
        app.store.cfg.capsule.set_mode(app.live.music.player.placement_key(), "pin");
        let width = app.store.main_island_width_dip();
        app.island.sync_compact_widget(&app.store, &app.quota, &app.live, &app.engine);
        app.island.snap_mode(IslandMode::Archipelago, width);
        let tick = |app: &mut crate::AppHost, dt, reduced| {
            app.island.tick(dt, &app.store, &mut app.clipboard, &mut app.shelf, &app.live, &app.quota, &app.engine,
                &app.links, &app.hub, &app.mail, reduced, &app.layout, &[], false, &app.sysmon, &app.hw_snap)
        };
        let rect = app.island.compact_base_rect(width);
        let draw = |app: &crate::AppHost, surface: &mut skia_safe::Surface| {
            surface.canvas().clear(Color::TRANSPARENT);
            app.island.render_compact_main(surface.canvas(), rect, &app.store,
                &app.sysmon, &app.quota, &app.live, None, None, None);
            let image = surface.image_snapshot();
            let pixels = image.peek_pixels().unwrap();
            let mut slot = Vec::new();
            let mut anchors = Vec::new();
            for y in rect.top.floor() as i32..rect.bottom.ceil() as i32 {
                for x in rect.left.floor() as i32..rect.right.ceil() as i32 {
                    let color = pixels.get_color((x, y));
                    let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                    if x >= rect.left + 42.0 && x < rect.right - 40.0
                        && (y - rect.center_y()).abs() < 14.0
                    {
                        slot.push(color);
                    } else {
                        anchors.push(color);
                    }
                }
            }
            (slot, anchors)
        };
        for _ in 0..10 { tick(&mut app, 0.05, false); }
        assert!(!tick(&mut app, 0.05, false));
        let first = draw(&app, &mut surface);

        let word = "这是需要横向滚动的一句很长的歌词".repeat(3);
        app.live.music.current_lyric = word.clone();
        app.live.music.cue_start = 1000.0;
        app.live.music.words = vec![crate::music_source::LyricWord { text: word, at: 1000.0, end: 5000.0 }];
        app.live.music.position_ms = 1500.0;
        assert!(tick(&mut app, 0.016, false));
        assert!(draw(&app, &mut surface) == first);
        assert!(tick(&mut app, 0.05, false));
        let entering = draw(&app, &mut surface);
        assert!(entering.0 != first.0, "the in-flight lyrics must move");
        assert!(entering.1 == first.1, "pixels outside the lyric slot must stay fixed");
        app.live.music.position_ms = 3500.0;
        let advanced = draw(&app, &mut surface);
        assert!(advanced.0 != entering.0 && advanced.1 == first.1);

        app.live.music.title = "下一首".into();
        app.live.music.current_lyric = "接替进场".into();
        app.live.music.words.clear();
        assert!(tick(&mut app, 0.016, false));
        let replaced = draw(&app, &mut surface);
        assert!(replaced.0 != first.0 && replaced.1 == first.1);
        // A new track lands directly instead of rolling an unrelated previous cue.
        assert!(!tick(&mut app, 0.016, false));
        let settled = draw(&app, &mut surface);
        assert_eq!(app.island.compact_base_rect(width), rect);
        assert_eq!((app.island.shell.current.w, app.island.shell.current.h), (width, 38.0));

        app.live.music.current_lyric = "直接落位".into();
        assert!(tick(&mut app, 0.016, true));
        let snapped = draw(&app, &mut surface);
        assert!(snapped.0 != settled.0 && snapped.1 == first.1);
        assert!(!tick(&mut app, 0.016, true));
    }

    #[test]
    fn settings_mail_one_pane_shrinks_shell_and_two_pane_expands() {
        let (mut app, mut surface) = test_host();
        let main_w = app.store.main_island_width_dip();
        app.store.cfg.mail_settings.mail_panes = "two".into();
        app.island.settings.select_tab(MAIL_TAB);
        app.island.set_mode(IslandMode::Settings, main_w);
        step_ms(&mut app, &mut surface, 360);
        assert!((app.island.shell.to.w - 932.0).abs() < 1.0);

        app.store.cfg.mail_settings.mail_panes = "one".into();
        step_frame(&mut app, &mut surface, 0.016);
        assert!((app.island.shell.to.w - SETTINGS_W).abs() < 1.0);
        assert!((app.island.shell.to.h - SETTINGS_H).abs() < 1.0);
    }

    #[test]
    fn overview_mail_subview_uses_optical_blur_and_hides_top_tabs() {
        let (mut app, mut surface) = test_host();
        let main_w = app.store.main_island_width_dip();
        app.island.snap_mode(IslandMode::Workspace, main_w);
        app.island.select_tab(0);
        step_frame(&mut app, &mut surface, 0.016);
        assert!(app.island.workspace_preview_hit(Some(0)).is_some());

        app.island.set_overview_sub(OverviewSubView::MailInbox, main_w);
        assert!(app.island.board_content.active());
        step_ms(&mut app, &mut surface, 420);
        // 进入邮件小卡片后顶部 4 页签栏隐藏，不可命中
        assert!(app.island.workspace_preview_hit(Some(0)).is_none());
        assert!(app.island.workspace_preview_hit(Some(1)).is_none());

        // 通过 MailOpenSettings 直达设置邮箱页签
        let open_hit = app.island.buttons.iter()
            .find(|b| matches!(b.target, ClickTarget::MailOpenSettings(None)))
            .map(|b| b.hit.bounds())
            .expect("expand to settings button");
        app.on_island_input(InputEvent::MouseDown(open_hit.center_x(), open_hit.center_y()));
        app.on_island_input(InputEvent::MouseUp(open_hit.center_x(), open_hit.center_y()));
        assert_eq!(app.island.mode, IslandMode::Settings);
        assert_eq!(app.island.settings.active_tab, MAIL_TAB);
    }
}
