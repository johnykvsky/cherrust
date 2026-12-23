//! Shortcuts from settings.json, which are in GTK's notation.

use cherrust::core::config::{SHORTCUTS, Settings};
use eframe::egui::{Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Combo {
    /// Parses for example "<Control><Shift>s".
    pub fn parse(text: &str) -> Option<Combo> {
        let mut rest = text.trim();
        let (mut ctrl, mut shift, mut alt) = (false, false, false);
        while let Some(after) = rest.strip_prefix('<') {
            let (name, tail) = after.split_once('>')?;
            match name.to_ascii_lowercase().as_str() {
                "control" | "ctrl" | "ctl" | "primary" => ctrl = true,
                "shift" => shift = true,
                "alt" => alt = true,
                _ => return None,
            }
            rest = tail;
        }
        let name = match rest.to_ascii_lowercase().as_str() {
            "plus" | "kp_add" => "Plus",
            "minus" | "kp_subtract" => "Minus",
            "equal" => "Equals",
            "comma" => "Comma",
            "period" => "Period",
            "slash" => "Slash",
            "backslash" => "Backslash",
            "semicolon" => "Semicolon",
            "apostrophe" => "Quote",
            "grave" => "Backtick",
            "bracketleft" => "OpenBracket",
            "bracketright" => "CloseBracket",
            "space" => "Space",
            "page_up" => "PageUp",
            "page_down" => "PageDown",
            "return" | "kp_enter" => "Enter",
            lower if lower.starts_with("kp_") => &rest[3..],
            _ => rest,
        };
        let key = Key::from_name(name)?;
        Some(Combo {
            ctrl,
            shift,
            alt,
            key,
        })
    }

    pub fn matches(&self, key: Key, m: Modifiers) -> bool {
        // Whether plus needs Shift depends on the keyboard.
        let shift = self.shift == m.shift || matches!(self.key, Key::Plus);
        self.key == key && self.ctrl == m.ctrl && self.alt == m.alt && shift
    }

    pub fn label(&self) -> String {
        let mut out = String::new();
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if on {
                out.push_str(name);
            }
        }
        out + self.key.symbol_or_name()
    }
}

pub fn all(s: &Settings) -> Vec<(Combo, &'static str)> {
    SHORTCUTS
        .iter()
        .flat_map(|&(action, _)| {
            let keys = s.accelerators(action);
            keys.into_iter()
                .filter_map(move |k| Some((Combo::parse(&k)?, action)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_shortcut_is_understood() {
        let s = Settings::default();
        for (action, key) in SHORTCUTS {
            assert!(key.is_empty() || Combo::parse(key).is_some(), "{action}");
        }
        assert!(all(&s).iter().any(|(_, a)| *a == "zoom-in"));
    }

    #[test]
    fn modifiers_must_match() {
        let save = Combo::parse("<Control>s").unwrap();
        assert!(save.matches(Key::S, Modifiers::CTRL));
        assert!(!save.matches(Key::S, Modifiers::CTRL | Modifiers::SHIFT));
        assert_eq!(
            Combo::parse("<Shift><Alt>Up").unwrap().label(),
            "Shift+Alt+⏶"
        );
        assert_eq!(Combo::parse("<Super>x"), None);
    }
}
