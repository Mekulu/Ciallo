use crate::design::{context::UiCtx as StyleContext, text::{TextInk, TextScale}};
use crate::graphics::theme::{self, SurfaceRole, TextRole};
use super::*;
use crate::pet_sprite::{self, SCALES};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Out, Scale(usize), Walk, Look, Reset, Use(String), Folder, Refresh, Download,
}

impl SettingsPanel {
    pub(super) fn apply_pet(&mut self, action: Action, store: &mut ConfigStore, live: &mut LiveSources) {
        match action {
            Action::Out => {
                store.cfg.out = !store.cfg.out;
                self.nudge_switch("pet.out", store.cfg.out);
            }
            Action::Scale(index) => {
                store.cfg.scale = SCALES[index];
                self.nudge_seg("pet.scale", index);
            }
            Action::Walk => {
                store.cfg.walk = !store.cfg.walk;
                self.nudge_switch("pet.walk", store.cfg.walk);
            }
            Action::Look => {
                store.cfg.look = !store.cfg.look;
                self.nudge_switch("pet.look", store.cfg.look);
            }
            Action::Reset => {
                store.cfg.x = None;
                store.cfg.y = None;
            }
            Action::Use(id) => {
                if live.pets.get(&id).and_then(|pet| pet.thumbnail()).is_none() { return; }
                live.load_pet_avatar(&id);
                store.cfg.pet = id;
            }
            Action::Folder => {
                let directory: &Path = &live.pets.directory;
                if std::fs::create_dir_all(directory).is_ok() {
                    crate::jump_native::shell_open(&directory.to_string_lossy(), None);
                }
                return;
            }
            Action::Refresh => {
                live.pets.refresh();
                live.load_pet_avatar(&store.cfg.pet);
                return;
            }
            Action::Download => {
                crate::jump_native::shell_open(crate::pet_catalog::GALLERY, None);
                return;
            }
        }
        store.save();
    }

    pub(super) fn draw_look_body(&mut self, sub: usize, canvas: &Canvas, assets: &AssetLibrary, x: f32,
        y: f32, w: f32, store: &ConfigStore, live: &LiveSources, quota: &QuotaStore) -> f32 {
        match sub {
            0 => self.draw_look_island_subtab(canvas, assets, x, y, w, store),
            1 => self.draw_look_tasklet_subtab(canvas, assets, x, y, w, store, quota),
            _ => self.draw_pet_settings(canvas, assets, x, y, w, store, live),
        }
    }

    fn draw_pet_settings(&mut self, canvas: &Canvas, assets: &AssetLibrary, x: f32, y: f32, w: f32,
        store: &ConfigStore, live: &LiveSources) -> f32 {
        let design_ctx = StyleContext::current();
        let cfg = &store.cfg;
        let fonts = &assets.fonts;
        let label = design_ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary));
        let note = design_ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
        let selected = live.pets.get(&cfg.pet);
        theme::draw_surface(canvas, Rect::from_xywh(x, y, w, 210.0), 15.0, SurfaceRole::GroupCard);
        if selected.is_some() {
            self.draw_switch_row(canvas, assets, x, y, w, "放到桌面上", "也可以从主岛概览拖出",
                "pet.out", cfg.out, SettingsAction::Pet(Action::Out), false);
        } else {
            fonts.draw_text(canvas, "放到桌面上", x + 14.0, y + 10.0, w - 28.0, &label);
            fonts.draw_text(canvas, "先选择一个已安装形象", x + 14.0, y + 30.0, w - 28.0, &note);
        }
        let mut divider = Paint::default();
        divider.set_color(theme::separator(17));
        canvas.draw_line((x + 14.0, y + 54.0), (x + w - 14.0, y + 54.0), &divider);
        fonts.draw_text_centered_y(canvas, "宠物大小", x + 14.0, y + 78.0, 100.0, &label);
        let has_custom_pos = cfg.x.is_some() || cfg.y.is_some();
        self.draw_notice_action(canvas, assets, Rect::from_xywh(x + w - 285.0, y + 64.0, 120.0, 28.0),
            "重置桌面位置", SettingsAction::Pet(Action::Reset), has_custom_pos);
        let hovered = (0..3).find(|&i| self.hovered == Some(SettingsAction::Pet(Action::Scale(i))));
        let size = pet_sprite::size_index(cfg.scale);
        let control = Rect::from_xywh(x + w - 155.0, y + 64.0, 141.0, 28.0);
        if self.liquid.enabled() && self.collect_hits {
            let track = Rect::from_xywh(control.left + 15.0, control.top + 8.0, control.width() - 30.0, 4.0);
            let mut visible = control;
            if visible.intersect(self.viewport_rect) {
                self.liquid.range(canvas, "pet.scale", visible, track, 3, size, hovered.is_some());
            }
            let item_width = control.width() / 3.0;
            for (i, label) in ["小", "中", "大"].iter().enumerate() {
                let hit = Rect::from_xywh(control.left + i as f32 * item_width, control.top, item_width, control.height());
                let cx = track.left + track.width() * i as f32 / 2.0;
                fonts.draw_text_centered_y(canvas, label, cx - 10.0, control.bottom - 4.0, 20.0,
                    &design_ctx.text(TextScale::Caption, TextInk::Color(if i == size { theme::text(TextRole::Primary) } else { theme::text(TextRole::Tertiary) })).align(TextAlign::Center));
                self.push_viewport_btn(hit, SettingsAction::Pet(Action::Scale(i)));
            }
        } else {
            for (i, rect) in self.draw_seg_control(canvas, assets, "pet.scale", control, &["小", "中", "大"], size, hovered)
                .into_iter().enumerate() {
                self.push_viewport_btn(rect, SettingsAction::Pet(Action::Scale(i)));
            }
        }
        self.draw_switch_row(canvas, assets, x, y + 102.0, w, "空闲自由散步", "偶尔在桌面上走动",
            "pet.walk", cfg.walk, SettingsAction::Pet(Action::Walk), true);
        if selected.is_some_and(|pet| pet.version == 2) {
            self.draw_switch_row(canvas, assets, x, y + 156.0, w, "视线跟随光标", "空闲时看向附近的鼠标",
                "pet.look", cfg.look, SettingsAction::Pet(Action::Look), true);
        } else {
            canvas.draw_line((x + 14.0, y + 156.0), (x + w - 14.0, y + 156.0), &divider);
            fonts.draw_text(canvas, "视线跟随光标", x + 14.0, y + 166.0, w - 28.0, &label);
            fonts.draw_text(canvas, "需要 v2 精灵图", x + 14.0, y + 186.0, w - 28.0, &note);
        }
        let mut top = y + 226.0;
        fonts.draw_text(canvas, "已安装形象", x + 2.0, top + 5.0, 130.0, &label);
        for (right, width, title, action) in [
            (0.0, 88.0, "下载精灵", Action::Download),
            (96.0, 88.0, "打开目录", Action::Folder),
            (192.0, 66.0, "刷新", Action::Refresh),
        ] {
            self.draw_notice_action(canvas, assets, Rect::from_xywh(x + w - right - width, top, width, 27.0),
                title, SettingsAction::Pet(action), true);
        }
        top += 36.0;
        fonts.draw_text(canvas, "下载后解压到宠物目录，再刷新列表。", x + 2.0, top, w - 4.0, &note);
        top += 24.0;
        if live.pets.pets.is_empty() {
            fonts.draw_text(canvas, "还没有安装形象", x + 2.0, top, w - 4.0, &note);
            return top + 30.0;
        }
        let row_h = 62.0;
        theme::draw_surface(canvas, Rect::from_xywh(x, top, w, row_h * live.pets.pets.len() as f32), 15.0, SurfaceRole::GroupCard);
        for (i, pet) in live.pets.pets.iter().enumerate() {
            let row_y = top + i as f32 * row_h;
            if row_y + row_h <= self.viewport_rect.top || row_y >= self.viewport_rect.bottom { continue; }
            if i > 0 { canvas.draw_line((x + 68.0, row_y), (x + w - 14.0, row_y), &divider); }
            let portrait = Rect::from_xywh(x + 12.0, row_y + 9.0, 44.0, 44.0);
            let image = pet.thumbnail();
            if let Some(image) = image {
                canvas.save();
                canvas.clip_rrect(skia_safe::RRect::new_rect_xy(portrait, 11.0, 11.0), ClipOp::Intersect, true);
                pet_sprite::draw_part(canvas, image, None, portrait);
                canvas.restore();
            }
            let text_w = (w - 154.0).max(50.0);
            fonts.draw_text(canvas, &pet.name, x + 68.0, row_y + 12.0, text_w, &label);
            let credit = match (pet.author.is_empty(), pet.description.is_empty()) {
                (true, _) => pet.description.clone(),
                (_, true) => pet.author.clone(),
                _ => format!("{}  {}", pet.author, pet.description),
            };
            fonts.draw_text(canvas, &credit, x + 68.0, row_y + 33.0, text_w, &note);
            let active = pet.id == cfg.pet && image.is_some();
            let control = Rect::from_xywh(x + w - 80.0, row_y + 17.0, 68.0, 28.0);
            if active {
                crate::primitives::draw_icon_check(canvas, control.right - 14.0, control.center_y(),
                    18.0, theme::accent(AccentRole::Blue));
            } else if image.is_some() {
                self.draw_notice_action(canvas, assets, control, "使用", SettingsAction::Pet(Action::Use(pet.id.clone())), true);
            } else {
                fonts.draw_text_centered_y(canvas, "无法加载", control.left, control.center_y(), control.width(),
                    &note.clone().align(TextAlign::Right));
            }
        }
        top + row_h * live.pets.pets.len() as f32 + 12.0
    }
}
