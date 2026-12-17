use super::*;
use crate::config::DataPaths;
use std::sync::Arc;

fn clipboard_entry(text: &str) -> ClipboardItem {
    serde_json::from_value(serde_json::json!({"id":"record", "text":text})).unwrap()
}

fn file() -> FileShelfEntry {
    FileShelfEntry {
        path: r"C:\docs\报告.txt".into(), name: "报告.txt".into(), ext: "txt".into(), size: 100,
        is_dir: false, available: true, selected: false, modified: None,
    }
}

fn letter() -> MailEntry {
    MailEntry {
        account_id: "work".into(), uid: 27, subject: "请审阅\n\t一稿".into(),
        otp: Some("654321".into()), ..Default::default()
    }
}

fn receipt() -> AgentReceipt {
    AgentReceipt {
        id: "session-ab".into(), epoch: 5, agent: "codex".into(), name: "Codex".into(),
        project: "Ciallo".into(), status: "完成".into(), summary: "# 修复\n滚动".into(),
        error: None, elapsed: "2m".into(), accent: crate::activity_engine::ActivityTone::Info.marker(),
        context: Default::default(), usage: None,
    }
}

fn link() -> LinkNotice {
    LinkNotice {
        seq: 3, url: "https://example.org/article".into(), title: " 阅读\n 文章 ".into(),
        domain: "example.org".into(), client: None, favicon: None, remaining_s: 4.0,
    }
}

fn action(rows: &[MenuRow], label: &str) -> ContextAction {
    let row = rows.iter().find(|row| row.label == label).expect(label);
    let RowControl::Command(command) = &row.control else { panic!("expected command") };
    command.clone()
}

fn assert_import(rows: &[MenuRow], label: &str, title: &str, expected: TodoSource, reminder: ImportReminder) {
    let ContextAction::Ecology(EcoCommand::Import(raw, source, when)) = action(rows, label) else {
        panic!("expected import");
    };
    assert_eq!(source, expected);
    assert_eq!(when, reminder);
    let mut list = todo_data::TodoList::default();
    assert!(list.add_external(&raw, source, None, 1));
    let serialized = serde_json::to_vec(&list).unwrap();
    let restored: todo_data::TodoList = serde_json::from_slice(&serialized).unwrap();
    let item = &restored.items()[0];
    assert_eq!(item.text, title);
    assert_eq!(item.source.as_ref(), Some(&expected));
}

#[test]
fn each_service_imports_literal_content_and_the_matching_source() {
    let clip = clipboard_entry(" !!审阅\n\t合约  ");
    let rows = clip_rows(&clip, true, false, true);
    assert_import(&rows, "加入待办（1 小时后提醒）", "!!审阅 合约", TodoSource::Clipboard, ImportReminder::Hour);
    let url = "https://example.org/a";
    let rows = clip_rows(&clipboard_entry(url), true, false, false);
    assert_import(&rows, "加入待办", url, TodoSource::Link { url: url.into() }, ImportReminder::None);
    let file = file();
    assert_import(&file_rows(&file, true), "加入待办", "处理 报告.txt",
        TodoSource::File { path: file.path.clone() }, ImportReminder::None);
    let mail = letter();
    let key = TodoSource::Mail { account_id: mail.account_id.clone(), uid: mail.uid };
    let morning = todo_data::local_time_on(todo_data::now_ms(), 0, 9, 0).unwrap();
    let at = todo_data::local_time_on(morning, 0, 18, 0).unwrap();
    let open = ClickTarget::MailOpenLetter(mail.account_id.clone(), mail.uid);
    let rows = mail_rows(&mail, open.clone(), true, morning);
    assert_import(&rows, "转为今日待办（18:00）", "请审阅 一稿", key, ImportReminder::At(at));
    let rows = mail_rows(&mail, open, true, at);
    assert!(!rows.iter().any(|r| r.label.contains("18:00")));
    let notice = link();
    assert_import(&link_rows(&notice, true), "稍后阅读（加入待办）", "阅读 文章",
        TodoSource::Link { url: notice.url.clone() }, ImportReminder::None);
    let agent = receipt();
    assert_import(&agent_rows(&agent, true), "转为跟进待办", &agent.preview_text(), TodoSource::Agent {
        agent: agent.agent.clone(), project: agent.project.clone(), session_id: Some(agent.id.clone()),
    }, ImportReminder::None);
}

#[test]
fn source_navigation_uses_saved_identity_even_outside_original_panel() {
    let url = "https://example.org/file";
    let open = |source: TodoSource| source_row(&source).and_then(|row| {
        if let RowControl::Command(action) = row.control { Some(action) } else { None }
    });
    assert_eq!(open(TodoSource::Link { url: url.into() }), Some(eco(EcoCommand::OpenLink(url.into()))));
    assert_eq!(open(TodoSource::Link { url: "file:///C:/tool.exe".into() }), None);
    let path = file().path;
    assert_eq!(open(TodoSource::File { path: path.clone() }), Some(eco(EcoCommand::RevealFile(path))));
    assert_eq!(open(TodoSource::Mail { account_id: "work".into(), uid: 93 }),
        Some(ContextAction::Click(Box::new(ClickTarget::MailOpenSettings(Some(("work".into(), 93)))))));
    let session = |id| TodoSource::Agent { agent: "codex".into(), project: "one".into(), session_id: id };
    assert_eq!(open(session(Some("s1".into()))), Some(eco(EcoCommand::JumpSession {
        id: "s1".into(), agent: "codex".into(), project: "one".into(),
    })));
    assert_eq!(open(session(None)), None);
    assert_eq!(open(TodoSource::Clipboard), None);
}

#[test]
fn workspace_routes_blank_space_and_items_and_rechecks_plugin_when_invoked() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("ciallo-ecology-{}-{stamp}", std::process::id()));
    {
        let paths = DataPaths::for_program(dir.clone(), None);
        let mut clipboard = ClipboardStore::load(&paths.native_dir, None);
        clipboard.items = vec![clipboard_entry("第一行\n第二行")];
        let mut shelf = FileShelfStore::load(&paths.native_dir, None);
        shelf.entries = vec![file()];
        let mut links = LinkActivityStore::new(&paths.native_dir);
        links.viewing = Some(link());
        let mut mail = MailStore::new(None);
        mail.entries = Arc::new(vec![letter()]);
        let mut store = ConfigStore::load_from(paths);
        let hub = AgentHub::new(0);
        let mut island = IslandView::new(AssetLibrary::load(), store.main_island_width_dip());
        let resolver = |island: &IslandView, hit: Option<&ClickTarget>, store: &ConfigStore, shelf: &FileShelfStore| {
            island.ecology_rows(hit, store, &clipboard, shelf, &links, &mail).unwrap()
        };
        let clip_hit = ClickTarget::ClipRowExpand("record".into());
        let file_hit = ClickTarget::ShelfContext(shelf.entries[0].path.clone());
        let mail_hit = ClickTarget::MailOpenLetter("work".into(), 27);
        for enabled in [true, false] {
            store.cfg.plugins.entry(todo_data::ID.into()).or_default().on = enabled;
            for (mode, tab, hit, leading, count) in [
                (IslandMode::Workspace, 2, Some(&clip_hit), "复制", 2),
                (IslandMode::Workspace, 2, None, "暂停剪贴板监听", 0),
                (IslandMode::Workspace, 1, Some(&file_hit), "打开文件", 1),
                (IslandMode::Workspace, 1, None, "添加文件", 0),
                (IslandMode::Workspace, 0, Some(&mail_hit), "打开邮件", 1),
                (IslandMode::Workspace, 0, None, "", 0),
                (IslandMode::LinkCard, 0, None, "默认浏览器打开", 1),
            ] {
                island.mode = mode;
                island.active_tab = tab;
                island.overview_sub = OverviewSubView::MailInbox;
                let rows = resolver(&island, hit, &store, &shelf);
                if !leading.is_empty() { assert_eq!(rows[0].label, leading); }
                assert!(rows.len() <= 6);
                assert!(!rows.iter().any(|r| ["展开工作区", "退出 Ciallo", "打开设置"].contains(&r.label)));
                let imports = rows.iter().filter(|r| matches!(r.control, RowControl::Command(ContextAction::Ecology(EcoCommand::Import(..))))).count();
                if enabled { assert!(imports >= count && imports <= count + usize::from(tab == 0 && hit.is_some())); }
                else { assert_eq!(imports, 0); }
            }
        }
        let rows = clip_rows(&clipboard.items[0], true, false, true);
        let ContextAction::Ecology(cmd) = action(&rows, "加入待办（1 小时后提醒）") else { panic!() };
        island.run_ecology(cmd.clone(), &mut store, &mut shelf, &hub);
        assert!(store.todos.items().is_empty());
        store.cfg.plugins.get_mut(todo_data::ID).unwrap().on = true;
        island.run_ecology(cmd, &mut store, &mut shelf, &hub);
        let item = &store.todos.items()[0];
        assert_eq!(item.source, Some(TodoSource::Clipboard));
        assert_eq!(item.reminder_at(), Some(item.created_at_ms + 3_600_000));
        assert_eq!(island.mode, IslandMode::LinkCard);
        assert_eq!(island.context_menu.feedback_text, "已加入待办");

        let m = letter();
        island.mode = IslandMode::Workspace;
        island.active_tab = 0;
        island.overview_sub = OverviewSubView::MailReader {
            account_id: m.account_id.clone(), uid: m.uid, subject: m.subject.clone(),
            from: String::new(), from_addr: "author@example.org".into(), date: String::new(),
            otp: None, attachments_count: 0, body: "selected words".into(), html: String::new(),
            inline_images: serde_json::Value::Null,
        };
        let rows = resolver(&island, None, &store, &shelf);
        assert_eq!(rows[0].label, "复制发件人地址");
        assert_import(&rows, "将此邮件转为待办", "请审阅 一稿",
            TodoSource::Mail { account_id: m.account_id.clone(), uid: m.uid }, ImportReminder::None);
        let fonts = &island.assets.fonts;
        island.mail_body_view.sync(fonts, "selected", None, "selected words", None, 220.0, 13.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((220, 80)).unwrap();
        island.mail_body_view.paint(surface.canvas(), fonts, Point::new(0.0, 0.0),
            Rect::from_wh(220.0, 80.0), 0.0);
        assert!(island.mail_body_view.on_mouse_down(1.0, 8.0));
        island.mail_body_view.on_mouse_move(200.0, 8.0);
        island.mail_body_view.on_mouse_up(200.0, 8.0);
        let selected = island.mail_body_view.selected_text().expect("dragged mail selection");
        let rows = resolver(&island, None, &store, &shelf);
        island.mail_body_view.clear_selection();
        assert_eq!(action(&rows, "复制选中"), ContextAction::Copy(selected.clone()));
        assert_import(&rows, "选中内容加入待办", &selected,
            TodoSource::Mail { account_id: m.account_id.clone(), uid: m.uid }, ImportReminder::None);

        island.mode = IslandMode::Drawer;
        let mut activity = crate::activity_sources::new_notice(&mut ActivityEngine::new(),
            "notice", ActivityKind::MailNotice, Priority::P1, Presentation::Pending,
            String::new(), String::new(), String::new(), crate::activity_engine::ActivityTone::Info.marker(), None, 3.0);
        let mut other = m.clone();
        other.account_id = "personal".into();
        other.otp = None;
        activity.payload = NoticePayload::Mail(vec![m.clone(), other.clone()]);
        island.drawer_detail = Some(DrawerSelection { item: activity, viewed: false });
        let rows = resolver(&island, Some(&ClickTarget::OpenNoticeMail(other.account_id.clone(), other.uid)), &store, &shelf);
        assert!(!rows.iter().any(|row| row.label == "复制验证码"));
        assert_import(&rows, "转为待办", "请审阅 一稿",
            TodoSource::Mail { account_id: other.account_id, uid: other.uid }, ImportReminder::None);

        let agent = receipt();
        let mut second = agent.clone();
        second.id = "other".into();
        second.epoch += 1;
        let activity = &mut island.drawer_detail.as_mut().unwrap().item;
        activity.kind = ActivityKind::AgentGroup;
        activity.payload = NoticePayload::Agents(vec![agent, second.clone()]);
        let hit = ClickTarget::ViewAgentReceipt(second.id.clone(), second.epoch);
        let rows = resolver(&island, Some(&hit), &store, &shelf);
        assert_eq!(action(&rows, "跳转到终端 / IDE"),
            ContextAction::Click(Box::new(ClickTarget::OpenAgentResult(second.id.clone(), second.epoch))));
        store.cfg.plugins.get_mut(todo_data::ID).unwrap().on = false;
        assert_eq!(resolver(&island, Some(&hit), &store, &shelf).len(), 2);

        let mut newer = file();
        newer.path = r"C:\docs\new.txt".into();
        let rows = file_rows(&shelf.entries[0], false);
        island.mode = IslandMode::Workspace;
        island.active_tab = 1;
        shelf.entries.insert(0, newer.clone());
        assert_eq!(action(&resolver(&island, Some(&file_hit), &store, &shelf), "复制路径"),
            ContextAction::Copy(file().path));
        let ContextAction::Ecology(remove) = action(&rows, "移出暂存区") else { panic!() };
        island.run_ecology(remove.clone(), &mut store, &mut shelf, &hub);
        island.run_ecology(remove, &mut store, &mut shelf, &hub);
        assert_eq!(shelf.entries, vec![newer]);
        assert!(resolver(&island, Some(&file_hit), &store, &shelf).is_empty());
        island.active_tab = 2;
        assert!(resolver(&island, Some(&ClickTarget::ClipRowCopy("expired".into())), &store, &shelf).is_empty());
    }
    let _ = std::fs::remove_dir_all(dir);
}
