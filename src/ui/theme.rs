//! Turns a JSON theme into widget CSS and a GtkSourceView style scheme.

use super::gtk;
use cherrust::core::config::{self, Settings, Theme};
use gtk::{gio, prelude::*};

/// Theme values go into CSS and XML, so only plain colour syntax passes.
pub(super) fn color(value: &str) -> &str {
    let ok = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "#(),.% ".contains(c));
    if ok { value } else { "#808080" }
}

fn font(value: &str) -> String {
    value
        .chars()
        .filter(|c| !['"', '\\', ';', '{', '}', '\n'].contains(c))
        .collect()
}

pub fn apply(css: &gtk::CssProvider, t: &Theme, s: &Settings) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_theme_name(Some("Default"));
        // GTK 4.20 replaced the older "prefer dark" switch.
        let scheme = settings
            .find_property("gtk-interface-color-scheme")
            .and_then(|p| gtk::glib::EnumClass::with_type(p.value_type()))
            .and_then(|class| class.to_value_by_nick(if t.dark { "dark" } else { "light" }));
        match scheme {
            Some(value) => settings.set_property_from_value("gtk-interface-color-scheme", &value),
            None => settings.set_gtk_application_prefer_dark_theme(t.dark),
        }
    }
    let style = format!(
        "window, popover > contents, popover > arrow {{ background-color: {wbg}; color: {wfg}; }}
         menubar, .statusbar, .findbar {{ background-color: {wbg}; color: {wfg}; }}
         .statusbar {{ padding: 2px 8px; font-size: 0.9em; }}
         .toolbar {{ background-color: {wbg}; color: {wfg}; padding: 2px 4px; }}
         .findbar {{ padding: 4px; }}
         listview {{ background-color: {tbg}; color: {tfg}; }}
         listview.tree {{ font-family: \"{tfont}\"; font-size: {tsize}pt; }}
         listview.tree .node-icon {{ opacity: 0.65; }}
         listview.tree row {{ padding: {spacing}px 4px; }}
         listview row:selected {{ background-color: {sbg}; color: {sfg}; }}
         textview.editor {{ font-family: \"{efont}\"; font-size: {esize}pt; }}
         textview.editor text {{ caret-color: {cursor}; }}
         textview.editor text selection {{ background-color: {sbg}; color: {sfg}; }}",
        wbg = color(&t.window_bg),
        wfg = color(&t.window_fg),
        tbg = color(&t.tree_bg),
        tfg = color(&t.tree_fg),
        sbg = color(&t.selection_bg),
        sfg = color(&t.selection_fg),
        cursor = color(&t.cursor),
        tfont = font(&s.tree_font),
        tsize = s.tree_font_size,
        spacing = s.tree_row_spacing.min(30),
        efont = font(&s.editor_font),
        esize = s.editor_font_size,
    );
    css.load_from_string(&style);
}

/// Editor colours come from a style scheme, generated into the state folder.
pub fn scheme(t: &Theme) -> Option<sourceview5::StyleScheme> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<style-scheme id="cherrust-{id}" name="cherrust {id}" version="1.0">
  <style name="text" foreground="{fg}" background="{bg}"/>
  <style name="selection" foreground="{sfg}" background="{sbg}"/>
  <style name="cursor" foreground="{cursor}"/>
  <style name="current-line" background="{line}"/>
  <style name="current-line-number" background="{line}"/>
  <style name="line-numbers" foreground="{nfg}" background="{nbg}"/>
</style-scheme>
"#,
        id = if t.dark { "dark" } else { "light" },
        fg = color(&t.editor_fg),
        bg = color(&t.editor_bg),
        sfg = color(&t.selection_fg),
        sbg = color(&t.selection_bg),
        cursor = color(&t.cursor),
        line = color(&t.current_line_bg),
        nfg = color(&t.line_numbers_fg),
        nbg = color(&t.line_numbers_bg),
    );
    let dir = config::state_dir().join("schemes");
    let id = if t.dark { "dark" } else { "light" };
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(dir.join(format!("cherrust-{id}.xml")), xml).ok()?;
    let manager = sourceview5::StyleSchemeManager::new();
    manager.set_search_path(&[dir.to_str()?]);
    manager.scheme(&format!("cherrust-{id}"))
}

/// The desktop's light or dark preference. Only used with the "auto" theme.
pub struct System {
    sources: Vec<(gio::Settings, &'static str)>,
    /// The GTK theme name from before we replaced it.
    initial_theme: String,
}

/// Call before the first `apply`, which changes the theme name.
pub fn initial_theme() -> String {
    std::env::var("GTK_THEME")
        .ok()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            gtk::Settings::default()
                .and_then(|s| s.gtk_theme_name())
                .map(Into::into)
                .unwrap_or_default()
        })
}

impl System {
    /// Calls `changed` when the preference may have changed.
    pub fn new(initial_theme: &str, changed: impl Fn() + Clone + 'static) -> System {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let theme_schema = if desktop.contains("Cinnamon") {
            "org.cinnamon.desktop.interface"
        } else {
            "org.gnome.desktop.interface"
        };
        // In order of preference: explicit choices, then the theme name.
        let wanted = [
            ("org.x.apps.portal", "color-scheme"),
            ("org.gnome.desktop.interface", "color-scheme"),
            (theme_schema, "gtk-theme"),
        ];
        let schemas = gio::SettingsSchemaSource::default();
        let sources: Vec<_> = wanted
            .into_iter()
            .filter(|(schema, key)| {
                schemas
                    .as_ref()
                    .and_then(|s| s.lookup(schema, true))
                    .is_some_and(|s| s.has_key(key))
            })
            .map(|(schema, key)| (gio::Settings::new(schema), key))
            .collect();
        for (settings, key) in &sources {
            let changed = changed.clone();
            settings.connect_changed(Some(key), move |_, _| changed());
            // Signals are only sent for keys that were read.
            let _ = settings.string(key);
        }
        System {
            sources,
            initial_theme: initial_theme.into(),
        }
    }

    pub fn is_dark(&self) -> bool {
        for (settings, key) in &self.sources {
            let value = settings.string(key).to_lowercase();
            if *key == "gtk-theme" {
                return value.contains("dark");
            }
            match value.as_str() {
                "prefer-dark" => return true,
                "prefer-light" => return false,
                _ => {}
            }
        }
        self.initial_theme.to_lowercase().contains("dark")
    }
}
