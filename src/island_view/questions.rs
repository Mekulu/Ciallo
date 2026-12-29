use super::*;
use crate::agent_hub::{Answer, PendingAskView, Question};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Pick(usize),
    Scroll(bool),
    Back,
    Next,
    Open,
    Submit,
    Skip,
    Collapse,
}

#[derive(Default)]
pub(super) struct Draft {
    page: usize,
    offset: usize,
    answers: Vec<Answer>,
    editing: bool,
    composing: String,
    error: &'static str,
}

impl Draft {
    fn sync(&mut self, questions: &[Question]) {
        self.answers.resize_with(questions.len(), Answer::default);
        self.page = self.page.min(questions.len().saturating_sub(1));
    }
    fn ready(&self, questions: &[Question]) -> bool {
        self.answers.len() == questions.len()
            && questions
                .iter()
                .zip(&self.answers)
                .all(|(q, a)| !a.text(q).trim().is_empty())
    }
    fn pick(&mut self, q: &Question, i: usize) {
        self.error = "";
        let a = &mut self.answers[self.page];
        self.editing = i == q.options.len() && q.custom;
        self.composing.clear();
        if self.editing {
            if !q.multi && !a.other.trim().is_empty() {
                a.selected.clear();
            }
        } else if i < q.options.len() {
            if !q.multi {
                a.selected.clear();
                a.other.clear();
            }
            if !a.selected.insert(i) {
                a.selected.remove(&i);
            }
        }
    }
    fn scroll(&mut self, q: &Question, down: bool) {
        let end = q.options.len().saturating_sub(3);
        self.offset = if down {
            (self.offset + 1).min(end)
        } else {
            self.offset.saturating_sub(1)
        };
    }
}

impl IslandView {
    pub(super) fn active_ask(&self, hub: &AgentHub) -> Option<PendingAskView> {
        let id = self
            .activity_detail()
            .and_then(|item| item.id.strip_prefix("agent:ask:")?.parse().ok())
            .or(self.shown_ask)
            .or_else(|| hub.pending_id())?;
        hub.ask(id)
    }

    fn close_question(&mut self, main_w: f32) {
        if self.mode == IslandMode::Drawer {
            self.close_drawer_detail(main_w);
        } else {
            self.set_mode(IslandMode::Archipelago, main_w);
        }
    }

    pub(super) fn question_action(&mut self, key: crate::agent_hub::AskKey, action: Action, hub: &AgentHub, main_w: f32) {
        let id = key.id;
        let Some(ask) = self
            .active_ask(hub)
            .filter(|a| a.key() == key && !a.sending && !a.questions.is_empty())
        else {
            return;
        };
        let d = self.question_drafts.entry(id).or_default();
        d.sync(&ask.questions);
        let q = &ask.questions[d.page];
        d.error = "";
        match action {
            Action::Pick(i) => {
                d.pick(q, i);
                if d.editing {
                    self.notice_focus_request = true;
                }
            }
            Action::Scroll(down) => d.scroll(q, down),
            Action::Next | Action::Back => {
                d.page = if action == Action::Next {
                    (d.page + 1).min(ask.questions.len() - 1)
                } else {
                    d.page.saturating_sub(1)
                };
                d.offset = 0;
                d.editing = false;
                d.composing.clear();
            }
            Action::Collapse => self.close_question(main_w),
            Action::Open => {
                if !d.composing.is_empty() { return; }
                if hub.open_notice(&ask) {
                    self.close_question(main_w);
                } else {
                    d.error = "未找到客户端，已保留答案";
                }
            }
            Action::Submit | Action::Skip => {
                let skip = action == Action::Skip;
                if (skip && !ask.can_skip()) || !d.composing.is_empty() || (!skip && !d.ready(&ask.questions)) {
                    return;
                }
                if ask.direct {
                    let ok = if skip {
                        hub.skip_questions(id)
                    } else {
                        hub.submit_questions(id, &d.answers)
                    };
                    if ok {
                        self.question_drafts.remove(&id);
                        self.close_question(main_w);
                    } else {
                        d.error = "请求已失效，请在客户端确认";
                    }
                } else {
                    let answer = if skip {
                        None
                    } else {
                        d.answers.first().cloned()
                    };
                    if !hub.begin_native_reply(ask, answer) {
                        d.error = "未能提交，已保留答案";
                    }
                }
            }
        }
    }

    fn question_layout(&self, q: &Question, width: f32) -> (TextSpec, f32, f32) {
        let title = StyleContext::current().text(TextScale::Heading,
            TextInk::Role(TextRole::Primary)).emphasized(true);
        let wrap = self.assets.fonts.measure_width(&q.text, &title) > width - 40.0 || q.text.contains('\n');
        let row_h = if q.options.iter().any(|(_, note)| !note.is_empty()) { 44.0 } else { 36.0 };
        (title, if wrap { 94.0 } else { 75.0 }, row_h)
    }

    pub(super) fn form_height(&self, ask: &PendingAskView) -> f32 {
        let page = self.question_drafts.get(&ask.ask_id).map_or(0, |d| d.page);
        ask.questions.get(page).map_or_else(|| self.approval_height(ask), |q| {
            let (_, top, row_h) = self.question_layout(q, (self.viewport.1 - self.viewport.0).min(424.0));
            top + row_h * q.options.len().min(3) as f32 + if q.custom { 91.0 } else { 53.0 }
        })
    }

    pub(super) fn question_input(
        &mut self,
        event: &InputEvent,
        hub: &AgentHub,
        main_w: f32,
    ) -> bool {
        if self.mode != IslandMode::AgentAsk
            && !(self.mode == IslandMode::Drawer && self.viewing(IslandMode::AgentAsk))
        {
            return false;
        }
        if !matches!(
            event,
            InputEvent::TextInput(_)
                | InputEvent::ImeComposing(_)
                | InputEvent::KeyBackspace
                | InputEvent::KeyEnter
                | InputEvent::KeyArrowUp
                | InputEvent::KeyArrowDown
                | InputEvent::MouseWheel(_)
                | InputEvent::WindowBlur
                | InputEvent::KeyEscape
        ) {
            return false;
        }
        let Some(ask) = self
            .active_ask(hub)
            .filter(|a| !a.sending && !a.questions.is_empty())
        else {
            return false;
        };
        let d = self.question_drafts.entry(ask.ask_id).or_default();
        d.sync(&ask.questions);
        let q = &ask.questions[d.page];
        let a = &mut d.answers[d.page];
        match event {
            InputEvent::WindowBlur => {
                d.editing = false;
                d.composing.clear();
                return false;
            }
            InputEvent::KeyEscape => {
                let was_editing = d.editing;
                d.editing = false;
                d.composing.clear();
                return was_editing;
            }
            InputEvent::TextInput(s) if d.editing => {
                let before = a.other.len();
                let n = 2000usize.saturating_sub(a.other.chars().count());
                a.other
                    .extend(s.chars().filter(|c| !c.is_control()).take(n));
                if !q.multi && a.other.len() > before {
                    a.selected.clear();
                }
                d.composing.clear();
            }
            InputEvent::ImeComposing(s) if d.editing => d.composing.clone_from(s),
            InputEvent::KeyBackspace if d.editing && d.composing.is_empty() => {
                a.other.pop();
            }
            InputEvent::MouseWheel(delta) => d.scroll(q, *delta < 0.0),
            InputEvent::KeyArrowUp | InputEvent::KeyArrowDown
                if !d.editing && !q.multi && !q.options.is_empty() =>
            {
                let i = a.selected.first().copied().map_or(0, |i| {
                    if matches!(event, InputEvent::KeyArrowUp) {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(q.options.len() - 1)
                    }
                });
                d.pick(q, i);
                d.offset = d.offset.min(i).max(i.saturating_sub(2));
            }
            InputEvent::KeyEnter if d.composing.is_empty() => {
                let action = if d.page + 1 < ask.questions.len() {
                    Action::Next
                } else {
                    Action::Submit
                };
                self.question_action(ask.key(), action, hub, main_w);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn draw_questions(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        ask: &PendingAskView,
        interactive: bool,
    ) {
        let ctx = StyleContext::current();
        let assets = self.assets.clone();
        let fonts = &assets.fonts;
        if interactive && !ask.sending {
            self.register_btn(rect, 32.0, ClickTarget::Question(ask.key(), Action::Open));
        }
        let page = self.question_drafts.get(&ask.ask_id).map_or(0, |d| d.page)
            .min(ask.questions.len() - 1);
        let (title, top_offset, row_h) = self.question_layout(&ask.questions[page], rect.width());
        let d = self.question_drafts.entry(ask.ask_id).or_default();
        d.sync(&ask.questions);
        let q = &ask.questions[d.page];
        let a = &d.answers[d.page];
        let page = d.page;
        let total = ask.questions.len();
        let count = q.options.len();
        let offset = d.offset.min(count.saturating_sub(3));
        let ready = d.ready(&ask.questions) && d.composing.is_empty();
        let x = rect.left + 14.0;
        let y = rect.top;
        let w = rect.width() - 28.0;
        let right = x + w;
        let tint = crate::quota_data::agent_style(&ask.agent).1;
        let primary = ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let secondary = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        let ink = theme::text(TextRole::Secondary);
        let mut hits = Vec::new();
        assets
            .icons
            .draw_agent(canvas, &ask.agent, x + 15.0, y + 25.0, 19.0, tint);
        let header = AgentHub::agent_display_name(&ask.agent);
        let hw = fonts.measure_width(header, &primary).ceil() + 4.0;
        fonts.draw_text_centered_y(canvas, header, x + 33.0, y + 25.0, hw, &primary);
        let mut meta = Vec::new();
        if !ask.project.is_empty() { meta.push(ask.project.clone()); }
        if total > 1 { meta.push(format!("{} / {}", page + 1, total)); }
        if q.multi { meta.push("可多选".into()); }
        fonts.draw_text_centered_y(
            canvas,
            &meta.join(" · "),
            x + 36.0 + hw,
            y + 25.0,
            (w - hw - 68.0).max(1.0),
            &secondary.clone().align(TextAlign::Right),
        );
        let close = Rect::from_xywh(right - 26.0, y + 11.0, 28.0, 28.0);
        let collapse = ClickTarget::Question(ask.key(), Action::Collapse);
        if self.hovered.as_ref() == Some(&collapse) {
            theme::draw_surface(canvas, close, 14.0, SurfaceRole::HoverSurface);
        }
        crate::primitives::draw_icon_close(canvas, close.center_x(), close.center_y(), 13.0, ink);
        hits.push((close, collapse));
        fonts.draw_text(canvas, &q.text, x + 6.0, y + 47.0, (w - 12.0).max(1.0), &title.max_lines(2));
        let top = y + top_offset;
        let rw = w - if count > 3 { 32.0 } else { 0.0 };
        let text_spec = ctx.text(TextScale::Label, TextInk::Role(TextRole::Primary));
        for i in offset..(offset + 3).min(count) {
            let row = Rect::from_xywh(x, top + (i - offset) as f32 * row_h, rw, row_h - 2.0);
            let target = ClickTarget::Question(ask.key(), Action::Pick(i));
            let selected = a.selected.contains(&i);
            if self.hovered.as_ref() == Some(&target) {
                theme::draw_surface(canvas, row, 11.0, SurfaceRole::HoverSurface);
            }
            let (option, note) = &q.options[i];
            if i != offset {
                super::notifications::hairline(canvas, row, 7.0, theme::divider());
            }
            let cy = row.center_y();
            fonts.draw_text_centered_y(
                canvas,
                option,
                x + 7.0,
                cy - if note.is_empty() { 0.0 } else { 8.0 },
                rw - 40.0,
                &text_spec,
            );
            if !note.is_empty() {
                fonts.draw_text_centered_y(canvas, note, x + 7.0, cy + 8.0, rw - 40.0, &secondary);
            }
            if selected {
                crate::primitives::draw_icon_check(canvas, row.right - 16.0, cy, 14.0, tint);
            }
            hits.push((row, target));
        }
        if count > 3 {
            for (down, top, enabled) in [
                (false, top, offset > 0),
                (true, top + 2.0 * row_h, offset + 3 < count),
            ] {
                let r = Rect::from_xywh(right - 28.0, top, 28.0, row_h - 2.0);
                fonts.draw_text_centered_y(
                    canvas,
                    if down { "↓" } else { "↑" },
                    r.left,
                    r.center_y(),
                    r.width(),
                    &ctx.text(
                        TextScale::Heading,
                        TextInk::Role(if enabled {
                            TextRole::Primary
                        } else {
                            TextRole::Tertiary
                        }),
                    )
                    .align(TextAlign::Center),
                );
                hits.push((r, if enabled {
                    ClickTarget::Question(ask.key(), Action::Scroll(down))
                } else { ClickTarget::PassiveToolbarControl }));
            }
            hits.push((Rect::from_xywh(right - 30.0, top + row_h, 30.0, row_h), ClickTarget::PassiveToolbarControl));
            fonts.draw_text_centered_y(
                canvas,
                &format!("{}/{}", offset + 1, count - 2),
                right - 31.0,
                top + 1.5 * row_h,
                33.0,
                &secondary.clone().align(TextAlign::Center),
            );
        }
        let bottom = rect.bottom - 14.0;
        if q.custom {
            let r = Rect::from_xywh(x, bottom - 74.0, w, 32.0);
            theme::draw_surface(
                canvas,
                r,
                16.0,
                if d.editing {
                    SurfaceRole::ActivePill
                } else {
                    SurfaceRole::NestedCard
                },
            );
            if d.editing && interactive {
                self.question_anchor = Some((r.left + 12.0, r.bottom));
            }
            let placeholder = !d.editing && a.other.is_empty();
            let mut value = if placeholder {
                "自行填写回复".into()
            } else if d.editing {
                format!("{}{}│", a.other, d.composing)
            } else {
                a.other.clone()
            };
            if d.editing {
                let start = value
                    .char_indices()
                    .rev()
                    .nth(60)
                    .map(|(idx, _)| idx)
                    .unwrap_or(0);
                value.drain(..start);
                let max_w = (w - 24.0).max(1.0);
                if fonts.measure_width(&value, &text_spec) > max_w {
                    let boundaries: Vec<usize> = value.char_indices().map(|(i, _)| i).collect();
                    let mut lo = 0usize;
                    let mut hi = boundaries.len();
                    while lo < hi {
                        let mid = (lo + hi) / 2;
                        let slice = &value[boundaries[mid]..];
                        if fonts.measure_width(slice, &text_spec) > max_w {
                            lo = mid + 1;
                        } else {
                            hi = mid;
                        }
                    }
                    let trim = boundaries.get(lo).copied().unwrap_or(value.len());
                    value.drain(..trim);
                }
            }
            fonts.draw_text_centered_y(
                canvas,
                &value,
                r.left + 12.0,
                r.center_y(),
                r.width() - 24.0,
                if placeholder { &secondary } else { &text_spec },
            );
            hits.push((r, ClickTarget::Question(ask.key(), Action::Pick(count))));
        }
        let error = if d.error.is_empty() {
            ask.reply_error
        } else {
            d.error
        };
        if interactive && !ask.sending {
            for (r, t) in hits {
                self.register_btn(r, 10.0, t);
            }
        }
        let last = page + 1 == total;
        let left_end = right - if ask.can_skip() { 206.0 } else { 112.0 };
        let mut status_x = x + 2.0;
        if page > 0 {
            let r = Rect::from_xywh(x, bottom - 34.0, 68.0, 34.0);
            let back_target = ClickTarget::Question(ask.key(), Action::Back);
            let back_hov = self.hovered.as_ref() == Some(&back_target);
            if back_hov {
                theme::draw_surface(canvas, r, 14.0, SurfaceRole::HoverSurface);
            }
            fonts.draw_text_centered_y(
                canvas,
                "上一题",
                r.left + 5.0,
                r.center_y(),
                60.0,
                &ctx.text(TextScale::Caption, TextInk::Role(if back_hov { TextRole::Primary } else { TextRole::Secondary })),
            );
            if interactive && !ask.sending {
                self.register_btn(r, 14.0, back_target);
            }
            status_x = r.right + 6.0;
        }
        if !error.is_empty() {
            let err_w = (left_end - status_x - 4.0).max(24.0);
            fonts.draw_text_centered_y(
                canvas,
                error,
                status_x,
                bottom - 17.0,
                err_w,
                &ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Orange)),
            );
        }
        for (action, text, r, enabled) in [
            (
                Action::Skip,
                "跳过",
                Rect::from_xywh(right - 204.0, bottom - 36.0, 84.0, 36.0),
                true,
            ),
            (
                if last { Action::Submit } else { Action::Next },
                if ask.sending {
                    "处理中…"
                } else if last {
                    "发送"
                } else {
                    "下一题"
                },
                Rect::from_xywh(right - 104.0, bottom - 36.0, 104.0, 36.0),
                !last || ready,
            ),
        ] {
            let target = ClickTarget::Question(ask.key(), action);
            let on = enabled && !ask.sending;
            if action == Action::Skip {
                if !ask.can_skip() { continue; }
                if self.hovered.as_ref() == Some(&target) {
                    theme::draw_surface(canvas, r, 18.0, SurfaceRole::HoverSurface);
                }
                fonts.draw_text_centered_y(canvas, text, r.left, r.center_y(), r.width(),
                    &ctx.text(TextScale::Label, TextInk::Role(TextRole::Secondary)).align(TextAlign::Center));
                if interactive && on { self.register_btn(r, 18.0, target); }
                continue;
            }
            let style = ButtonStyle::themed(if !on {
                ButtonRole::Glass
            } else {
                ButtonRole::Solid
            });
            let label = if on {
                style.label_ink()
            } else {
                TextInk::Role(TextRole::Tertiary)
            };
            self.liquid.button_with(
                canvas,
                target.clone(),
                r,
                18.0,
                style,
                self.hovered.as_ref() == Some(&target),
                interactive && on,
                |c, b| {
                    fonts.draw_text_centered_y(
                        c,
                        text,
                        b.left,
                        b.center_y(),
                        b.width(),
                        &ctx.text(TextScale::Label, label).align(TextAlign::Center),
                    );
                },
            );
            if interactive && !ask.sending {
                self.register_btn(r, 18.0, if on { target } else { ClickTarget::PassiveToolbarControl });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn approval_card_prioritizes_local_decisions_and_scrolls_unabridged_commands() {
        use crate::{config::ShellMaterial, graphics::surface::with_material};
        let mut island = IslandView::new(crate::assets::AssetLibrary::load(), 264.0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((424, 360)).unwrap();
        for command in ["cargo build".to_string(), "echo first\n".repeat(60) + "echo last"] {
            let hub = AgentHub::new(0);
            hub.set_approval_visible(true);
            let event = json!({"session_id":"approval-preview","tool_name":"Bash",
                "hook_event_name":"PermissionRequest","tool_input":{"command":command}});
            let (tx, rx) = std::sync::mpsc::channel();
            let id = hub.add_pending_ask("claude", &event, tx, 60).unwrap();
            let ask = hub.ask(id).unwrap();
            assert_eq!(ask.detail, command);
            for material in [ShellMaterial::Plain, ShellMaterial::DarkGlass, ShellMaterial::LiquidGlass] {
                with_material(material, || {
                    island.buttons.clear();
                    let h = island.form_height(&ask);
                    let long = command.contains('\n');
                    assert_eq!(h, if long { 340.0 } else { 146.0 });
                    island.notice_scroll = f32::MAX;
                    island.render_agent_ask_card(surface.canvas(), Rect::from_wh(424.0, h), &hub, true);
                    assert_eq!(island.notice_scroll > 0.0, long);
                    assert_eq!(island.notice_scroll, island.notice_scroll_max);
                    let target = |action| Some(ClickTarget::AgentAskDecision(ask.key(), action));
                    for (x, y) in [(27., 26.), (68., 18.), (118., 70.), (3., 70.), (212., h - 32.)] {
                        assert_eq!(island.hit_test_buttons(x, y), target("answer"));
                    }
                    assert_eq!(island.hit_test_buttons(105., h - 32.), target("deny"));
                    assert_eq!(island.hit_test_buttons(315., h - 32.), target("allow"));
                    assert_eq!(island.hit_test_buttons(0., 0.), None);
                    assert!(rx.try_recv().is_err());
                });
            }
        }
    }

    #[test]
    fn form_survives_blur_and_only_submits_once() {
        use crate::window::DualHost;
        let mut app = crate::AppHost::new(false);
        app.hub.set_approval_visible(true);
        app.store.cfg.multi_island = true;
        let event = json!({"session_id":"test-question","tool_use_id":"q",
        "cwd":"D:/Projects/Ciallo","hook_event_name":"PermissionRequest",
        "tool_name":"AskUserQuestion","tool_input":{"questions":[
            {"question":"你希望优先实现哪个功能？","options":[
                {"label":"通知分组","description":"同一会话的提醒显示在一起"},
                {"label":"消息预览","description":"在侧岛显示问题摘要"}]}
        ]}});
        let (tx, rx) = std::sync::mpsc::channel();
        let id = app.hub.add_pending_ask("claude", &event, tx, 60).unwrap();
        app.hub.ingest_hook("claude", &event, None);
        assert_eq!(app.hub.live_ids(), vec![id]);
        assert_eq!(app.hub.popup(), Some(id));
        app.island.shown_ask = Some(id);
        app.island.question_height = 270.0;
        app.island.snap_mode(IslandMode::AgentAsk, 264.0);
        let key = app.hub.ask(id).unwrap().key();
        let mut empty = skia_safe::surfaces::raster_n32_premul((424, 270)).unwrap();
        app.island.render_agent_ask_card(empty.canvas(), Rect::from_wh(424.0, 270.0), &app.hub, true);
        assert_eq!(app.island.hit_test_buttons(10., 100.), Some(ClickTarget::Question(key, Action::Open)));
        assert_eq!(app.island.hit_test_buttons(364., 239.), Some(ClickTarget::PassiveToolbarControl));
        app.island.question_action(key, Action::Pick(1), &app.hub, 264.0);
        app.on_island_input(InputEvent::WindowBlur);
        assert_eq!(app.island.mode, IslandMode::Archipelago);
        assert_eq!(app.hub.popup(), None);
        assert!(rx.try_recv().is_err());
        app.sources.sync_agent_and_downloads(
            &app.hub,
            &app.quota.usage.receipt_rounds,
            &app.downloads,
            &mut app.engine,
            0.016,
            false,
        );
        let layout = app.engine.tick(0.016, false, false, false, false);
        assert!(layout.right_visible.contains(&format!("agent:ask:{id}")));
        let home = app.island.compact_base_rect(264.0);
        app.island.side_seats = app.island.arrange_side_seats(home, &layout, &app.engine);
        app.island
            .open_seated_activity(app.engine.get(&format!("agent:ask:{id}")), &app.store);
        assert_eq!(app.island.mode, IslandMode::AgentAsk);
        assert_eq!(app.island.active_ask(&app.hub).unwrap().ask_id, id);
        let mut surface = skia_safe::surfaces::raster_n32_premul((848, 508)).unwrap();
        surface.canvas().clear(Color::BLACK);
        surface.canvas().scale((2.0, 2.0));
        app.island.render_agent_ask_card(
            surface.canvas(),
            Rect::from_wh(424.0, 254.0),
            &app.hub,
            true,
        );
        assert_eq!(
            app.island.hit_test_buttons(364.0, 222.0),
            Some(ClickTarget::Question(key, Action::Submit))
        );
        assert_eq!(
            app.island.hit_test_buttons(250.0, 222.0),
            Some(ClickTarget::Question(key, Action::Skip))
        );
        if let Some(path) = std::env::var_os("CIALLO_ASK_PREVIEW") {
            let png = surface
                .image_snapshot()
                .encode(None, skia_safe::EncodedImageFormat::PNG, 100)
                .unwrap();
            std::fs::write(path, png.as_bytes()).unwrap();
        }
        app.island
            .question_action(key, Action::Submit, &app.hub, 264.0);
        let out = rx.try_recv().unwrap().unwrap();
        assert_eq!(
            out["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]
                ["你希望优先实现哪个功能？"],
            "消息预览"
        );
        assert!(!app.hub.has_pending_ask());
        assert!(!app.hub.submit_questions(id, &[]));
    }

    #[test]
    fn multi_select_and_text_are_validated_before_reply() {
        let hub = AgentHub::new(0);
        hub.set_approval_visible(true);
        let event = json!({"session_id":"s","answerable":true,"hook_event_name":"PermissionRequest",
            "tool_name":"ask_user_question","tool_input":{"questions":[
                {"id":"a","question":"选择","multiSelect":true,"options":["A","B","C"]},
                {"id":"b","question":"名称"}]}});
        let (tx, rx) = std::sync::mpsc::channel();
        let id = hub.add_pending_ask("dsh", &event, tx, 60).unwrap();
        let q = hub.ask(id).unwrap();
        assert!(!hub.resolve_ask(id, "allow"));
        let mut d = Draft::default();
        d.sync(&q.questions);
        d.pick(&q.questions[0], 0);
        d.pick(&q.questions[0], 2);
        assert!(!hub.submit_questions(id, &d.answers));
        d.answers[1].other = "新项目".into();
        assert!(hub.submit_questions(id, &d.answers));
        let out = rx.try_recv().unwrap().unwrap();
        assert_eq!(out["answers"][0]["selected"], json!(["A", "C"]));
        assert_eq!(out["answers"][1]["custom"], "新项目");
    }

    #[test]
    fn direct_skip_and_custom_input_focus_preserve_expected_state() {
        let mut app = crate::AppHost::new(false);
        app.hub.set_approval_visible(true);
        let event = json!({"session_id":"test-skip","tool_use_id":"q2",
            "cwd":"D:/Projects/Ciallo","hook_event_name":"PermissionRequest",
            "tool_name":"AskUserQuestion","tool_input":{"questions":[
                {"question":"需要跳过测试吗？","options":["是","否"]}]}});
        let (tx, rx) = std::sync::mpsc::channel();
        let id = app.hub.add_pending_ask("claude", &event, tx, 60).unwrap();
        app.island.shown_ask = Some(id);
        app.island.snap_mode(IslandMode::AgentAsk, 264.0);
        // Pick option 0, then click custom input without typing: option 0 stays selected.
        let key = app.hub.ask(id).unwrap().key();
        app.island.question_action(key, Action::Pick(0), &app.hub, 264.0);
        app.island.question_action(key, Action::Pick(2), &app.hub, 264.0);
        assert!(app.island.question_drafts[&id].answers[0].selected.contains(&0));
        // Typing clears single-select option cleanly.
        assert!(app.island.question_input(&InputEvent::TextInput("自定义".into()), &app.hub, 264.0));
        assert!(app.island.question_drafts[&id].answers[0].selected.is_empty());
        assert_eq!(app.island.question_drafts[&id].answers[0].other, "自定义");
        // Pressing Escape exits editing first without collapsing the card.
        assert!(app.island.question_input(&InputEvent::KeyEscape, &app.hub, 264.0));
        assert!(!app.island.question_drafts[&id].editing);
        // Clicking Skip directly denies AskUserQuestion without requiring window switch.
        app.island.question_action(key, Action::Skip, &app.hub, 264.0);
        let out = rx.try_recv().unwrap().unwrap();
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert!(!app.hub.has_pending_ask());
    }
}
