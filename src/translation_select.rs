use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Picker {
    #[default]
    Service,
    Protocol,
}

type Choice = (&'static str, &'static str, Action);
const SERVICES: &[Choice] = &[
    ("QQ 翻译", "免密钥", Action::Select(Provider::Qq)),
    ("有道翻译", "免密钥", Action::Select(Provider::Youdao)),
    ("60s API", "免密钥", Action::Select(Provider::Sixty)),
    ("DuckDuckGo", "免密钥", Action::Select(Provider::DuckDuckGo)),
    ("Yandex", "免密钥", Action::Select(Provider::Yandex)),
    ("MyMemory", "免费额度", Action::Select(Provider::MyMemory)),
    ("自定义 API", "", Action::Select(Provider::Custom)),
];
const PROTOCOLS: &[Choice] = &[
    ("OpenAI 兼容", "", Action::Format(Protocol::Chat)),
    ("LibreTranslate", "", Action::Format(Protocol::Libre)),
    ("通用 JSON", "", Action::Format(Protocol::Json)),
];

impl Picker {
    fn items(self) -> &'static [Choice] {
        match self { Self::Service => SERVICES, Self::Protocol => PROTOCOLS }
    }
    fn index(self, value: Action) -> usize {
        self.items().iter().position(|item| item.2 == value).unwrap_or(0)
    }
}

#[derive(Default)]
pub(super) struct Menu {
    pub(super) picker: Picker,
    pub(super) open: bool,
    pub(super) progress: f32,
    cursor: usize,
    keyboard: bool,
}

impl Menu {
    pub(super) fn toggle(&mut self, picker: Picker, value: Action) {
        if self.picker != picker {
            self.progress = 0.0;
            self.open = false;
        }
        self.picker = picker;
        self.open = !self.open;
        self.cursor = picker.index(value);
        self.keyboard = false;
    }

    pub(super) fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        select_ui::tick(&mut self.progress, self.open, dt, reduced)
    }
}

pub(super) fn button_rect(row: Rect) -> Rect {
    let w = (row.width() - 112.0).clamp(145.0, 202.0);
    Rect::from_xywh(row.right - w - 11.0, row.center_y() - 16.0, w, 32.0)
}

impl SettingsPanel {
    pub(super) fn translation_menu_key(&mut self, event: &InputEvent, store: &mut ConfigStore) -> bool {
        let menu = &mut self.translation.menu;
        let choices = menu.picker.items();
        let n = choices.len();
        match event {
            InputEvent::KeyEscape => menu.open = false,
            InputEvent::KeyArrowDown | InputEvent::KeyArrowUp => {
                let step = if matches!(event, InputEvent::KeyArrowUp) { n - 1 } else { 1 };
                menu.cursor = (menu.cursor + step) % n;
                menu.keyboard = true;
            }
            InputEvent::KeyEnter | InputEvent::KeySpace => {
                let action = choices[menu.cursor].2;
                self.apply_translation_action(action, store);
            }
            InputEvent::TextInput(s) => {
                if let Some(i) = choices.iter().position(|item| item.0.to_lowercase().starts_with(&s.to_lowercase())) {
                    menu.cursor = i;
                    menu.keyboard = true;
                }
            }
            InputEvent::KeyChar(_) => {}
            InputEvent::MouseMove(..) => { menu.keyboard = false; return false; }
            InputEvent::WindowBlur => { menu.open = false; return false; }
            _ => return false,
        }
        true
    }

    pub(super) fn translation_trigger(&mut self, canvas: &Canvas, assets: &AssetLibrary,
        row: Rect, picker: Picker, value: Action) -> Rect {
        let ctx = UiCtx::current();
        let label = match picker { Picker::Service => "翻译服务", Picker::Protocol => "接口格式" };
        let current = picker.items()[picker.index(value)].0;
        let rect = button_rect(row);
        let progress = if self.translation.menu.picker == picker { self.translation.menu.progress } else { 0.0 };
        assets.fonts.draw_text_centered_y(canvas, label, row.left + 15.0, row.center_y(),
            rect.left - row.left - 26.0, &ctx.text(TextScale::Heading, TextInk::Role(TextRole::Primary)));
        let action = SettingsAction::Translation(Action::Toggle(picker));
        self.draw_select_trigger(canvas, assets, rect, current, action, progress);
        rect
    }

    pub(super) fn draw_translation_menu(&mut self, canvas: &Canvas, assets: &AssetLibrary, anchor: Rect, value: Action) {
        let menu = &self.translation.menu;
        let (p, picker, open) = (menu.progress, menu.picker, menu.open);
        if !open && p == 0.0 { return; }
        let cursor = menu.keyboard.then_some(menu.cursor);
        let items = picker.items();
        // Keep the underlying fields and buttons out of the hit map while the surface is open.
        if open {
            self.push_btn(self.viewport_rect, SettingsAction::Translation(Action::Dismiss));
            self.push_viewport_btn(anchor, SettingsAction::Translation(Action::Toggle(picker)));
        }
        self.draw_select_menu(canvas, assets, anchor, p, open, cursor,
            items.iter().map(|&(label, note, action)| select_ui::Choice {
                label: label.into(), note: note.into(), action: SettingsAction::Translation(action), selected: value == action, marked: false,
            }));
    }
}
