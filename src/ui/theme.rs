//! Fonts and colours from the settings and the JSON theme.

use cherrust::core::config::{Settings, Theme};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;
#[cfg(target_os = "linux")]
use std::time::Duration;

/// Size of the menus and dialogs.
const UI_SIZE: f32 = 14.0;

#[derive(Clone, Copy)]
pub struct Colors {
    pub window_bg: Color32,
    pub window_fg: Color32,
    pub tree_bg: Color32,
    pub tree_fg: Color32,
    pub editor_bg: Color32,
    pub editor_fg: Color32,
    pub selection_bg: Color32,
    pub selection_fg: Color32,
    pub cursor: Color32,
    pub line_bg: Color32,
    pub numbers_bg: Color32,
    pub numbers_fg: Color32,
    pub match_bg: Color32,
}

/// Reads "#rgb", "#rrggbb", "#rrggbbaa" and "rgb(1, 2, 3)".
fn color(value: &str) -> Color32 {
    if let Ok(c) = Color32::from_hex(value.trim()) {
        return c;
    }
    let numbers: Vec<u8> = value
        .trim_start_matches("rgba")
        .trim_start_matches("rgb")
        .trim_matches(['(', ')', ' '])
        .split(',')
        .take(3)
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    match numbers[..] {
        [r, g, b] => Color32::from_rgb(r, g, b),
        _ => Color32::GRAY,
    }
}

impl Colors {
    pub fn new(t: &Theme) -> Colors {
        Colors {
            window_bg: color(&t.window_bg),
            window_fg: color(&t.window_fg),
            tree_bg: color(&t.tree_bg),
            tree_fg: color(&t.tree_fg),
            editor_bg: color(&t.editor_bg),
            editor_fg: color(&t.editor_fg),
            selection_bg: color(&t.selection_bg),
            selection_fg: color(&t.selection_fg),
            cursor: color(&t.cursor),
            line_bg: color(&t.current_line_bg),
            numbers_bg: color(&t.line_numbers_bg),
            numbers_fg: color(&t.line_numbers_fg),
            match_bg: color(&t.search_match_bg),
        }
    }
}

/// Settings have points at 96 dpi, as in GTK.
fn pixels(points: u32) -> f32 {
    points as f32 * 96.0 / 72.0
}

pub fn editor_font(s: &Settings) -> FontId {
    FontId::new(
        pixels(s.editor_font_size),
        FontFamily::Name("editor".into()),
    )
}

pub fn tree_font(s: &Settings) -> FontId {
    FontId::new(pixels(s.tree_font_size), FontFamily::Name("tree".into()))
}

/// Asks fontconfig for the file of a font, as GTK does.
fn load(name: &str) -> Option<FontData> {
    let out = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", "--"])
        .arg(name)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let (file, index) = text.split_once('\n')?;
    let index: u32 = index.trim().parse().unwrap_or(0);
    let mut data = FontData::from_owned(std::fs::read(file).ok()?);
    // The upper half numbers the named styles of a variable font.
    data.index = index & 0xffff;
    if index >> 16 != 0 {
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 400.0)]);
    }
    Some(data)
}

pub type Loading = Vec<(&'static str, JoinHandle<Option<FontData>>)>;

/// Starts reading the fonts, while the window is being made.
pub fn load_fonts(s: &Settings) -> Loading {
    [
        ("ui", "Sans".to_string()),
        ("tree", s.tree_font.clone()),
        ("editor", s.editor_font.clone()),
    ]
    .into_iter()
    .map(|(family, name)| (family, std::thread::spawn(move || load(&name))))
    .collect()
}

pub fn install_fonts(ctx: &egui::Context, loading: Loading, tab_width: u32) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, thread) in loading {
        let mut names = fallback.clone();
        if let Some(data) = thread.join().ok().flatten() {
            // The same file under one name, so that it is kept only once.
            let same = fonts
                .font_data
                .iter()
                .find(|(_, d)| d.font.as_ref().as_ref() == data.font.as_ref().as_ref());
            let key = match same {
                Some((key, _)) => key.clone(),
                None => {
                    fonts.font_data.insert(family.into(), Arc::new(data));
                    family.into()
                }
            };
            names.insert(0, key);
        } else if family == "editor" {
            names = fonts.families[&FontFamily::Monospace].clone();
        }
        if family == "ui" {
            fonts
                .families
                .insert(FontFamily::Proportional, names.clone());
        }
        fonts
            .families
            .insert(FontFamily::Name(family.into()), names);
    }
    for data in fonts.font_data.values_mut() {
        Arc::make_mut(data).tweak.tab_size = tab_width.clamp(1, 32) as f32;
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, t: &Theme) -> Colors {
    let c = Colors::new(t);
    let (theme, base) = if t.dark {
        (egui::Theme::Dark, egui::Visuals::dark())
    } else {
        (egui::Theme::Light, egui::Visuals::light())
    };
    ctx.set_theme(theme);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        *v = base.clone();
        v.panel_fill = c.window_bg;
        v.window_fill = c.window_bg;
        v.extreme_bg_color = c.editor_bg;
        v.override_text_color = None;
        v.selection.bg_fill = c.selection_bg;
        v.selection.stroke = Stroke::new(1.0, c.selection_fg);
        v.text_cursor.stroke = Stroke::new(1.5, c.cursor);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(6);
        v.widgets.noninteractive.fg_stroke.color = c.window_fg;
        v.widgets.inactive.fg_stroke.color = c.window_fg;
        for (name, size) in [
            (TextStyle::Body, UI_SIZE),
            (TextStyle::Button, UI_SIZE),
            (TextStyle::Small, UI_SIZE - 2.0),
            (TextStyle::Heading, UI_SIZE + 3.0),
        ] {
            style.text_styles.insert(name, FontId::proportional(size));
        }
        style.interaction.selectable_labels = false;
    });
    c
}

/// The desktop's light or dark preference, followed while this exists.
pub struct System {
    dark: Arc<AtomicBool>,
}

impl System {
    pub fn new(ctx: &egui::Context) -> System {
        let dark = Arc::new(AtomicBool::new(false));
        #[cfg(target_os = "linux")]
        follow(ctx.clone(), dark.clone());
        #[cfg(not(target_os = "linux"))]
        dark.store(ctx.system_theme() == Some(egui::Theme::Dark), Relaxed);
        System { dark }
    }

    pub fn is_dark(&self) -> bool {
        self.dark.load(Relaxed)
    }
}

/// Stores the preference in `dark`, now and each time it changes.
#[cfg(target_os = "linux")]
fn follow(ctx: egui::Context, dark: Arc<AtomicBool>) {
    use zbus::blocking::{Proxy, connection};
    // A portal that hangs must not keep the window from opening.
    let bus = connection::Builder::session()
        .and_then(|b| b.method_timeout(Duration::from_secs(1)).build())
        .ok();
    let proxy = |name, path, interface| Proxy::new(bus.as_ref()?, name, path, interface).ok();
    let portal = proxy(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    );
    // The portal does not tell about the GTK theme.
    let settings = proxy(
        "ca.desrt.dconf",
        "/ca/desrt/dconf/Writer/user",
        "ca.desrt.dconf.Writer",
    );
    dark.store(prefers_dark(portal.as_ref()), Relaxed);
    for (source, signal) in [(portal.clone(), "SettingChanged"), (settings, "Notify")] {
        let Some(source) = source else { continue };
        let (ctx, portal, dark) = (ctx.clone(), portal.clone(), Arc::downgrade(&dark));
        // Ends at the first change after nobody else has `dark`.
        std::thread::spawn(move || {
            let Ok(changes) = source.receive_signal(signal) else {
                return;
            };
            for _ in changes {
                let now = prefers_dark(portal.as_ref());
                let Some(dark) = dark.upgrade() else { return };
                if dark.swap(now, Relaxed) != now {
                    ctx.request_repaint();
                }
            }
        });
    }
}

/// An explicit choice, or else what the name of the GTK theme says.
#[cfg(target_os = "linux")]
fn prefers_dark(portal: Option<&zbus::blocking::Proxy>) -> bool {
    let choice = portal.and_then(|p| {
        let key = ("org.freedesktop.appearance", "color-scheme");
        let value: zbus::zvariant::OwnedValue = p.call("ReadOne", &key).ok()?;
        u32::try_from(value).ok()
    });
    match choice {
        Some(1) => return true,
        Some(2) => return false,
        _ => {}
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let schema = if desktop.contains("Cinnamon") {
        "org.cinnamon.desktop.interface"
    } else {
        "org.gnome.desktop.interface"
    };
    let out = Command::new("gsettings")
        .args(["get", schema, "gtk-theme"])
        .output();
    out.is_ok_and(|o| {
        String::from_utf8_lossy(&o.stdout)
            .to_lowercase()
            .contains("dark")
    })
}
