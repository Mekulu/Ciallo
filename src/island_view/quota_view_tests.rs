//! The drawer uses a real painted quota detail. No desktop client is launched.
use super::*;
use crate::activity_engine::{ActivityTone, QuotaNotice};
use crate::window::DualHost;
use crate::AppHost;

fn notice(engine: &mut ActivityEngine, account: &str, reset: bool) -> ActivityItem {
    let (label, kind, priority, tone, remaining) = if reset {
        ("reset", ActivityKind::QuotaReset, Priority::P2, ActivityTone::Charging, 1.0)
    } else {
        ("low", ActivityKind::QuotaLow, Priority::P1, ActivityTone::Warning, 0.18)
    };
    let id = format!("quota:{label}:{account}");
    let mut item = crate::activity_sources::new_notice(
        engine, &id, kind, priority, Presentation::Pending, "Codex".into(),
        if reset { "已重置".into() } else { "18%".into() },
        String::new(), tone.marker(), Some(remaining), 3.5,
    );
    item.payload = NoticePayload::Quota(QuotaNotice {
        agent_id: "codex".into(),
        agent_name: "Codex".into(),
        account_key: account.into(),
        account_label: "sample@example.com".into(),
        window_label: "每周".into(),
        remaining: Some(remaining),
        reset_text: "40 分钟后重置".into(),
        is_reset: reset,
    });
    engine.mark_baseline(&id, item.epoch);
    engine.upsert(item.clone());
    item
}

fn drawer(reset: bool) -> (AppHost, skia_safe::Surface, ActivityItem) {
    let (mut app, surface) = super::transition_tests::test_host();
    let item = notice(&mut app.engine, "codex:local", reset);
    app.island.drawer_detail = Some(DrawerSelection { item: item.clone(), viewed: false });
    app.island.snap_mode(IslandMode::Drawer, app.store.main_island_width_dip());
    (app, surface, item)
}

fn close(app: &mut AppHost) {
    app.on_island_input(InputEvent::KeyEscape);
    assert!(app.island.drawer_detail.is_none());
    app.island.finish_viewed_quota(&mut app.engine);
}

#[test]
fn quota_detail_remains_actionable_until_back_then_clears_only_its_account() {
    for reset in [false, true] {
        let (mut app, mut surface, item) = drawer(reset);
        let other = notice(&mut app.engine, "codex:tracked:other", reset);
        app.render_island(surface.canvas(), 1.0);
        assert!(app.island.drawer_detail.as_ref().is_some_and(|detail| detail.viewed));
        app.island.finish_viewed_quota(&mut app.engine);
        let action = ClickTarget::JumpQuotaApp(item.id.clone(), item.epoch);
        let row = app.island.buttons.iter().find(|zone| zone.target == action)
            .expect("the painted card can still open the agent").hit.bounds();
        assert_eq!(app.island.hit_test_buttons(row.center_x(), row.center_y()), Some(action));
        assert_eq!(app.engine.get(&item.id).map(|it| it.epoch), Some(item.epoch));
        close(&mut app);
        assert!(app.engine.get(&item.id).is_none());
        assert_eq!(app.engine.get(&other.id).map(|it| it.epoch), Some(other.epoch));
    }
}

#[test]
fn quota_side_closes_after_reading_or_switching_to_the_client() {
    for foreground in [false, true] {
        let (mut app, mut surface) = super::transition_tests::test_host();
        app.sync_reduced_motion(true);
        let item = notice(&mut app.engine, "codex:local", false);
        let rect = Rect::from_xywh(CENTER_X + 156.0, TOP_Y, 36.0, 36.0);
        let seat = Seat { id: item.id.clone(), epoch: item.epoch, side: SideSlot::Right, compact: rect,
            painted: rect, peek: 0.0, title_lines: 1 };
        let frame = |app: &mut AppHost| {
            app.island.finish_viewed_quota(&mut app.engine);
            app.island.tick(0.05, &app.store, &mut app.clipboard, &mut app.shelf, &app.live, &app.quota,
                &app.engine, &app.links, &app.hub, &app.mail, true, &app.layout, &[], false, &app.sysmon, &app.hw_snap);
        };
        app.island.open_side(item.clone(), seat, &app.store, false);
        for _ in 0..4 {
            frame(&mut app);
            app.render_island(surface.canvas(), 1.0);
        }
        assert_eq!(app.island.mode, IslandMode::ActivityCard);
        assert_eq!(app.island.viewed_quota, vec![(item.id.clone(), item.epoch)]);
        assert!(app.engine.get(&item.id).is_some());
        if foreground {
            // The source has consumed the matching notification while its card is still open.
            app.engine.remove_ended(&item.id);
        } else {
            app.on_island_input(InputEvent::KeyEscape);
        }
        frame(&mut app);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert!(app.engine.get(&item.id).is_none());
        assert!(app.island.side_focus.as_ref().is_none_or(|f| !f.return_to_seat));
    }
}

#[test]
fn quota_page_reads_only_visible_accounts_after_an_intentional_open() {
    let (mut app, mut surface) = super::transition_tests::test_host();
    app.sync_reduced_motion(true);
    app.quota.seed_monitor_preview();
    app.store.cfg.agent_panel = vec!["codex".into(), "agy".into(), "claude".into()];
    let local = notice(&mut app.engine, "codex:local", false);
    let hidden = notice(&mut app.engine, "claude:local", true);
    app.island.select_tab(3);
    app.island.workspace_push = None;
    app.island.board_rankings = false;
    app.island.board_statistics = false;
    app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
    app.island.sync_quota_height(&app.store, &app.quota);
    app.island.snap_mode(IslandMode::Workspace, app.store.main_island_width_dip());
    app.island.workspace_opened_by_hover = true;
    app.render_island(surface.canvas(), 1.0);
    app.island.finish_viewed_quota(&mut app.engine);
    assert!(app.engine.get(&local.id).is_some());
    app.island.workspace_opened_by_hover = false;
    app.render_island(surface.canvas(), 1.0);
    assert!(app.island.buttons.iter().any(|b| b.target == ClickTarget::QuotaAccount("codex:local".into())));
    app.island.finish_viewed_quota(&mut app.engine);
    assert!(app.engine.get(&local.id).is_none());
    assert!(app.engine.get(&hidden.id).is_some());
}

#[test]
fn quota_detail_closed_before_first_interactive_frame_stays_pending() {
    let (mut app, _, item) = drawer(false);
    app.island.finish_viewed_quota(&mut app.engine);
    close(&mut app);
    let pending = app.engine.get(&item.id).expect("opening alone is not a visit");
    assert_eq!(pending.epoch, item.epoch);
    assert!(!pending.acknowledged && !pending.hidden_manual);
}

#[test]
fn quota_detail_and_stale_context_action_cannot_consume_a_new_epoch() {
    let (mut app, mut surface, old) = drawer(false);
    app.render_island(surface.canvas(), 1.0);
    app.island.finish_viewed_quota(&mut app.engine);
    let current = notice(&mut app.engine, "codex:local", false);
    assert_ne!(current.epoch, old.epoch);
    close(&mut app);
    let mode = app.island.mode;
    app.island.handle_click(
        ClickTarget::OpenQuotaNotice(old.id, old.epoch, "codex:local".into()),
        &mut app.store, &mut app.quota, &mut app.clipboard, &mut app.shelf,
        &mut app.live, &mut app.engine, &mut app.links, &mut app.sources,
        &mut app.hub, &mut app.downloads, &mut app.mail,
    );
    assert_eq!(app.island.mode, mode, "an old context command cannot navigate to a new account");
    let pending = app.engine.get(&current.id).expect("a newer alert must remain");
    assert_eq!(pending.epoch, current.epoch);
    assert!(!pending.acknowledged && !pending.hidden_manual);
}
