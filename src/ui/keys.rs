//! Shortcuts from settings.json, which are in GTK's notation.

use cherrust::core::config::{SHORTCUTS, Settings, default_shortcut};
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

/// The keys of all actions, and what is wrong with those in the settings.
pub fn all(s: &Settings) -> (Vec<(Combo, &'static str)>, Vec<String>) {
    let mut s = s.clone();
    let mut problems = Vec::new();
    for &(action, _) in SHORTCUTS {
        let key = s.shortcut(action);
        if !key.is_empty() && Combo::parse(&key).is_none() {
            let written = s.shortcuts.remove(action).unwrap_or_default();
            let used = match default_shortcut(action) {
                "" => "none",
                key => key,
            };
            problems.push(format!(
                "settings.json: the shortcut \"{written}\" for \"{action}\" is not a known key. \
                 Used instead: {used}"
            ));
        }
    }
    let keys = SHORTCUTS.iter().flat_map(|&(action, _)| {
        let keys = s.accelerators(action);
        keys.into_iter()
            .filter_map(move |k| Some((Combo::parse(&k)?, action)))
    });
    (keys.collect(), problems)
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
        let (keys, problems) = all(&s);
        assert!(keys.iter().any(|(_, a)| *a == "zoom-in"));
        assert!(problems.is_empty());
    }

    #[test]
    fn a_wrong_shortcut_is_reported_and_the_default_used() {
        let mut s = Settings::default();
        s.shortcuts.insert("save".into(), "Ctrl+Shift+W".into());
        s.shortcuts.insert("open".into(), "Ctrl+Banana".into());
        let (keys, problems) = all(&s);
        let label = |action| {
            let found = keys.iter().find(|(_, a)| *a == action);
            found.map(|(k, _)| k.label())
        };
        assert_eq!(label("save").as_deref(), Some("Ctrl+Shift+W"));
        assert_eq!(label("open").as_deref(), Some("Ctrl+O"));
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("Ctrl+Banana") && problems[0].contains("open"));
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
