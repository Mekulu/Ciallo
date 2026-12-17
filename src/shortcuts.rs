use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action { Approve, Deny, Island, Stay, Clipboard }

impl Action {
    pub const ALL: [Self; 5] = [Self::Approve, Self::Deny, Self::Island, Self::Stay, Self::Clipboard];

    pub fn from_id(id: usize) -> Option<Self> {
        id.checked_sub(1).and_then(|index| Self::ALL.get(index)).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Approve => "允许审批",
            Self::Deny => "拒绝审批",
            Self::Island => "展开或收起主岛",
            Self::Stay => "切换主岛窗口避让",
            Self::Clipboard => "打开剪贴板历史",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub shortcuts_enabled: bool,
    shortcut_approve: String,
    shortcut_deny: String,
    shortcut_island: String,
    shortcut_stay: String,
    shortcut_clipboard: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcuts_enabled: false, shortcut_approve: "Alt+Y".into(), shortcut_deny: "Alt+N".into(),
            shortcut_island: "Alt+W".into(), shortcut_stay: "Alt+S".into(), shortcut_clipboard: "Alt+V".into(),
        }
    }
}

impl Settings {
    pub fn binding(&self, action: Action) -> &str {
        match action {
            Action::Approve => &self.shortcut_approve,
            Action::Deny => &self.shortcut_deny,
            Action::Island => &self.shortcut_island,
            Action::Stay => &self.shortcut_stay,
            Action::Clipboard => &self.shortcut_clipboard,
        }
    }

    pub fn set(&mut self, action: Action, text: String) {
        *match action {
            Action::Approve => &mut self.shortcut_approve,
            Action::Deny => &mut self.shortcut_deny,
            Action::Island => &mut self.shortcut_island,
            Action::Stay => &mut self.shortcut_stay,
            Action::Clipboard => &mut self.shortcut_clipboard,
        } = text;
    }

    fn desired(&self, paused: bool) -> [Option<Key>; 5] {
        if paused || !self.shortcuts_enabled { [None; 5] }
        else { Action::ALL.map(|action| Key::parse(self.binding(action))) }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Key { vk: u32, mods: u32 }

impl Key {
    pub fn from_event(vk: u16, ctrl: bool, alt: bool, shift: bool, win: bool) -> Result<Option<Self>, &'static str> {
        let vk = u32::from(vk);
        if matches!(vk, 0x10..=0x12 | 0x5b..=0x5c | 0xa0..=0xa5) { return Ok(None); }
        if win { return Err("请使用 Ctrl 或 Alt 组合键"); }
        if !ctrl && !alt { return Err("组合键须包含 Ctrl 或 Alt"); }
        if key_label(vk).is_none() { return Err("请选择字母、数字、F1–F12、空格、Tab 或回车"); }
        let mods = MOD_CONTROL.0 * u32::from(ctrl) | MOD_ALT.0 * u32::from(alt) | MOD_SHIFT.0 * u32::from(shift);
        Ok(Some(Self { vk, mods }))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut mods = 0;
        let mut vk = None;
        for part in text.trim().split('+').map(|part| part.trim().to_ascii_lowercase()) {
            match part.as_str() {
                "alt" => mods |= MOD_ALT.0,
                "ctrl" | "control" => mods |= MOD_CONTROL.0,
                "shift" => mods |= MOD_SHIFT.0,
                key if vk.is_none() => {
                    vk = Some(match key.as_bytes() {
                        [ch] if ch.is_ascii_alphanumeric() => u32::from(ch.to_ascii_uppercase()),
                        _ => match key {
                            "enter" | "return" => 0x0d,
                            "space" => 0x20,
                            "tab" => 9,
                            "esc" | "escape" => 0x1b,
                            name => 0x6f + name.strip_prefix('f')?.parse::<u32>().ok().filter(|n| (1..=12).contains(n))?,
                        },
                    });
                }
                _ => return None,
            }
        }
        (mods & (MOD_CONTROL.0 | MOD_ALT.0) != 0).then_some(Self { vk: vk?, mods })
    }

    pub fn label(self) -> String {
        let mut label = String::new();
        for (flag, name) in [(MOD_CONTROL, "Ctrl+"), (MOD_ALT, "Alt+"), (MOD_SHIFT, "Shift+")] {
            if self.mods & flag.0 != 0 { label.push_str(name); }
        }
        label + &key_label(self.vk).unwrap_or_default()
    }
}

fn key_label(vk: u32) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5a => (vk as u8 as char).to_string(),
        0x70..=0x7b => format!("F{}", vk - 0x6f),
        0x09 => "Tab".into(),
        0x0d => "Enter".into(),
        0x20 => "Space".into(),
        0x1b => "Esc".into(),
        _ => return None,
    })
}

#[derive(Default)]
pub struct Registered {
    settings: Option<Settings>,
    paused: bool,
    desired: [Option<Key>; 5],
    active: [bool; 5],
}

impl Registered {
    pub fn sync(&mut self, hwnd: HWND, settings: &Settings, paused: bool) -> Option<u8> {
        if self.settings.as_ref() == Some(settings) && self.paused == paused { return None; }
        self.settings = Some(settings.clone());
        self.paused = paused;
        let desired = settings.desired(paused);
        if self.desired == desired { return None; }
        // Release changed entries first so a combination can move between rows.
        for (index, key) in desired.iter().enumerate() {
            if self.active[index] && self.desired[index] != *key {
                let _ = unsafe { UnregisterHotKey(Some(hwnd), index as i32 + 1) };
                self.active[index] = false;
            }
        }
        let mut errors = 0;
        for (index, key) in desired.iter().enumerate() {
            if let Some(key) = key.filter(|_| !self.active[index]) {
                let mods = HOT_KEY_MODIFIERS(key.mods | MOD_NOREPEAT.0);
                self.active[index] = unsafe { RegisterHotKey(Some(hwnd), index as i32 + 1, mods, key.vk) }.is_ok();
                if !self.active[index] { errors |= 1 << index; }
            }
        }
        self.desired = desired;
        Some(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_bindings_match_stored_combinations() {
        let key = Key::from_event(0x74, true, false, true, false).unwrap().unwrap();
        assert_eq!(key.label(), "Ctrl+Shift+F5");
        assert_eq!(Key::parse("shift + control + f5"), Some(key));
        assert!(Key::from_event(0x74, true, false, false, true).is_err());
        assert!(Key::parse("Shift+Y").is_none());
    }

    #[test]
    fn a_native_registration_is_released_when_recording_pauses_it() {
        let mut settings = Settings::default();
        for action in Action::ALL { settings.set(action, String::new()); }
        settings.shortcuts_enabled = true;
        let mut registered = Registered::default();
        let hwnd = HWND::default();
        let combo = (5..=11).map(|n| format!("Ctrl+Alt+Shift+F{n}")).find(|key| {
            settings.set(Action::Island, key.clone());
            registered.sync(hwnd, &settings, false) == Some(0)
        }).expect("an available native test combination");
        assert_eq!(registered.sync(hwnd, &settings, true), Some(0));
        let key = Key::parse(&combo).unwrap();
        let mods = HOT_KEY_MODIFIERS(key.mods | MOD_NOREPEAT.0);
        let registered_again = unsafe { RegisterHotKey(None, 21, mods, key.vk).is_ok() };
        if registered_again { let _ = unsafe { UnregisterHotKey(None, 21) }; }
        assert!(registered_again);
    }
}
