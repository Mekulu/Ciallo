use super::*;
use crate::{
    island_view::text_field::{Field,FieldStyle},
    translation::{Phase,Translation,api::{Custom,Protocol,Provider}},
    window::InputEvent,
};

#[path = "translation_select.rs"]
mod select;
use select::{Menu, Picker};
const URL:usize=0;
const MODEL:usize=1;
const KEY:usize=2;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Action {
    Toggle(Picker), Dismiss,
    Select(Provider), Format(Protocol), Focus(usize), ClearKey, Save, Test,
}

#[derive(Default)]
pub(super) struct Editor {
    menu: Menu,
    draft:Option<Draft>,
    focus:Option<usize>,
    anchor:Option<(f32,f32)>,
    error:Option<String>,
    pub(super) test:Translation,
}

#[derive(Default)]
struct Draft {
    fields:[Field;3],
    protocol: Protocol,
    clear:bool,
    dirty:bool,
}

impl Draft {
    fn new(api:&Custom)->Self {
        let mut draft=Self {protocol:api.protocol,..Default::default()};
        draft.fields[URL].text.clone_from(&api.url);
        draft.fields[MODEL].text.clone_from(&api.model);
        for field in &mut draft.fields {field.caret=field.text.len();}
        draft
    }

    fn matches_key(&self,api:&Custom)->bool {
        !self.clear && api.has_key && self.protocol==api.protocol && self.fields[URL].text.trim()==api.url
    }

    fn save(&self,old:&Custom)->Result<Custom,String> {
        let mut cfg=Custom {protocol:self.protocol,url:self.fields[URL].text.trim().into(),
            model:self.fields[MODEL].text.trim().into(),has_key:false};
        cfg.save_key(old,&self.fields[KEY].text,self.clear)?;
        Ok(cfg)
    }

    fn mask(&self)->Field {
        let f=&self.fields[KEY];
        Field {text:"•".repeat(f.text.chars().count()),selected:f.selected,
            caret:f.text[..f.caret].chars().count()*'•'.len_utf8(),preedit:"•".repeat(f.preedit.chars().count())}
    }
}

impl Editor {
    pub(super) fn picking(&self) -> bool { self.menu.open }

    pub(super) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        self.test.poll() | self.menu.tick(dt, reduced)
    }

    pub(super) fn blur(&mut self) {
        if let (Some(i),Some(draft))=(self.focus.take(),&mut self.draft) {
            draft.fields[i].blur();
        }
        self.anchor=None;
    }
}

impl SettingsPanel {
    pub(crate) fn reset_translation_editor(&mut self) {
        self.translation=Editor::default();
        self.translation_email_invalid=false;
    }

    pub(crate) fn translation_ime_anchor(&self)->Option<(f32,f32)> {
        if self.active_tab!=PLUGINS_TAB || self.plugin_detail!=Some("translation") {return None;}
        self.translation.anchor
    }

    pub(crate) fn translation_key(&mut self,event:&InputEvent,store:&mut ConfigStore)->bool {
        if self.active_tab!=PLUGINS_TAB || self.plugin_detail!=Some("translation") {return false;}
        if self.translation.menu.open {
            return self.translation_menu_key(event, store);
        }
        let ed=&mut self.translation;
        let (Some(i),Some(draft))=(ed.focus,&mut ed.draft) else {return false;};
        match event {
            InputEvent::KeyEscape=>ed.blur(),
            InputEvent::KeyEnter if draft.fields[i].preedit.is_empty()=>self.apply_translation_action(Action::Save,store),
            InputEvent::KeyEnter=>{},
            _=>{
                let field=&mut draft.fields[i];
                let before=field.text.clone();
                if !field.on_key(event,if i==MODEL {256} else {2048}) {return false;}
                if field.text!=before {
                    draft.dirty=true;
                    ed.error=None;
                    ed.test.clear();
                    // A pasted, unsaved secret must never follow an endpoint edit.
                    if i==URL { draft.fields[KEY]=Field::default(); }
                }
            }
        }
        true
    }

    pub(super) fn apply_translation_action(&mut self,action:Action,store:&mut ConfigStore) {
        self.translation.blur();
        let cfg=&mut store.cfg.translation_api;
        match action {
            Action::Toggle(picker) => {
                let selected = match picker {
                    Picker::Service if self.translation.draft.is_some() => Action::Select(Provider::Custom),
                    Picker::Service => Action::Select(cfg.selected(store.cfg.translation_email.is_some() || self.translation_email_from_env)),
                    Picker::Protocol => Action::Format(self.translation.draft.as_ref().map_or(cfg.custom.protocol, |d| d.protocol)),
                };
                self.translation.menu.toggle(picker, selected);
            }
            Action::Dismiss => self.translation.menu.open = false,
            Action::Select(provider)=>{
                self.translation.menu.open = false;
                if provider==Provider::Custom && self.translation.draft.is_some() {return;}
                self.translation.draft=None;
                self.translation.test.clear();
                self.translation.error=None;
                self.translation_email_invalid=false;
                if provider==Provider::Custom {
                    self.translation.draft=Some(Draft::new(&cfg.custom));
                    if cfg.custom.endpoint().is_err() {return;}
                }
                cfg.provider=Some(provider);
                store.save();
            }
            Action::Format(protocol)=>{
                self.translation.menu.open = false;
                if let Some(draft)=&mut self.translation.draft {
                    if draft.protocol==protocol {return;}
                    draft.fields[KEY]=Field::default();
                    draft.protocol=protocol;
                    draft.dirty=true;
                    self.translation.test.clear();
                    self.translation.error=None;
                }
            }
            Action::Focus(i)=>{
                if let Some(draft)=&mut self.translation.draft {
                    let field=&mut draft.fields[i];
                    self.translation.focus=Some(i);
                    field.caret=field.text.len();
                }
            }
            Action::ClearKey=>{
                if let Some(draft)=&mut self.translation.draft {
                    draft.clear=true;
                    draft.fields[KEY]=Field::default();
                    draft.dirty=true;
                    self.translation.test.clear();
                    self.translation.error=None;
                }
            }
            Action::Save=>{
                let Some(draft)=&self.translation.draft else {return};
                match draft.save(&cfg.custom) {
                    Ok(api)=>{
                        self.translation.draft=Some(Draft::new(&api));
                        self.translation.error=None;
                        self.translation.test.clear();
                        cfg.custom=api;
                        cfg.provider=Some(Provider::Custom);
                        store.save();
                    }
                    Err(msg)=>self.translation.error=Some(msg)
                }
            }
            Action::Test=>{
                let test=&mut self.translation.test;
                if test.phase!=Phase::Loading {
                    test.configure(&store.cfg);
                    test.start("Good morning".into(),Some("zh"));
                }
            }
        }
    }

    fn translation_status(&mut self,canvas:&Canvas,assets:&AssetLibrary,r:Rect,prompt:&str,save:bool) {
        let ctx=UiCtx::current();
        let (msg,ink)=if let Some(error)=&self.translation.error {
            (error.clone(),TextInk::Accent(AccentRole::Orange))
        } else { match &self.translation.test.phase {
            Phase::Idle=>(prompt.to_owned(),TextInk::Role(TextRole::Secondary)),
            Phase::Loading=>("正在测试…".into(),TextInk::Role(TextRole::Secondary)),
            Phase::Done(text)=>(format!("Good morning  →  {text}"),TextInk::Accent(AccentRole::Green)),
            Phase::Error(error)=>(error.clone(),TextInk::Accent(AccentRole::Orange)),
        }};
        assets.fonts.draw_text_centered_y(canvas,&msg,r.left,r.center_y(),r.width()-96.0,&ctx.text(TextScale::Caption,ink).max_lines(1));
        let (title,act)=if save {("保存并使用",Action::Save)} else {("测试接口",Action::Test)};
        self.track_button(canvas,assets,Rect::from_xywh(r.right-82.0,r.top,82.0,r.height()),title,SettingsAction::Translation(act));
    }

    pub(super) fn draw_translation_settings(&mut self,canvas:&Canvas,assets:&AssetLibrary,x:f32,y:f32,w:f32,store:&ConfigStore)->f32 {
        let cfg=&store.cfg.translation_api;
        let active=cfg.selected(store.cfg.translation_email.is_some()||self.translation_email_from_env);
        let selected=if self.translation.draft.is_some(){Provider::Custom}else{active};
        let header = Rect::from_xywh(x, y, w, 52.0);
        theme::draw_surface(canvas,header,18.0,SurfaceRole::GroupCard);
        let service = self.translation_trigger(canvas,assets,header,Picker::Service,Action::Select(selected));
        let top=y+61.0;
        let bottom=self.translation_details(canvas,assets,x,top,w,store,active,selected);
        if self.collect_hits {
            let protocol=self.translation.draft.as_ref().map(|d| d.protocol);
            let (anchor, value)=match (self.translation.menu.picker,protocol) {
                (Picker::Protocol,Some(p)) => (select::button_rect(Rect::from_xywh(x,top,w,51.0)),Action::Format(p)),
                _ => (service,Action::Select(selected))
            };
            self.draw_translation_menu(canvas,assets,anchor,value);
        }
        bottom
    }

    fn translation_details(&mut self,canvas:&Canvas,assets:&AssetLibrary,x:f32,top:f32,w:f32,store:&ConfigStore,active:Provider,selected:Provider)->f32 {
        let fonts=&assets.fonts;
        let ctx=UiCtx::current();
        let cfg=&store.cfg.translation_api;
        let caption=ctx.text(TextScale::Caption,TextInk::Role(TextRole::Secondary));
        if selected!=Provider::Custom {
            theme::draw_surface(canvas,Rect::from_xywh(x,top,w,80.0),16.0,SurfaceRole::GroupCard);
            let privacy=match selected {
                Provider::MyMemory=>"免费额度 · 原文直接发送至 MyMemory，服务方可能长期保存文本。",
                Provider::Youdao=>"免费 · 免密钥 · 原文经慕名 API 转发至有道翻译，请勿提交敏感信息。",
                Provider::Sixty=>"免密钥 · 原文经 60s.viki.moe 转发至有道翻译，请勿提交敏感信息。",
                Provider::DuckDuckGo=>"免密钥 · 原文经 Mozhi 公共实例转发至 DuckDuckGo，请勿提交敏感信息。",
                Provider::Yandex=>"免密钥 · 原文发送至 Yandex 网页翻译，接口可能限流。",
                Provider::Qq=>"免费 · 免密钥 · 原文经慕名 API 转发至 QQ 翻译，请勿提交敏感信息。",
                Provider::Custom=>unreachable!(),
            };
            fonts.draw_text(canvas,privacy,x+14.0,top+12.0,w-28.0,&caption.max_lines(2));
            self.translation_status(canvas,assets,Rect::from_xywh(x+14.0,top+41.0,w-28.0,27.0),"中文默认译为英语，其他语言默认译为简体中文。",false);
            if selected!=Provider::MyMemory {return top+80.0;}
                let email_rect = Rect::from_xywh(x, top + 89.0, w, 99.0);
                theme::draw_surface(canvas, email_rect, 16.0, SurfaceRole::GroupCard);
                let left = x + 15.0;
                let caption = ctx.text(TextScale::Caption, TextInk::Role(TextRole::Secondary));
                fonts.draw_text(canvas, "联系邮箱（可选）", left, email_rect.top + 10.0, w - 30.0,
                    &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
                fonts.draw_text(canvas, "匿名额度每天 5,000 字符。随译文请求提供有效邮箱，可提高至每天 50,000 字符。",
                    left, email_rect.top + 33.0, w - 30.0, &caption.max_lines(2));
                let saved = store.cfg.translation_email.as_deref();
                let paste_x = email_rect.right - if saved.is_some() { 132.0 } else { 78.0 };
                let cy = email_rect.bottom - 24.0;
                if self.translation_email_invalid {
                    fonts.draw_text_centered_y(canvas, "请先复制一个有效的邮箱地址", left, cy, paste_x - left - 8.0,
                        &ctx.text(TextScale::Caption, TextInk::Accent(AccentRole::Orange)));
                } else if let Some(email) = saved {
                    fonts.draw_text_centered_y(canvas, email, left, cy, paste_x - left - 8.0, &caption.max_lines(1));
                } else if self.translation_email_from_env {
                    fonts.draw_text_centered_y(canvas, "使用环境变量中的联系邮箱", left, cy, paste_x - left - 8.0, &caption);
                }
                self.track_button(canvas, assets, Rect::from_xywh(paste_x, cy - 12.0, 66.0, 24.0),
                    "粘贴邮箱", SettingsAction::PasteTranslationEmail);
                if saved.is_some() {
                    self.track_button(canvas, assets, Rect::from_xywh(paste_x + 72.0, cy - 12.0, 48.0, 24.0),
                        "清除", SettingsAction::ClearTranslationEmail);
                }
                return email_rect.bottom;

        }

        let draft=self.translation.draft.get_or_insert_with(||Draft::new(&cfg.custom));
        let protocol=draft.protocol;
        let saved_key=draft.matches_key(&cfg.custom);
        let show_clear=saved_key || !draft.fields[KEY].text.is_empty();
        let dirty=draft.dirty || active!=Provider::Custom || cfg.custom.endpoint().is_err();
        let chat=protocol==Protocol::Chat;
        let height=if chat {232.0}else{194.0};
        theme::draw_surface(canvas,Rect::from_xywh(x,top,w,height),18.0,SurfaceRole::GroupCard);
        self.translation_trigger(canvas,assets,Rect::from_xywh(x,top,w,51.0),Picker::Protocol,Action::Format(protocol));
        let mut field_y=top+51.0;
        let mut labels=vec![(URL,"API 地址",match protocol {
            Protocol::Chat=>"https://example.com/v1 或完整对话地址",
            Protocol::Libre=>"https://example.com/translate",
            Protocol::Json=>"https://example.com/translate",
        })];
        if chat {labels.push((MODEL,"模型名称","填写服务商提供的模型 ID"));}
        labels.push((KEY,"API 密钥",if saved_key {"已保存在 Windows 凭据管理器，输入可替换"}else{"可选，无需认证时留空"}));
        for (i,title,hint) in labels {
            let clear=i==KEY && show_clear;
            let r=Rect::from_xywh(x+86.0,field_y,w-100.0-if clear {55.0}else{0.0},31.0);
            fonts.draw_text_centered_y(canvas,title,x+15.0,r.center_y(),68.0,&ctx.text(TextScale::Label,TextInk::Role(TextRole::Primary)));
            theme::draw_surface(canvas,r,11.0,SurfaceRole::ControlWell);
            let draft=self.translation.draft.as_ref().unwrap();
            let focused=self.translation.focus==Some(i);
            let mask;
            let field=if i==KEY {mask=draft.mask();&mask}else{&draft.fields[i]};
            let anchor=field.draw(canvas,fonts,r.with_inset((10.0,1.0)),
                FieldStyle {scale:TextScale::Body,accent:AccentRole::Blue,centered:false,height:17.0},
                hint,focused,true);
            if focused && self.collect_hits {self.translation.anchor=anchor;}
            self.push_viewport_btn(r,SettingsAction::Translation(Action::Focus(i)));
            if clear {
                self.track_button(canvas,assets,Rect::from_xywh(r.right+6.0,r.top+3.0,49.0,25.0),"清除",SettingsAction::Translation(Action::ClearKey));
            }
            field_y+=38.0;
        }
        let help=match protocol {
            Protocol::Chat=>"使用 Chat Completions。支持 HTTPS 或本机 HTTP 服务。",
            Protocol::Libre=>"使用 LibreTranslate 的 /translate 接口。密钥通过 api_key 发送。",
            Protocol::Json=>"POST 发送 text、source、target，读取 translation 或 translatedText。",
        };
        fonts.draw_text(canvas,help,x+15.0,field_y+1.0,w-30.0,&caption);
        self.translation_status(canvas,assets,Rect::from_xywh(x+14.0,top+height-39.0,w-28.0,27.0),
            if dirty {"保存后生效，密钥仅存于 Windows 凭据管理器。"}else{"已启用自定义接口 · 原文仅发送至指定地址。"},dirty);
        top+height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translation_select_keyboard_and_motion() {
        let root=std::env::temp_dir().join(format!("ciallo-translation-select-{}",std::process::id()));
        let mut store=ConfigStore::load_from(crate::config::DataPaths::for_program(root,None));
        store.cfg.translation_api.provider=Some(Provider::Qq);
        let mut panel=SettingsPanel::new();
        panel.open_plugin_settings("translation");
        panel.apply_translation_action(Action::Toggle(Picker::Service),&mut store);
        panel.tick(0.09, false);
        assert!((0.01..0.99).contains(&panel.translation.menu.progress));
        assert!(panel.translation_key(&InputEvent::KeyArrowDown,&mut store));
        assert!(panel.translation_key(&InputEvent::KeyEscape,&mut store));
        assert_eq!(store.cfg.translation_api.provider,Some(Provider::Qq));
        assert!(!panel.translation.menu.open);
        panel.apply_translation_action(Action::Toggle(Picker::Service),&mut store);
        panel.tick(0.01,true);
        assert_eq!(panel.translation.menu.progress,1.0);
        assert!(panel.translation_key(&InputEvent::KeyArrowDown,&mut store));
        assert!(panel.translation_key(&InputEvent::KeyEnter,&mut store));
        assert_eq!(store.cfg.translation_api.provider,Some(Provider::Youdao));
        assert!(!panel.translation.menu.open);
        panel.tick(0.01,true);
        assert_eq!(panel.translation.menu.progress,0.0);
    }

    #[test]
    fn translation_editor_saves_valid_endpoints_and_masks_keys() {
        let root=std::env::temp_dir().join(format!("ciallo-translation-form-{}",std::process::id()));
        let mut store=ConfigStore::load_from(crate::config::DataPaths::for_program(root,None));
        store.cfg.translation_api=Default::default();
        let mut panel=SettingsPanel::new();
        panel.open_plugin_settings("translation");
        panel.apply_translation_action(Action::Select(Provider::Custom),&mut store);
        panel.apply_translation_action(Action::Save,&mut store);
        assert!(panel.translation.error.is_some());
        assert_eq!(store.cfg.translation_api.provider,None);
        let enter=|panel:&mut SettingsPanel,store:&mut ConfigStore,i,text:&str|{
            panel.apply_translation_action(Action::Focus(i),store);
            assert!(panel.translation_key(&InputEvent::TextInput(text.into()),store));
        };
        enter(&mut panel,&mut store,KEY,"dummy");
        assert_eq!(panel.translation.draft.as_ref().unwrap().mask().text,"•••••");
        enter(&mut panel,&mut store,URL,"http://localhost:11434/v1");
        assert!(panel.translation.draft.as_ref().unwrap().fields[KEY].text.is_empty());
        enter(&mut panel,&mut store,MODEL,"local");
        assert!(panel.translation_key(&InputEvent::KeyEnter,&mut store));
        assert_eq!(store.cfg.translation_api.provider,Some(Provider::Custom));
        assert!(!store.cfg.translation_api.custom.has_key);
        assert!(!serde_json::to_string(&store.cfg.translation_api).unwrap().contains("dummy"));
        let mut surface=skia_safe::surfaces::raster_n32_premul((540,320)).unwrap();
        let assets=AssetLibrary::load();
        panel.viewport_rect=Rect::from_xywh(0.0,0.0,540.0,320.0);
        surface.canvas().clear(Color::from_rgb(48,54,67));
        let h=panel.draw_translation_settings(surface.canvas(),&assets,10.0,10.0,520.0,&store);
        assert!(h<=320.0);
        assert!(panel.buttons.iter().any(|b| b.action==SettingsAction::Translation(Action::Test)));
        if let Some(path)=std::env::var_os("CIALLO_TRANSLATION_PREVIEW") {
            let png=surface.image_snapshot().encode(None,skia_safe::EncodedImageFormat::PNG,100).unwrap();
            std::fs::write(&path,png.as_bytes()).unwrap();
        }
        for picker in [Picker::Protocol, Picker::Service] {
            panel.buttons.clear();
            panel.apply_translation_action(Action::Toggle(picker),&mut store);
            panel.tick(0.01,true);
            surface.canvas().clear(Color::from_rgb(48,54,67));
            panel.draw_translation_settings(surface.canvas(),&assets,10.0,10.0,520.0,&store);
            let choices:Vec<_>=panel.buttons.iter().filter(|b|matches!(b.action, SettingsAction::Translation(Action::Select(_) | Action::Format(_)))).collect();
            assert_eq!(choices.len(), if picker==Picker::Service {7}else{3});
            for item in choices {
                let hit=panel.buttons.iter().rev().find(|b|b.rect.contains(item.rect.center())).unwrap();
                assert_eq!(hit.action,item.action);
                assert!(item.rect.height() >= 23.0);
            }
            if let Some(path)=std::env::var_os("CIALLO_TRANSLATION_PREVIEW") {
                let png=surface.image_snapshot().encode(None,skia_safe::EncodedImageFormat::PNG,100).unwrap();
                std::fs::write(std::path::Path::new(&path).with_file_name(format!("translation-{picker:?}.png")),png.as_bytes()).unwrap();
            }
            panel.apply_translation_action(Action::Dismiss,&mut store);
            panel.tick(0.01,true);
        }
        panel.apply_translation_action(Action::Select(Provider::Youdao),&mut store);
        assert_eq!(store.cfg.translation_api.provider,Some(Provider::Youdao));
        assert!(panel.translation.draft.is_none());
        assert_eq!(store.cfg.translation_api.custom.model,"local");
    }
}
