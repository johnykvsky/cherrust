//! Settings, themes and remembered state, all JSON.

use super::atomic_file;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::{env, fs};

pub const APP: &str = "cherrust";

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "dark", "light", "auto" (follow the system) or the name of another
    /// file in the themes folder, without `.json`.
    pub theme: String,
    pub editor_font: String,
    pub editor_font_size: u32,
    pub tree_font: String,
    pub tree_font_size: u32,
    /// Pixels above and below each tree row.
    pub tree_row_spacing: u32,
    pub tree_icons: TreeIcons,
    pub line_wrap: bool,
    pub line_numbers: bool,
    pub highlight_current_line: bool,
    pub auto_indent: bool,
    /// Enter continues "- ", "1. " and "- [ ] " lists (not in JSON nodes).
    pub continue_lists: bool,
    /// Esc closes the app, when nothing else needs the key.
    pub close_on_escape: bool,
    /// Show an icon in the system tray, where Esc hides the window instead of
    /// closing the app.
    pub minimize_to_tray: bool,
    pub tab_width: u32,
    pub spaces_instead_of_tabs: bool,
    /// Save changes shortly after they are made, and on quit.
    pub autosave: bool,
    pub autosave_delay_seconds: u32,
    pub toolbar: bool,
    /// Reload the document when another program changes it. Saving checks
    /// for outside changes in any case.
    pub watch_file: bool,
    /// Number of backup copies, 0 turns backups off.
    pub backups: u32,
    pub reopen_last_document: bool,
    /// Action name to key, for example "save": "<Control>s". "" unbinds.
    /// "Ctrl+S" works, too.
    pub shortcuts: BTreeMap<String, String>,
    /// What this version does not know. It is written back, not lost.
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

/// The icon before each node name. An unknown value makes settings.json
/// invalid, which is reported, rather than quietly meaning the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TreeIcons {
    /// Filled for nodes with subnodes.
    #[default]
    Stars,
    /// By node type.
    Type,
    None,
}

pub const SHORTCUTS: &[(&str, &str)] = &[
    ("new", ""),
    ("open", "<Control>o"),
    ("save", "<Control>s"),
    ("save-as", "<Control><Shift>s"),
    ("export-node", ""),
    ("export-subtree", ""),
    ("export-all", ""),
    ("import-recovery", ""),
    ("clear-recent", ""),
    ("quit", "<Control>q"),
    ("undo", "<Control>z"),
    ("redo", "<Control>y"),
    ("delete-line", "<Control>k"),
    ("duplicate-line", "<Control>d"),
    ("line-up", "<Alt>Up"),
    ("line-down", "<Alt>Down"),
    ("add-node", "<Control>n"),
    ("add-subnode", "<Control><Shift>n"),
    ("duplicate-node", "<Control><Shift>d"),
    ("node-properties", "F2"),
    ("delete-node", ""),
    ("trash", ""),
    ("node-up", "<Shift><Alt>Up"),
    ("node-down", "<Shift><Alt>Down"),
    ("node-left", "<Shift><Alt>Left"),
    ("node-right", "<Shift><Alt>Right"),
    ("undo-move", ""),
    ("expand-all", "<Control><Shift>e"),
    ("collapse-all", "<Control><Shift>l"),
    ("find", "<Control>f"),
    ("replace", "<Control>h"),
    ("find-all", "<Control><Shift>f"),
    ("find-next", "F3"),
    ("find-previous", "F4"),
    ("find-names", "<Control>t"),
    ("jump", "<Control><Shift>g"),
    ("toggle-tree", "F9"),
    ("toggle-focus", "<Control>Tab"),
    ("toggle-wrap", "<Alt>z"),
    ("toggle-line-numbers", ""),
    ("theme-auto", ""),
    ("theme-light", ""),
    ("theme-dark", ""),
    ("toggle-autosave", ""),
    ("toggle-watch", ""),
    ("toggle-toolbar", ""),
    ("icons-stars", ""),
    ("icons-type", ""),
    ("icons-none", ""),
    ("zoom-in", "<Control>plus"),
    ("zoom-out", "<Control>minus"),
    ("zoom-reset", "<Control>0"),
    ("open-config", ""),
    ("about", ""),
];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "dark".into(),
            editor_font: "Monospace".into(),
            editor_font_size: 11,
            tree_font: "Sans".into(),
            tree_font_size: 10,
            tree_row_spacing: 5,
            tree_icons: TreeIcons::Stars,
            line_wrap: true,
            line_numbers: true,
            highlight_current_line: true,
            auto_indent: true,
            continue_lists: true,
            close_on_escape: true,
            minimize_to_tray: false,
            tab_width: 4,
            spaces_instead_of_tabs: true,
            autosave: false,
            autosave_delay_seconds: 1,
            toolbar: true,
            watch_file: false,
            backups: 3,
            reopen_last_document: true,
            shortcuts: SHORTCUTS
                .iter()
                .map(|&(a, k)| (a.to_string(), k.to_string()))
                .collect(),
            other: BTreeMap::new(),
        }
    }
}

/// Writes "Ctrl+Shift+S" as "<Ctrl><Shift>S", the notation of the settings.
fn notation(key: &str) -> String {
    let key = key.trim();
    let split = match key.strip_suffix("++") {
        Some(modifiers) => Some((modifiers, "plus")),
        None => key.rsplit_once('+').filter(|_| !key.contains('<')),
    };
    let Some((modifiers, name)) = split else {
        return key.into();
    };
    let modifiers = modifiers.split('+').map(|m| format!("<{}>", m.trim()));
    modifiers.collect::<String>() + name.trim()
}

/// The key that an action has unless the settings say otherwise.
pub fn default_shortcut(action: &str) -> &'static str {
    let found = SHORTCUTS.iter().find(|(a, _)| *a == action);
    found.map_or("", |(_, key)| key)
}

impl Settings {
    pub fn shortcut(&self, action: &str) -> String {
        match self.shortcuts.get(action) {
            Some(key) => notation(key),
            None => default_shortcut(action).into(),
        }
    }

    /// The key of an action, and the other keys that people expect to do the
    /// same: on many keyboards plus is Shift and "=", and there is the keypad.
    /// A key that another action uses is left to that action.
    pub fn accelerators(&self, action: &str) -> Vec<String> {
        let key = self.shortcut(action);
        if key.is_empty() {
            return Vec::new();
        }
        let split = key.rfind('>').map_or(0, |i| i + 1);
        let (modifiers, name) = key.split_at(split);
        let others: &[&str] = match name {
            _ if modifiers.is_empty() => &[],
            "plus" => &["equal", "KP_Add"],
            "minus" => &["KP_Subtract"],
            "0" => &["KP_0"],
            _ => &[],
        };
        let used = |key: &str| {
            SHORTCUTS
                .iter()
                .any(|(a, _)| self.shortcut(a).eq_ignore_ascii_case(key))
        };
        let others = others.iter().map(|o| format!("{modifiers}{o}"));
        std::iter::once(key.to_string())
            .chain(others.filter(|k| !used(k)))
            .collect()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Theme {
    /// Chooses the dark variant of the widget style.
    pub dark: bool,
    pub window_bg: String,
    pub window_fg: String,
    pub tree_bg: String,
    pub tree_fg: String,
    pub editor_bg: String,
    pub editor_fg: String,
    pub selection_bg: String,
    pub selection_fg: String,
    pub cursor: String,
    pub current_line_bg: String,
    pub line_numbers_bg: String,
    pub line_numbers_fg: String,
    pub search_match_bg: String,
}

pub const LIGHT: &str = include_str!("../../themes/light.json");
pub const DARK: &str = include_str!("../../themes/dark.json");

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DocState {
    pub expanded: Vec<i64>,
    pub selected: i64,
    /// When it was last closed, in seconds.
    pub used: u64,
}

/// A path in JSON: a string, or a list of bytes if it is not UTF-8.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StoredPath {
    Text(String),
    Bytes(Vec<u8>),
}

impl From<&Path> for StoredPath {
    fn from(path: &Path) -> Self {
        match path.to_str() {
            Some(text) => StoredPath::Text(text.into()),
            None => StoredPath::Bytes(path.as_os_str().as_bytes().into()),
        }
    }
}

impl From<StoredPath> for PathBuf {
    fn from(path: StoredPath) -> Self {
        match path {
            StoredPath::Text(text) => text.into(),
            StoredPath::Bytes(bytes) => OsString::from_vec(bytes).into(),
        }
    }
}

/// The name of a document in `State::documents`, different for each path.
pub fn document_key(path: &Path) -> String {
    match path.to_str() {
        Some(text) => text.into(),
        None => format!("{path:?}"),
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub pane: i32,
    pub tree_visible: bool,
    pub last_document: Option<StoredPath>,
    pub documents: BTreeMap<String, DocState>,
}

impl Default for State {
    fn default() -> Self {
        State {
            width: 1000,
            height: 700,
            maximized: false,
            pane: 250,
            tree_visible: true,
            last_document: None,
            documents: BTreeMap::new(),
        }
    }
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(fallback))
        .join(APP)
}

pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}

/// Reads a JSON file. `Ok(None)` when it does not exist.
fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(value)? + "\n";
    atomic_file::write(path, text.as_bytes())
}

pub struct Config {
    pub settings: Settings,
    /// False when settings.json is invalid: it is then never overwritten.
    pub writable: bool,
    pub problems: Vec<String>,
}

impl Config {
    /// Loads settings, creating the default files on first start.
    pub fn load() -> Config {
        let dir = config_dir();
        let mut config = Config {
            settings: Settings::default(),
            writable: true,
            problems: Vec::new(),
        };
        for (name, text) in [("light", LIGHT), ("dark", DARK)] {
            let path = dir.join("themes").join(format!("{name}.json"));
            if !path.exists()
                && let Err(e) =
                    fs::create_dir_all(dir.join("themes")).and_then(|_| fs::write(&path, text))
            {
                config.problems.push(format!("{}: {e}", path.display()));
            }
        }
        match read::<Settings>(&dir.join("settings.json")) {
            Ok(Some(s)) => config.settings = s,
            Ok(None) => config.save(),
            Err(e) => {
                config.writable = false;
                config.problems.push(e);
            }
        }
        config
    }

    pub fn save(&mut self) {
        if self.writable
            && let path = config_dir().join("settings.json")
            && let Err(e) = write(&path, &self.settings)
        {
            self.problems.push(format!("{}: {e}", path.display()));
        }
    }

    /// The configured theme; `system_dark` decides what "auto" means.
    pub fn theme(&mut self, system_dark: bool) -> Theme {
        let name = match self.settings.theme.as_str() {
            "auto" if system_dark => "dark",
            "auto" => "light",
            other => other,
        }
        .to_string();
        let path = config_dir().join("themes").join(format!("{name}.json"));
        let builtin = if name == "dark" { DARK } else { LIGHT };
        let found = read::<serde_json::Value>(&path).and_then(|found| {
            found
                .map(|t| complete(t, builtin))
                .transpose()
                .map_err(|e| format!("{}: {e}", path.display()))
        });
        match found {
            Ok(Some(t)) => return t,
            Ok(None) => self
                .problems
                .push(format!("{}: theme not found", path.display())),
            Err(e) => self.problems.push(e),
        }
        serde_json::from_str(builtin).expect("built-in theme")
    }
}

/// Fills in what a theme file leaves out, so that files made for an older
/// version keep working. A theme that says whether it is dark gets the rest
/// from the built-in theme of that kind.
fn complete(theme: serde_json::Value, builtin: &str) -> serde_json::Result<Theme> {
    let builtin = match theme.get("dark").and_then(|d| d.as_bool()) {
        Some(true) => DARK,
        Some(false) => LIGHT,
        None => builtin,
    };
    let mut full: serde_json::Value = serde_json::from_str(builtin)?;
    match (full.as_object_mut(), theme) {
        (Some(full), serde_json::Value::Object(given)) => full.extend(given),
        // Not a theme at all: let the conversion say so.
        (_, other) => full = other,
    }
    serde_json::from_value(full)
}

const RECENT_MAX: usize = 10;
/// Documents whose expanded and selected notes are remembered.
const DOCUMENTS_MAX: usize = 100;

/// Recently opened documents, newest first. Kept in its own file and read
/// each time, so that several windows do not overwrite each other's entries.
pub fn recent() -> Vec<PathBuf> {
    let stored: Vec<StoredPath> = read_state(&state_dir().join("recent.json"));
    stored.into_iter().map(PathBuf::from).collect()
}

/// Reads what the app remembers. A damaged file is kept under another name:
/// the next change would overwrite it.
fn read_state<T: Default + DeserializeOwned>(path: &Path) -> T {
    match read(path) {
        Ok(value) => value.unwrap_or_default(),
        Err(e) => {
            eprintln!("cannot read what was remembered: {e}");
            let _ = fs::rename(path, path.with_extension("json.broken"));
            T::default()
        }
    }
}

pub fn add_recent(path: &Path) -> std::io::Result<()> {
    let mut list = recent();
    list.retain(|p| p != path);
    list.insert(0, path.to_path_buf());
    list.truncate(RECENT_MAX);
    let list: Vec<StoredPath> = list.iter().map(|p| p.as_path().into()).collect();
    write(&state_dir().join("recent.json"), &list)
}

pub fn clear_recent() -> std::io::Result<()> {
    write(&state_dir().join("recent.json"), &Vec::<StoredPath>::new())
}

pub fn load_state() -> State {
    read_state(&state_dir().join("state.json"))
}

/// Changes the stored state. It is read again first, so that several windows
/// do not undo each other's changes. Only the most recently used documents
/// are remembered.
pub fn update_state(change: impl FnOnce(&mut State)) -> std::io::Result<()> {
    let mut state = load_state();
    change(&mut state);
    limit_documents(&mut state);
    write(&state_dir().join("state.json"), &state)
}

fn limit_documents(state: &mut State) {
    while state.documents.len() > DOCUMENTS_MAX {
        let oldest = state.documents.iter().min_by_key(|(_, d)| d.used);
        let Some(path) = oldest.map(|(path, _)| path.clone()) else {
            return;
        };
        state.documents.remove(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_icons_are_checked() {
        let s: Settings = serde_json::from_str(r#"{"tree_icons": "type"}"#).unwrap();
        assert_eq!(s.tree_icons, TreeIcons::Type);
        assert!(serde_json::from_str::<Settings>(r#"{"tree_icons": "starz"}"#).is_err());
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(
            json.contains(r#""tree_icons":"stars""#),
            "the file format is unchanged"
        );
    }
    #[test]
    fn themes_may_leave_colours_out() {
        let theme = |json: &str| complete(serde_json::from_str(json).unwrap(), LIGHT);
        let dark: Theme = serde_json::from_str(DARK).unwrap();
        let t = theme(r##"{"dark": true, "tree_bg": "#123456"}"##).unwrap();
        assert_eq!(t.tree_bg, "#123456");
        assert_eq!(t.editor_bg, dark.editor_bg);
        assert!(!theme("{}").unwrap().dark);
        assert!(theme("[]").is_err());
        assert!(theme(r#"{"tree_bg": 5}"#).is_err());
    }

    #[test]
    fn zoom_has_the_usual_other_keys() {
        let mut s = Settings::default();
        assert_eq!(
            s.accelerators("zoom-in"),
            ["<Control>plus", "<Control>equal", "<Control>KP_Add"]
        );
        assert_eq!(s.accelerators("save"), ["<Control>s"]);
        assert!(s.accelerators("about").is_empty());
        s.shortcuts.insert("jump".into(), "<Control>equal".into());
        assert_eq!(
            s.accelerators("zoom-in"),
            ["<Control>plus", "<Control>KP_Add"]
        );
    }

    #[test]
    fn keys_may_be_written_with_plus_signs() {
        let is = |key, same| assert_eq!(notation(key), same);
        is("Ctrl+S", "<Ctrl>S");
        is("Ctrl + Shift + s", "<Ctrl><Shift>s");
        is("Ctrl++", "<Ctrl>plus");
        is("<Control>plus", "<Control>plus");
        is("F2", "F2");
        is("", "");
    }

    #[test]
    fn unknown_settings_are_kept() {
        let json = r#"{"theme": "light", "from_a_newer_version": [1, 2]}"#;
        let settings: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(settings.theme, "light");
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""from_a_newer_version":[1,2]"#), "{json}");
    }

    #[test]
    fn any_path_can_be_stored() {
        let odd = PathBuf::from(OsString::from_vec(b"/a/\xff.crb".to_vec()));
        let json = |p: &Path| serde_json::to_string(&StoredPath::from(p)).unwrap();
        assert_eq!(json(Path::new("/a/ż.crb")), "\"/a/ż.crb\"");
        let back: StoredPath = serde_json::from_str(&json(&odd)).unwrap();
        assert_eq!(PathBuf::from(back), odd);
        let other = PathBuf::from(OsString::from_vec(b"/a/\xfe.crb".to_vec()));
        assert_ne!(document_key(&odd), document_key(&other));
    }

    #[test]
    fn only_recent_documents_are_remembered() {
        let mut state = State::default();
        for used in 0..=DOCUMENTS_MAX as u64 {
            let d = DocState {
                used,
                ..Default::default()
            };
            state.documents.insert(format!("{used}"), d);
        }
        limit_documents(&mut state);
        assert_eq!(state.documents.len(), DOCUMENTS_MAX);
        assert!(!state.documents.contains_key("0"));
    }
}
