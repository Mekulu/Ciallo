use super::*;
use crate::activity_engine::AgentReceipt;
use crate::file_shelf_store::FileShelfEntry;
use crate::mail_store::MailEntry;
use crate::todo::{self as todo_data, TodoSource};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportReminder {
    None,
    Hour,
    At(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ShelfCommand {
    Open,
    Copy,
    Reveal,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EcoCommand {
    Import(String, TodoSource, ImportReminder),
    Shelf(String, ShelfCommand),
    ClearShelf,
    OpenLink(String),
    RevealFile(String),
    JumpSession { id: String, agent: String, project: String },
}

fn eco(command: EcoCommand) -> ContextAction {
    ContextAction::Ecology(command)
}

fn import(label: &'static str, title: &str, source: TodoSource, reminder: ImportReminder) -> MenuRow {
    MenuRow::accent(label, eco(EcoCommand::Import(title.to_owned(), source, reminder)))
}

fn web_url(text: &str) -> bool {
    text.split_once("://").is_some_and(|(s, _)| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"))
        && !text.chars().any(|c| c.is_control() || c.is_whitespace())
        && url::Url::parse(text).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

pub(super) fn source_row(source: &TodoSource) -> Option<MenuRow> {
    match source {
        TodoSource::Link { url } if web_url(url) => Some(MenuRow::command(
            "打开关联链接", eco(EcoCommand::OpenLink(url.clone())))),
        TodoSource::File { path } if std::path::Path::new(path).is_absolute() => Some(MenuRow::command(
            "在资源管理器中显示文件", eco(EcoCommand::RevealFile(path.clone())))),
        TodoSource::Mail { account_id, uid } if !account_id.is_empty() && *uid != 0 && u32::try_from(*uid).is_ok() =>
            Some(MenuRow::click("打开原邮件", ClickTarget::MailOpenSettings(Some((account_id.clone(), *uid))))),
        TodoSource::Agent { session_id: Some(id), agent, project } if !id.is_empty() => Some(MenuRow::command(
            "跳转到对应会话", eco(EcoCommand::JumpSession { id: id.clone(), agent: agent.clone(), project: project.clone() }))),
        _ => None,
    }
}

fn clip_item_id(target: &ClickTarget) -> Option<&str> {
    match target {
        ClickTarget::ClipRowCopy(id) | ClickTarget::ClipRowCopyBtn(id) | ClickTarget::ClipRowPaste(id)
        | ClickTarget::ClipRowExpand(id) | ClickTarget::ClipRowDelete(id) | ClickTarget::ClipRowImage(id)
        | ClickTarget::ClipImageCopy(id) | ClickTarget::ClipImageOpenExternal(id)
        | ClickTarget::ClipImageCanvas(id) => Some(id),
        _ => None,
    }
}

fn clip_rows(item: &ClipboardItem, todo: bool, expanded: bool, expandable: bool) -> Vec<MenuRow> {
    let id = &item.id;
    let image_available = item.kind == "image" && std::path::Path::new(&item.image_path).is_file();
    let can_copy = if item.kind == "image" { image_available } else { !item.text.is_empty() || !item.files.is_empty() };
    let mut rows = Vec::new();
    if can_copy {
        rows.push(MenuRow::click("复制", ClickTarget::ClipRowCopy(id.clone())));
        rows.push(MenuRow::click("粘贴", ClickTarget::ClipRowPaste(id.clone())));
    }
    if image_available {
        rows.push(MenuRow::click("外部打开", ClickTarget::ClipImageOpenExternal(id.clone())));
    } else if expanded || expandable {
        rows.push(MenuRow::click(if expanded { "收起全文" } else { "展开全文" }, ClickTarget::ClipRowExpand(id.clone())));
    }
    let text = item.text.trim();
    if todo && (!text.is_empty() || item.kind == "image" || !item.files.is_empty()) {
        let source = if web_url(text) {
            TodoSource::Link { url: text.into() }
        } else {
            TodoSource::Clipboard
        };
        let title = if text.is_empty() { clip_collapsed_title(item) } else { text.to_owned() };
        let first = import("加入待办", &title, source.clone(), ImportReminder::None);
        rows.push(if rows.is_empty() { first } else { first.separated() });
        rows.push(import("加入待办（1 小时后提醒）", &title, source, ImportReminder::Hour));
    }
    let remove = MenuRow::danger("删除记录", ContextAction::Click(Box::new(ClickTarget::ClipRowDelete(id.clone()))));
    rows.push(if rows.is_empty() { remove } else { remove.separated() });
    rows
}

fn shelf_item_index(target: &ClickTarget) -> Option<usize> {
    match target {
        ClickTarget::ShelfRow(i) | ClickTarget::ShelfToggle(i) | ClickTarget::ShelfCopyPath(i)
        | ClickTarget::ShelfReveal(i) | ClickTarget::ShelfCopyOne(i) | ClickTarget::ShelfRemove(i) => Some(*i),
        _ => None,
    }
}

fn file_rows(entry: &FileShelfEntry, todo: bool) -> Vec<MenuRow> {
    let action = |cmd| eco(EcoCommand::Shelf(entry.path.clone(), cmd));
    let mut rows = Vec::new();
    if entry.available {
        rows.push(MenuRow::command("打开文件", action(ShelfCommand::Open)));
        rows.push(MenuRow::command("在资源管理器中显示", action(ShelfCommand::Reveal)));
        rows.push(MenuRow::command("复制文件", action(ShelfCommand::Copy)));
    }
    rows.push(MenuRow::command("复制路径", ContextAction::Copy(entry.path.clone())));
    if todo {
        rows.push(import("加入待办", &format!("处理 {}", entry.name), TodoSource::File {
            path: entry.path.clone(),
        }, ImportReminder::None).separated());
    }
    rows.push(MenuRow::danger("移出暂存区", action(ShelfCommand::Remove)).separated());
    rows
}

fn mail_rows(entry: &MailEntry, open: ClickTarget, todo: bool, now: i64) -> Vec<MenuRow> {
    let key = (entry.account_id.clone(), entry.uid);
    let mut rows = vec![
        MenuRow::click("打开邮件", open),
        MenuRow::click("在设置中查看", ClickTarget::MailOpenSettings(Some(key))),
    ];
    if let Some(otp) = entry.otp.as_ref().filter(|otp| !otp.is_empty()) {
        rows.push(MenuRow::click("复制验证码", ClickTarget::MailCopyOtp(otp.clone())));
    }
    if todo {
        let source = TodoSource::Mail { account_id: entry.account_id.clone(), uid: entry.uid };
        let title = mail_title(&entry.subject);
        rows.push(import("转为待办", title, source.clone(), ImportReminder::None).separated());
        if let Some(at) = todo_data::local_time_on(now, 0, 18, 0).filter(|&at| at > now) {
            rows.push(import("转为今日待办（18:00）", title, source, ImportReminder::At(at)));
        }
    }
    rows
}

fn mail_title(subject: &str) -> &str {
    if subject.trim().is_empty() { "处理邮件" } else { subject }
}

fn link_rows(link: &LinkNotice, todo: bool) -> Vec<MenuRow> {
    let mut rows = vec![
        MenuRow::click("默认浏览器打开", ClickTarget::LinkOpenBrowser),
        MenuRow::command("复制链接地址", ContextAction::Copy(link.url.clone())),
    ];
    if todo {
        let title = if link.title.trim().is_empty() { &link.url } else { &link.title };
        rows.push(import("稍后阅读（加入待办）", title, TodoSource::Link {
            url: link.url.clone(),
        }, ImportReminder::None).separated());
    }
    rows
}

fn agent_rows(row: &AgentReceipt, todo: bool) -> Vec<MenuRow> {
    let mut rows = vec![MenuRow::click("跳转到终端 / IDE", ClickTarget::OpenAgentResult(row.id.clone(), row.epoch))];
    let summary = row.preview_text();
    if !summary.trim().is_empty() {
        rows.push(MenuRow::command("复制回复摘要", ContextAction::Copy(summary.clone())));
    }
    if todo {
        let title = if summary.trim().is_empty() { format!("跟进 {}", row.heading()) } else { summary };
        rows.push(import("转为跟进待办", &title, TodoSource::Agent {
            agent: row.agent.clone(), project: row.project.clone(), session_id: Some(row.id.clone()),
        }, ImportReminder::None).separated());
    }
    rows
}

impl IslandView {
    pub(super) fn ecology_rows(
        &self, hit: Option<&ClickTarget>, store: &ConfigStore, clipboard: &ClipboardStore,
        shelf: &FileShelfStore, links: &LinkActivityStore, mail: &MailStore,
    ) -> Option<Vec<MenuRow>> {
        let todo = store.cfg.plugin_on(todo_data::ID);
        match self.mode {
            IslandMode::LinkCard => links.viewing.as_ref().map(|link| link_rows(link, todo)),
            IslandMode::ActivityCard | IslandMode::Drawer => self.notice_ecology_rows(hit, todo, mail),
            IslandMode::Workspace => match self.active_tab {
                0 => self.mail_workspace_rows(hit, mail, todo),
                1 => {
                    if let Some(ClickTarget::ShelfContext(path)) = hit {
                        return Some(shelf.entries.iter().find(|entry| &entry.path == path)
                            .map_or_else(Vec::new, |entry| file_rows(entry, todo)));
                    }
                    if let Some(entry) = hit.and_then(shelf_item_index).and_then(|i| shelf.entries.get(i)) {
                        return Some(file_rows(entry, todo));
                    }
                    let mut rows = vec![MenuRow::click("添加文件", ClickTarget::ShelfAddFiles),
                        MenuRow::click("刷新列表", ClickTarget::ShelfRefresh)];
                    if !shelf.entries.is_empty() {
                        rows.push(MenuRow::danger("清空暂存区", eco(EcoCommand::ClearShelf)).separated());
                    }
                    Some(rows)
                }
                2 => {
                    let id = hit.and_then(clip_item_id).or(self.clip_image_preview.as_deref());
                    if let Some(id) = id {
                        let Some(item) = clipboard.items.iter().find(|item| item.id == id) else { return Some(Vec::new()) };
                        let expanded = self.clip_expanded_id.as_ref() == Some(&item.id);
                        let spec = StyleContext::current().in_region(Region::WorkspacePanel)
                            .text(TextScale::Body, TextInk::Role(TextRole::Primary));
                        let expandable = item.kind != "image" && (item.files.len() > 1 || item.text.contains('\n')
                            || self.assets.fonts.measure_width(&clip_collapsed_title(item), &spec)
                                > self.main_shell_rect.width() - 2.0 * 18.0 - 120.0);
                        return Some(clip_rows(item, todo, expanded, expandable));
                    }
                    let mut rows = vec![MenuRow::click(if clipboard.enabled { "暂停剪贴板监听" } else { "恢复剪贴板监听" },
                        ClickTarget::ClipToggleRecord)];
                    if !clipboard.items.is_empty() {
                        rows.push(MenuRow::danger("清空记录", ContextAction::Click(Box::new(ClickTarget::ClipClearAll))).separated());
                    }
                    Some(rows)
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn mail_workspace_rows(&self, hit: Option<&ClickTarget>, mail: &MailStore, todo: bool) -> Option<Vec<MenuRow>> {
        match &self.overview_sub {
            OverviewSubView::MailInbox => {
                if let Some(target @ ClickTarget::MailOpenLetter(account, uid)) = hit {
                    let entry = mail.entries.iter().find(|entry| entry.account_id == *account && entry.uid == *uid)?;
                    return Some(mail_rows(entry, target.clone(), todo, todo_data::now_ms()));
                }
                Some(vec![MenuRow::click(if self.mail_unread_only { "显示全部邮件" } else { "只看未读邮件" },
                    ClickTarget::MailToggleUnreadOnly), MenuRow::click("在设置中查看收件箱", ClickTarget::MailOpenSettings(None))])
            }
            OverviewSubView::MailReader { account_id, uid, subject, from_addr, .. } => {
                let source = TodoSource::Mail { account_id: account_id.clone(), uid: *uid };
                let mut rows = Vec::new();
                if let Some(text) = self.mail_body_view.selected_text().filter(|s| !s.trim().is_empty()) {
                    rows.push(MenuRow::command("复制选中", ContextAction::Copy(text.clone())));
                    if todo { rows.push(import("选中内容加入待办", &text, source, ImportReminder::None)); }
                } else {
                    if !from_addr.trim().is_empty() {
                        rows.push(MenuRow::click("复制发件人地址", ClickTarget::MailCopyAddr(from_addr.clone())));
                    }
                    if todo { rows.push(import("将此邮件转为待办", mail_title(subject), source, ImportReminder::None)); }
                    rows.push(MenuRow::click("在设置中打开", ClickTarget::MailOpenSettings(Some((account_id.clone(), *uid)))));
                }
                Some(rows)
            }
            _ => None,
        }
    }

    fn notice_ecology_rows(&self, hit: Option<&ClickTarget>, todo: bool, mail: &MailStore) -> Option<Vec<MenuRow>> {
        let item = self.activity_detail()?;
        match &item.payload {
            NoticePayload::Mail(entries) => {
                let entry = if let Some(ClickTarget::OpenNoticeMail(account, uid)) = hit {
                    entries.iter().find(|e| &e.account_id == account && e.uid == *uid)
                } else if let [one] = entries.as_slice() { Some(one) } else { None };
                if let Some(entry) = entry {
                    let key = (entry.account_id.clone(), entry.uid);
                    let open = if mail.entries.iter().any(|m| m.same_letter(entry)) || item.id.starts_with("mail-agent:") {
                        ClickTarget::OpenNoticeMail(key.0, key.1)
                    } else {
                        ClickTarget::MailOpenSettings(Some(key))
                    };
                    return Some(mail_rows(entry, open, todo, todo_data::now_ms()));
                }
                Some(vec![MenuRow::click("在设置中查看收件箱", ClickTarget::MailOpenSettings(None))])
            }
            NoticePayload::Agents(entries) => {
                let row = match hit {
                    Some(ClickTarget::OpenAgentResult(id, epoch) | ClickTarget::ViewAgentReceipt(id, epoch)
                        | ClickTarget::ToggleAgentResultFiles(id, epoch)) =>
                        entries.iter().find(|r| &r.id == id && r.epoch == *epoch),
                    _ if item.kind == ActivityKind::AgentResult => entries.first(),
                    _ => self.selected_agent_receipt(entries),
                };
                row.map(|r| agent_rows(r, todo))
            }
            _ => None,
        }
    }

    pub(super) fn run_ecology(
        &mut self, cmd: EcoCommand, store: &mut ConfigStore, shelf: &mut FileShelfStore, hub: &AgentHub,
    ) {
        match cmd {
            EcoCommand::Import(title, source, reminder) => {
                if !store.cfg.plugin_on(todo_data::ID) { return; }
                let now = todo_data::now_ms();
                let at = match reminder {
                    ImportReminder::None => None,
                    ImportReminder::Hour => Some(now.saturating_add(3_600_000)),
                    ImportReminder::At(at) if at > now => Some(at),
                    ImportReminder::At(_) => { self.context_menu.feedback("提醒时间已过"); return; }
                };
                let added = store.edit_todos(|list| list.add_external(&title, source, at, now));
                self.context_menu.feedback(if added { "已加入待办" } else { "无法加入待办" });
            }
            EcoCommand::Shelf(path, cmd) => {
                let Some(index) = shelf.entries.iter().position(|entry| entry.path == path) else { return; };
                match cmd {
                    ShelfCommand::Open => shelf.open_at(index),
                    ShelfCommand::Reveal => shelf.reveal_at(index),
                    ShelfCommand::Remove => shelf.remove_at(index),
                    ShelfCommand::Copy => shelf.copy_file_paths(&[path]),
                }
            }
            EcoCommand::ClearShelf => shelf.clear(),
            EcoCommand::OpenLink(url) => {
                if !web_url(&url) || !crate::link_activity::open_uri(&url) {
                    self.context_menu.feedback("无法打开关联链接");
                }
            }
            EcoCommand::RevealFile(path) => {
                if !FileShelfStore::reveal_path(&path) { self.context_menu.feedback("无法定位原文件"); }
            }
            EcoCommand::JumpSession { id, agent, project } => {
                if !hub.reopen_todo_session(&id, &agent, &project) { self.context_menu.feedback("未找到对应会话窗口"); }
            }
        }
    }
}
