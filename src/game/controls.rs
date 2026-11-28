use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Forward,
    Back,
    Left,
    Right,
    Sprint,
    Jump,
    Interact,
    Vehicle,
    Reload,
    Grenade,
    Map,
    Handbrake,
    FlyDown,
    Horn,
    Headlights,
    Siren,
    RadioNext,
    RadioPrev,
}

impl Action {
    pub const ALL: [Self; 18] = [
        Self::Forward, Self::Back, Self::Left, Self::Right, Self::Sprint, Self::Jump,
        Self::Interact, Self::Vehicle, Self::Reload, Self::Grenade, Self::Map, Self::Handbrake,
        Self::FlyDown, Self::Horn, Self::Headlights, Self::Siren, Self::RadioNext, Self::RadioPrev,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Forward => "forward", Self::Back => "back", Self::Left => "left", Self::Right => "right",
            Self::Sprint => "sprint", Self::Jump => "jump", Self::Interact => "interact", Self::Vehicle => "vehicle",
            Self::Reload => "reload", Self::Grenade => "grenade", Self::Map => "map", Self::Handbrake => "handbrake",
            Self::FlyDown => "fly_down", Self::Horn => "horn", Self::Headlights => "headlights", Self::Siren => "siren",
            Self::RadioNext => "radio_next", Self::RadioPrev => "radio_prev",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Forward => "Вперёд", Self::Back => "Назад", Self::Left => "Влево", Self::Right => "Вправо",
            Self::Sprint => "Бег", Self::Jump => "Прыжок / выше", Self::Interact => "Взаимодействие",
            Self::Vehicle => "Сесть / выйти", Self::Reload => "Перезарядка", Self::Grenade => "Граната",
            Self::Map => "Карта", Self::Handbrake => "Ручник / тормоз", Self::FlyDown => "Машина ниже",
            Self::Horn => "Гудок", Self::Headlights => "Фары", Self::Siren => "Сирена",
            Self::RadioNext => "Радио следующая", Self::RadioPrev => "Радио предыдущая",
        }
    }

    pub const fn default(self) -> KeyCode {
        match self {
            Self::Forward => KeyCode::KeyW, Self::Back => KeyCode::KeyS, Self::Left => KeyCode::KeyA, Self::Right => KeyCode::KeyD,
            Self::Sprint => KeyCode::ShiftLeft, Self::Jump => KeyCode::Space, Self::Interact => KeyCode::KeyE,
            Self::Vehicle => KeyCode::KeyF, Self::Reload => KeyCode::KeyX, Self::Grenade => KeyCode::KeyG,
            Self::Map => KeyCode::KeyM, Self::Handbrake => KeyCode::Space, Self::FlyDown => KeyCode::KeyC,
            Self::Horn => KeyCode::KeyJ, Self::Headlights => KeyCode::KeyH, Self::Siren => KeyCode::KeyK,
            Self::RadioNext => KeyCode::KeyR, Self::RadioPrev => KeyCode::KeyQ,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bindings {
    keys: BTreeMap<String, String>,
}

impl Default for Bindings {
    fn default() -> Self {
        let keys = Action::ALL.into_iter().map(|action| (action.id().to_owned(), format!("{:?}", action.default()))).collect();
        Self { keys }
    }
}

impl Bindings {
    pub fn key(&self, action: Action) -> KeyCode {
        self.keys.get(action.id()).and_then(|name| parse_key(name)).unwrap_or(action.default())
    }

    pub fn label(&self, action: Action) -> String {
        self.keys.get(action.id()).cloned().unwrap_or_else(|| format!("{:?}", action.default()))
    }

    pub fn set(&mut self, action: Action, code: KeyCode) {
        let value = format!("{code:?}");
        for (id, key) in &mut self.keys {
            if id != action.id() && *key == value {
                let other = Action::ALL.into_iter().find(|other| other.id() == id);
                if other.map(|other| other.default()) != Some(code) {
                    *key = format!("{:?}", other.map(Action::default).unwrap_or(KeyCode::Escape));
                }
            }
        }
        self.keys.insert(action.id().to_owned(), value);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn parse_key(name: &str) -> Option<KeyCode> {
    macro_rules! keys {
        ($($variant:ident),+ $(,)?) => {
            match name {
                $(stringify!($variant) => KeyCode::$variant,)+
                _ => return None,
            }
        };
    }
    Some(keys!(
        Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2,
        Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash,
        IntlRo, IntlYen, KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ,
        KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW,
        KeyX, KeyY, KeyZ, Minus, Period, Quote, Semicolon, Slash, AltLeft, AltRight,
        Backspace, CapsLock, ContextMenu, ControlLeft, ControlRight, Enter, SuperLeft,
        SuperRight, ShiftLeft, ShiftRight, Space, Tab, Convert, KanaMode, Lang1, Lang2,
        Lang3, Lang4, Lang5, NonConvert, Delete, End, Home, Insert, PageDown, PageUp,
        ArrowDown, ArrowLeft, ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2,
        Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9, NumpadAdd,
        NumpadDecimal, NumpadDivide, NumpadEnter, NumpadEqual, NumpadMultiply,
        NumpadSubtract, PrintScreen, ScrollLock, Pause, F1, F2, F3, F4, F5, F6, F7,
        F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22,
        F23, F24
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_custom_bindings_reset_without_breaking_space_share() {
        let mut bindings = Bindings::default();
        bindings.set(Action::Interact, KeyCode::KeyZ);
        bindings.set(Action::Reload, KeyCode::KeyZ);
        assert_eq!(bindings.key(Action::Interact), KeyCode::KeyE);
        assert_eq!(bindings.key(Action::Reload), KeyCode::KeyZ);
        bindings.set(Action::Handbrake, KeyCode::Space);
        assert_eq!(bindings.key(Action::Jump), KeyCode::Space);
        assert_eq!(bindings.key(Action::Handbrake), KeyCode::Space);
    }

    #[test]
    fn every_letter_can_be_persisted() {
        for letter in b'A'..=b'Z' {
            let name = format!("Key{}", char::from(letter));
            assert!(parse_key(&name).is_some(), "{name}");
        }
    }

    #[test]
    fn bindings_round_trip_and_unknown_keys_fall_back() {
        let mut bindings = Bindings::default();
        bindings.set(Action::Interact, KeyCode::KeyZ);
        let json = serde_json::to_string(&bindings).unwrap();
        let loaded: Bindings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.key(Action::Interact), KeyCode::KeyZ);
        bindings.keys.insert("interact".to_owned(), "not-a-key".to_owned());
        assert_eq!(bindings.key(Action::Interact), Action::Interact.default());
    }
}
