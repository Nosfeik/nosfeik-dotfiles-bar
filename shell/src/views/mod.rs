//! The shell: window bookkeeping (what eww.rs + eww did) and the shared
//! state every view reads. Views are plain functions `fn(&State) -> Element<Msg>`
//! split by area:
//!
//! * `bar`      vertical (left) and horizontal (top) bar
//! * `popups`   calendar, media, quicksettings (notification center), powermenu
//! * `tools`    app_launcher, wallpapers, clipboard, display, keyboard
//! * `osd`      volume osd, caps lock osd, notification popups
//!
//! Views never block: anything that talks to a service goes through
//! `Msg::Run` (backend command, executed off the UI thread).

pub mod bar;
mod battery;
mod notification;
mod qsnoti;
pub mod osd;
pub mod popups;
pub mod rog;
pub mod tools;
pub mod tray;
pub mod weather;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Value;

use crate::services::{apps, clipboard, display, i3, wallpaper};
use crate::ui::{self, App, Edge, Effect, Element, KeyPress, Rect, Screen, WindowKind, WindowSpec};

/// Space i3 keeps free for the bar (gaps), same as bar-daemon.
pub const LEFT_RESERVED: u32 = 53;
pub const TOP_RESERVED: u32 = 35;
/// Width of the `bar_left` window: the reserved space plus 8 px that fall on
/// i3's 16 px gap, so the panel's shadow (Aylur's `0 0 5px rgba(0,0,0,.3)`)
/// is not cut on the right side. Windows still start at LEFT_RESERVED + gap.
pub const LEFT_DOCK: u32 = LEFT_RESERVED + 8;

/// Popups toggled from the bar / i3 binds.
pub const POPUPS: &[&str] = &[
    tray::POPUP,
    "rog",
    "tray_menu",
    "calendar",
    "media",
    "quicksettings",
    "powermenu",
    "app_launcher",
    "wallpapers",
    "clipboard",
    "display",
    "keyboard",
];

/// Popups that need keyboard focus and an explicit keyboard grab.
const DIALOGS: &[&str] = &[
    "rog",
    "powermenu",
    "app_launcher",
    "clipboard",
    "wallpapers",
    "tray_menu",
];

const OSD_MS: u64 = 2000;
const LOCK_OSD_MS: u64 = 1200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarPos {
    Left,
    Top,
}

impl BarPos {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "left" => Some(Self::Left),
            "top" => Some(Self::Top),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Top => "top",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Backend command, same words as the CLI: `["volume","set","40"]`,
    /// `["player","spotify","next"]`, `["apps","launch","firefox.desktop"]`...
    Run(Vec<String>),
    Tray(String, crate::services::tray::Action),
    /// Shell command line, detached (powermenu actions, launching tools).
    Spawn(String),
    Toggle(&'static str),
    Close(&'static str),
    BarToggle,
    ThemeToggle,
    /// Text typed in an Input: field is "launcher" or "clipboard".
    Input(&'static str, String),
    /// Enter in an Input.
    Submit(&'static str),
    /// Small view-local values (calendar month offset, selected player,
    /// selected row...), stored in `State::ui`. Keys must start with the
    /// window name ("calendar_month", "media_player"): they are reset when
    /// that window opens.
    SetUi(&'static str, i64),
    /// Mouse wheel over a navigable list (window name, rows to scroll).
    ScrollList(&'static str, i64),
    /// Several messages from one click (launch an app and close the launcher).
    Many(Vec<Msg>),
}

/// A dialog list driven from the keyboard (launcher apps, clipboard history).
/// The view shows rows from `top` on, so the engine scroll offset stays 0 and
/// moving the selection can keep it visible without asking the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavList {
    pub window: &'static str,
    /// `State::ui` keys: selected row and first row shown.
    pub sel: &'static str,
    pub top: &'static str,
    /// Rows that fit in the viewport (rows have a fixed height).
    pub visible: usize,
}

pub const LAUNCHER_LIST: NavList = NavList {
    window: "app_launcher",
    sel: "app_launcher_sel",
    top: "app_launcher_top",
    visible: tools::LAUNCHER_VISIBLE,
};
pub const CLIPBOARD_LIST: NavList = NavList {
    window: "clipboard",
    sel: "clipboard_sel",
    top: "clipboard_top",
    visible: tools::CLIPBOARD_VISIBLE,
};
/// Wallpaper picker: the grid rows scroll like a list, the column is kept
/// apart in `WALLPAPER_COL`.
pub const WALLPAPER_GRID: NavList = NavList {
    window: "wallpapers",
    sel: "wallpapers_row",
    top: "wallpapers_top",
    visible: tools::WALLPAPER_VISIBLE,
};
pub const WALLPAPER_COL: &str = "wallpapers_col";

/// Selected cell of the wallpaper grid: (row, column, first row shown).
/// Until an arrow key moves it, it is the active wallpaper (the topic is
/// refreshed after the picker opens, so this is computed, not stored).
pub fn wallpaper_cursor(st: &State) -> (usize, usize, usize) {
    let g = WALLPAPER_GRID;
    let rows = g.rows(st);
    let cells = |r: usize| rows.get(r).and_then(Value::as_array).map_or(0, Vec::len);
    if st.ui.contains_key(g.sel) {
        let (r, top) = g.window_of(st);
        let c = (st.ui(WALLPAPER_COL).max(0) as usize).min(cells(r).saturating_sub(1));
        return (r, c, top);
    }
    let (r, c) = rows
        .iter()
        .enumerate()
        .find_map(|(r, row)| {
            let c = row
                .as_array()?
                .iter()
                .position(|w| w["active"].as_bool() == Some(true))?;
            Some((r, c))
        })
        .unwrap_or((0, 0));
    let top = match st.ui.get(g.top) {
        Some(_) => g.window_of(st).1,
        None => (r + 1).saturating_sub(g.visible).min(g.max_top(rows.len())),
    };
    (r, c, top)
}

/// Store the computed cursor so moves and the wheel start from it.
fn wallpaper_seed(st: &mut State) {
    if !st.ui.contains_key(WALLPAPER_GRID.sel) {
        let (r, c, top) = wallpaper_cursor(st);
        st.ui.insert(WALLPAPER_GRID.sel, r as i64);
        st.ui.insert(WALLPAPER_COL, c as i64);
        st.ui.insert(WALLPAPER_GRID.top, top as i64);
    }
}

/// Arrow keys over the grid: Left/Right within the row, Up/Down between
/// rows (the column is clamped to a shorter last row); scrolls to show it.
pub fn wallpaper_move(st: &mut State, d_row: i64, d_col: i64) {
    if WALLPAPER_GRID.rows(st).is_empty() {
        return;
    }
    wallpaper_seed(st);
    let (_, c, _) = wallpaper_cursor(st);
    WALLPAPER_GRID.step(st, d_row);
    st.ui.insert(WALLPAPER_COL, (c as i64 + d_col).max(0));
    let (_, c, _) = wallpaper_cursor(st);
    st.ui.insert(WALLPAPER_COL, c as i64);
}

pub fn wallpaper_selected(st: &State) -> Option<&Value> {
    let (r, c, _) = wallpaper_cursor(st);
    WALLPAPER_GRID.rows(st).get(r)?.as_array()?.get(c)
}

impl NavList {
    pub fn of(window: &str) -> Option<Self> {
        [LAUNCHER_LIST, CLIPBOARD_LIST, WALLPAPER_GRID]
            .into_iter()
            .find(|l| l.window == window)
    }
    pub fn rows(self, st: &State) -> &[Value] {
        let v = match self.window {
            "clipboard" => &st.topic("clipboard")["items"],
            "wallpapers" => &st.topic("wallpapers")["rows"],
            _ => st.topic("apps"),
        };
        v.as_array().map(Vec::as_slice).unwrap_or(&[])
    }
    fn max_top(self, n: usize) -> usize {
        n.saturating_sub(self.visible)
    }
    /// (selected row, first row shown), clamped to the current rows: the
    /// topic can shrink while the dialog is open.
    pub fn window_of(self, st: &State) -> (usize, usize) {
        let n = self.rows(st).len();
        let sel = (st.ui(self.sel).max(0) as usize).min(n.saturating_sub(1));
        let top = (st.ui(self.top).max(0) as usize).min(self.max_top(n));
        (sel, top)
    }
    pub fn selected(self, st: &State) -> Option<&Value> {
        self.rows(st).get(self.window_of(st).0)
    }
    /// Move the selection by `delta` (clamped) and scroll just enough to show it.
    pub fn step(self, st: &mut State, delta: i64) {
        let n = self.rows(st).len();
        if n == 0 {
            return;
        }
        let (sel, mut top) = self.window_of(st);
        let sel = (sel as i64 + delta).clamp(0, n as i64 - 1) as usize;
        if sel < top {
            top = sel;
        } else if sel >= top + self.visible {
            top = sel + 1 - self.visible;
        }
        st.ui.insert(self.sel, sel as i64);
        st.ui.insert(self.top, top as i64);
    }
    /// Wheel: scroll the rows, the selection stays where it is.
    pub fn scroll(self, st: &mut State, delta: i64) {
        let n = self.rows(st).len();
        let top = (self.window_of(st).1 as i64 + delta).clamp(0, self.max_top(n) as i64);
        st.ui.insert(self.top, top);
    }
    pub fn reset(self, st: &mut State) {
        st.ui.remove(self.sel);
        st.ui.remove(self.top);
    }
}

/// Everything views can read.
pub struct State {
    pub pos: BarPos,
    pub screen: Screen,
    /// Latest JSON of each bus topic (shapes in services/README.md).
    pub topics: HashMap<&'static str, Value>,
    pub open: HashSet<&'static str>,
    pub launcher_query: String,
    pub clipboard_query: String,
    pub ui: HashMap<&'static str, i64>,
}

impl State {
    /// Topic value or `Value::Null` before the first publish.
    pub fn topic(&self, name: &str) -> &Value {
        static NULL: Value = Value::Null;
        self.topics.get(name).unwrap_or(&NULL)
    }
    pub fn ui(&self, key: &str) -> i64 {
        self.ui.get(key).copied().unwrap_or(0)
    }
}

pub struct ShellApp {
    st: State,
    bar_open: bool,
    /// A fullscreen window is focused: the bar window is closed meanwhile.
    bar_hidden: bool,
    osd_visible: bool,
    lock_osd_visible: bool,
    pending: Vec<Effect>,
}

impl Default for ShellApp {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellApp {
    pub fn new() -> Self {
        Self {
            st: State {
                pos: BarPos::Left,
                screen: Screen::default(),
                topics: HashMap::new(),
                open: HashSet::new(),
                launcher_query: String::new(),
                clipboard_query: String::new(),
                ui: HashMap::new(),
            },
            bar_open: false,
            bar_hidden: false,
            osd_visible: false,
            lock_osd_visible: false,
            pending: Vec::new(),
        }
    }

    fn open_bar(&mut self, pos: BarPos) -> Vec<Effect> {
        self.st.pos = pos;
        self.bar_open = true;
        self.st.open.clear();
        self.osd_visible = false;
        self.lock_osd_visible = false;
        let p = pos.as_str();
        std::thread::spawn(move || {
            if let Err(e) = i3::set_bar_gaps(p) {
                eprintln!("aylur-shell: gaps: {e}");
            }
        });
        vec![
            Effect::WindowsChanged,
            Effect::CancelTimer("osd"),
            Effect::CancelTimer("lock_osd"),
        ]
    }

    fn theme_command(&mut self, args: &[&str]) -> Result<Vec<Effect>, String> {
        let theme = match args {
            ["toggle"] => crate::theme::current().toggled(),
            [value] => {
                crate::theme::Theme::parse(value).ok_or("usage: theme <dark|light|toggle>")?
            }
            _ => return Err("usage: theme <dark|light|toggle>".into()),
        };
        crate::theme::remember(theme)?;
        Ok(vec![Effect::Repaint])
    }

    fn bar_command(&mut self, args: &[&str]) -> Result<Vec<Effect>, String> {
        let remember = |p: BarPos| {
            if let Err(e) = i3::remember_bar_position(p.as_str()) {
                eprintln!("aylur-shell: {e}");
            }
        };
        match args {
            [p @ ("left" | "top")] => {
                let pos = BarPos::parse(p).unwrap_or(BarPos::Left);
                remember(pos);
                Ok(self.open_bar(pos))
            }
            ["default", p] => {
                let pos = i3::saved_bar_position()
                    .and_then(|s| BarPos::parse(&s))
                    .or_else(|| BarPos::parse(p))
                    .ok_or("bar: position must be 'left' or 'top'")?;
                Ok(self.open_bar(pos))
            }
            ["toggle"] => {
                let pos = if self.st.pos == BarPos::Top {
                    BarPos::Left
                } else {
                    BarPos::Top
                };
                remember(pos);
                Ok(self.open_bar(pos))
            }
            _ => Err("usage: bar left|top | bar default left|top | bar toggle".into()),
        }
    }

    fn popup_name(name: &str) -> Result<&'static str, String> {
        POPUPS
            .iter()
            .copied()
            .find(|p| *p == name)
            .ok_or_else(|| format!("unknown window {name}"))
    }

    /// Refresh the data a popup shows right before it opens (bar-daemon did
    /// this in `toggle`).
    fn before_open(&mut self, name: &'static str) {
        match name {
            "rog" => {
                std::thread::spawn(crate::services::rog::refresh);
            }
            "app_launcher" => {
                self.st.launcher_query.clear();
                std::thread::spawn(|| apps::query(""));
            }
            "clipboard" => {
                self.st.clipboard_query.clear();
                std::thread::spawn(clipboard::reset_query);
            }
            "wallpapers" => {
                std::thread::spawn(wallpaper::refresh);
            }
            "display" => {
                std::thread::spawn(display::refresh);
            }
            _ => {}
        }
        self.st.ui.retain(|k, _| !k.starts_with(name));
    }

    fn set_open(&mut self, name: &'static str, open: bool) -> Vec<Effect> {
        if open == self.st.open.contains(name) {
            return Vec::new();
        }
        if open {
            // One popup at a time, like Aylur's setup.
            self.st.open.clear();
            self.before_open(name);
            self.st.open.insert(name);
        } else {
            self.st.open.remove(name);
        }
        vec![Effect::WindowsChanged]
    }

    fn run(args: Vec<String>) {
        std::thread::spawn(move || {
            if let Err(e) = crate::ipc::dispatch(&args) {
                eprintln!("aylur-shell: {}: {e}", args.join(" "));
            }
        });
    }

    /// Backend command for Enter in a dialog: the selected row, or the first
    /// one while the topic has not arrived yet.
    fn submit_command(&self, field: &str) -> Option<Vec<String>> {
        let words = |w: &[&str]| Some(w.iter().map(|s| (*s).to_string()).collect());
        match field {
            "launcher" => match LAUNCHER_LIST
                .selected(&self.st)
                .and_then(|a| a["desktop"].as_str())
            {
                Some(desktop) => words(&["apps", "launch", desktop]),
                None => words(&["apps", "launch-first"]),
            },
            "clipboard" => match CLIPBOARD_LIST
                .selected(&self.st)
                .and_then(|i| i["id"].as_i64())
            {
                Some(id) => words(&["clipboard", "copy", &id.to_string()]),
                None => words(&["clipboard", "copy-first"]),
            },
            _ => None,
        }
    }

    fn submit(&mut self, field: &str) -> Vec<Effect> {
        let window = match field {
            "launcher" => "app_launcher",
            "clipboard" => "clipboard",
            _ => return Vec::new(),
        };
        if let Some(args) = self.submit_command(field) {
            Self::run(args);
        }
        self.set_open(window, false)
    }

    /// Backend command for Enter in the wallpaper picker.
    fn wallpaper_command(&self) -> Option<Vec<String>> {
        let i = wallpaper_selected(&self.st)?["index"].as_i64()?;
        Some(vec!["wallpaper".into(), "set".into(), i.to_string()])
    }

    /// The picker stays open after Enter, like after a click.
    fn wallpaper_key(&mut self, key: KeyPress) -> Vec<Effect> {
        let (d_row, d_col) = match key {
            KeyPress::Escape => return self.on_outside_click(WALLPAPER_GRID.window),
            KeyPress::Enter => {
                if let Some(args) = self.wallpaper_command() {
                    Self::run(args);
                }
                return Vec::new();
            }
            KeyPress::Up => (-1, 0),
            KeyPress::Down => (1, 0),
            KeyPress::Left | KeyPress::BackTab => (0, -1),
            KeyPress::Right | KeyPress::Tab => (0, 1),
            _ => return Vec::new(),
        };
        wallpaper_move(&mut self.st, d_row, d_col);
        Vec::new()
    }

    fn has_notification_popups(&self) -> bool {
        self.st.topic("notifications")["popups"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
    }

    fn open_window_names(&self) -> Vec<String> {
        self.windows().into_iter().map(|w| w.name).collect()
    }
}

/// `$HOME/.config/eww/assets` (install.sh links eww/ there);
/// `AYLUR_SHELL_ASSETS` overrides it (examples use the repo copy).
pub fn assets_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| match std::env::var_os("AYLUR_SHELL_ASSETS") {
        Some(d) => PathBuf::from(d),
        None => {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            home.join(".config/eww/assets")
        }
    })
}

fn overlay(
    name: &str,
    close_on_outside: bool,
    click_through: bool,
    rect: Option<Rect>,
) -> WindowSpec {
    WindowSpec {
        name: name.into(),
        kind: WindowKind::Overlay {
            rect,
            close_on_outside,
            click_through,
        },
    }
}

impl App for ShellApp {
    type Msg = Msg;

    fn windows(&self) -> Vec<WindowSpec> {
        let mut out = Vec::new();
        if !self.bar_open {
            return out;
        }
        // The bar is override-redirect (i3 can't stack a fullscreen window over
        // it), so it steps aside while the focused workspace is fullscreen.
        // Popups, OSD and notifications still open.
        if !self.bar_hidden {
            out.push(match self.st.pos {
                BarPos::Left => WindowSpec {
                    name: "bar_left".into(),
                    kind: WindowKind::Dock {
                        edge: Edge::Left,
                        thickness: LEFT_DOCK,
                    },
                },
                BarPos::Top => WindowSpec {
                    name: "bar_top".into(),
                    kind: WindowKind::Dock {
                        edge: Edge::Top,
                        thickness: TOP_RESERVED,
                    },
                },
            });
        }
        // Hidden popups retain bounded server surfaces; client buffers exist only while shown.
        if self.has_notification_popups() {
            out.push(overlay("notifications_popup", false, true, None));
        }
        for name in POPUPS {
            if !self.st.open.contains(name) {
                continue;
            }
            if DIALOGS.contains(name) {
                out.push(WindowSpec {
                    name: (*name).into(),
                    kind: WindowKind::Dialog { rect: None },
                });
            } else {
                out.push(overlay(name, true, false, None));
            }
        }
        if self.osd_visible {
            out.push(overlay("osd", false, true, None));
        }
        if self.lock_osd_visible {
            out.push(overlay("lock_osd", false, true, None));
        }
        out
    }

    fn view(&self, window: &str, screen: Screen) -> Element<Msg> {
        let st = &self.st;
        match window {
            "bar_left" => bar::vertical(st),
            "bar_top" => bar::horizontal(st),
            "notifications_popup" => osd::notifications(st),
            "osd" => osd::volume(st),
            "lock_osd" => osd::lock(st),
            tray::POPUP => tray::popup(st, screen),
            "tray_menu" => tray::menu(st, screen),
            "calendar" => popups::calendar(st),
            "media" => popups::media(st),
            "quicksettings" => popups::quicksettings(st),
            "rog" => rog::panel(st, screen),
            "powermenu" => popups::powermenu(st),
            "app_launcher" => tools::app_launcher(st),
            "wallpapers" => tools::wallpapers(st),
            "clipboard" => tools::clipboard(st),
            "display" => tools::display(st),
            "keyboard" => tools::keyboard(st),
            _ => ui::spacer(),
        }
    }

    fn update(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Tray(key, action) => {
                crate::services::tray::action(key, action);
                Vec::new()
            }
            Msg::Run(args) => {
                Self::run(args);
                Vec::new()
            }
            Msg::Spawn(cmd) => vec![Effect::Spawn(cmd)],
            Msg::Toggle(name) => {
                let open = !self.st.open.contains(name);
                self.set_open(name, open)
            }
            Msg::Close("osd") => {
                self.osd_visible = false;
                vec![Effect::CancelTimer("osd"), Effect::WindowsChanged]
            }
            Msg::Close(name) => self.set_open(name, false),
            Msg::ThemeToggle => match self.theme_command(&["toggle"]) {
                Ok(fx) => fx,
                Err(e) => {
                    eprintln!("aylur-shell: {e}");
                    Vec::new()
                }
            },
            Msg::BarToggle => self.bar_command(&["toggle"]).unwrap_or_default(),
            Msg::Input(field, text) => {
                match field {
                    "launcher" => {
                        self.st.launcher_query = text.clone();
                        LAUNCHER_LIST.reset(&mut self.st);
                        std::thread::spawn(move || apps::query(&text));
                    }
                    "clipboard" => {
                        self.st.clipboard_query = text.clone();
                        CLIPBOARD_LIST.reset(&mut self.st);
                        Self::run(vec!["clipboard".into(), "query".into(), text]);
                    }
                    _ => {}
                }
                Vec::new()
            }
            Msg::Submit(field) => self.submit(field),
            Msg::SetUi(key, v) => {
                self.st.ui.insert(key, v);
                Vec::new()
            }
            Msg::ScrollList(window, delta) => {
                if window == WALLPAPER_GRID.window {
                    wallpaper_seed(&mut self.st);
                }
                if let Some(list) = NavList::of(window) {
                    list.scroll(&mut self.st, delta);
                }
                Vec::new()
            }
            Msg::Many(msgs) => msgs.into_iter().flat_map(|m| self.update(m)).collect(),
        }
    }

    fn on_topic(&mut self, topic: &str, value: &Value) -> Vec<String> {
        let Some(name) = crate::bus::TOPICS.iter().copied().find(|t| *t == topic) else {
            return Vec::new();
        };
        if name == "sys" {
            let previous = self.st.topic("sys");
            let clock = previous["clock"] != value["clock"];
            let network = previous["network"] != value["network"];
            let battery = previous["battery"] != value["battery"];
            self.st.topics.insert(name, value.clone());
            // CPU/RAM/disk/uptime are only visible in the calendar. Keep the
            // latest sample for opening it, without rebuilding unrelated trees.
            return self
                .open_window_names()
                .into_iter()
                .filter(|window| match window.as_str() {
                    "calendar" => true,
                    "bar_left" | "bar_top" => clock || network || battery,
                    "quicksettings" => network,
                    "rog" => battery,
                    _ => false,
                })
                .collect();
        }
        let had_popups = self.has_notification_popups();
        self.st.topics.insert(name, value.clone());
        if name == "tray" && self.st.open.contains("tray_menu") {
            let key = self.st.topic("tray_menu")["key"].as_str().unwrap_or("");
            let present = value["items"].as_array().is_some_and(|items| {
                items.iter().any(|i| {
                    format!(
                        "{}{}",
                        i["service"].as_str().unwrap_or(""),
                        i["path"].as_str().unwrap_or("")
                    ) == key
                })
            });
            if !present {
                self.st.open.remove("tray_menu");
                self.pending.push(Effect::WindowsChanged);
            }
        }
        // Last item gone: the overflow popup closes with the chevron.
        if name == "tray" && self.st.open.contains(tray::POPUP) && tray::items(&self.st).is_empty()
        {
            self.st.open.remove(tray::POPUP);
            self.pending.push(Effect::WindowsChanged);
        }
        if name == "wm" {
            let hide = value["fullscreen"].as_bool().unwrap_or(false);
            if hide != self.bar_hidden {
                self.bar_hidden = hide;
                self.pending.push(Effect::WindowsChanged);
            }
        }
        if name == "notifications" && had_popups != self.has_notification_popups() {
            self.pending.push(Effect::WindowsChanged);
        }
        match name {
            "tray_menu" => {
                let fx = self.set_open("tray_menu", true);
                self.pending.extend(fx);
                vec!["tray_menu".into()]
            }
            "osd" => {
                if !self.osd_visible {
                    self.osd_visible = true;
                    self.pending.push(Effect::WindowsChanged);
                }
                self.pending.push(Effect::Timer {
                    id: "osd",
                    ms: OSD_MS,
                });
                vec!["osd".into()]
            }
            "lock_osd" => {
                // X reports the initial lock state at login: only once the bar exists.
                if !self.bar_open {
                    return Vec::new();
                }
                if !self.lock_osd_visible {
                    self.lock_osd_visible = true;
                    self.pending.push(Effect::WindowsChanged);
                }
                self.pending.push(Effect::Timer {
                    id: "lock_osd",
                    ms: LOCK_OSD_MS,
                });
                vec!["lock_osd".into()]
            }
            "screen" => {
                if let (Some(w), Some(h)) = (value["width"].as_u64(), value["height"].as_u64()) {
                    self.st.screen = ui::scale::global().screen(Screen {
                        width: w as u32,
                        height: h as u32,
                    });
                }
                if self.bar_open {
                    let pos = self.st.pos.as_str();
                    std::thread::spawn(move || {
                        let _ = i3::set_bar_gaps(pos);
                    });
                }
                self.open_window_names()
            }
            // Views are cheap to rebuild; the engine skips the upload when the
            // tree did not change.
            _ => self.open_window_names(),
        }
    }

    fn on_command(&mut self, args: &[String]) -> (Result<(), String>, Vec<Effect>) {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let res = match a.as_slice() {
            ["theme", rest @ ..] => self.theme_command(rest),
            ["bar", rest @ ..] => self.bar_command(rest),
            ["toggle", w] => Self::popup_name(w).map(|n| {
                let open = !self.st.open.contains(n);
                self.set_open(n, open)
            }),
            ["open", w] => Self::popup_name(w).map(|n| self.set_open(n, true)),
            ["close", w] => Self::popup_name(w).map(|n| self.set_open(n, false)),
            ["close-all"] => {
                self.st.open.clear();
                Ok(vec![Effect::WindowsChanged])
            }
            _ => Err(format!("unknown command: {}", a.join(" "))),
        };
        match res {
            Ok(fx) => (Ok(()), fx),
            Err(e) => (Err(e), Vec::new()),
        }
    }

    fn on_outside_click(&mut self, window: &str) -> Vec<Effect> {
        match Self::popup_name(window) {
            Ok(n) => self.set_open(n, false),
            Err(_) => Vec::new(),
        }
    }

    fn on_key(&mut self, window: &str, key: KeyPress) -> Vec<Effect> {
        if window == WALLPAPER_GRID.window {
            return self.wallpaper_key(key);
        }
        let list = NavList::of(window);
        match (key, list) {
            (KeyPress::Escape, _) => self.on_outside_click(window),
            (KeyPress::Down | KeyPress::Tab, Some(l)) => {
                l.step(&mut self.st, 1);
                Vec::new()
            }
            (KeyPress::Up | KeyPress::BackTab, Some(l)) => {
                l.step(&mut self.st, -1);
                Vec::new()
            }
            // The search Input submits on its own; this is Enter without focus.
            (KeyPress::Enter, Some(l)) => self.submit(if l == LAUNCHER_LIST {
                "launcher"
            } else {
                "clipboard"
            }),
            _ => Vec::new(),
        }
    }

    fn on_timer(&mut self, id: &'static str) -> Vec<Effect> {
        match id {
            "osd" => self.osd_visible = false,
            "lock_osd" => self.lock_osd_visible = false,
            _ => return Vec::new(),
        }
        vec![Effect::WindowsChanged]
    }

    fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sys_updates_only_dependent_windows_and_retains_closed_calendar_data() {
        let mut app = super::ShellApp::new();
        app.bar_open = true;
        app.st
            .open
            .extend(["app_launcher", "quicksettings", "rog", "calendar"]);
        let mut sample = serde_json::json!({"cpu": 10, "clock": {"hour": "12"}, "network": {"type": "wired"}, "battery": null});
        super::App::on_topic(&mut app, "sys", &sample);
        let check = |app: &mut super::ShellApp, sample: &serde_json::Value, expected: &[&str]| {
            let mut actual = super::App::on_topic(app, "sys", sample);
            actual.sort();
            let mut expected: Vec<_> = expected.iter().map(|s| s.to_string()).collect();
            expected.sort();
            assert_eq!(actual, expected);
        };
        sample["cpu"] = serde_json::json!(20);
        check(&mut app, &sample, &["calendar"]);
        sample["clock"]["hour"] = serde_json::json!("13");
        check(&mut app, &sample, &["bar_left", "calendar"]);
        sample["network"]["type"] = serde_json::json!("none");
        check(
            &mut app,
            &sample,
            &["bar_left", "calendar", "quicksettings"],
        );
        sample["battery"] = serde_json::json!({"percent": 80});
        app.st.pos = super::BarPos::Top;
        check(&mut app, &sample, &["bar_top", "calendar", "rog"]);
        app.st.open.remove("calendar");
        sample["cpu"] = serde_json::json!(30);
        check(&mut app, &sample, &[]);
        assert_eq!(app.st.topic("sys")["cpu"], 30);
    }

    #[test]
    #[ignore = "VM sys invalidation benchmark; run in release with --ignored --nocapture"]
    fn bench_vm_sys_views() {
        use std::hint::black_box;
        let mut app = super::ShellApp::new();
        app.bar_open = true;
        let mut sample = serde_json::json!({"cpu": 0, "clock": {"hour": "12", "minutes": "00"}, "network": {"type": "wired"}, "battery": null});
        super::App::on_topic(&mut app, "sys", &sample);
        let at = std::time::Instant::now();
        let mut views = 0;
        for i in 0..10_000 {
            sample["cpu"] = serde_json::json!(i % 100);
            for name in super::App::on_topic(&mut app, "sys", black_box(&sample)) {
                black_box(super::App::view(&app, &name, super::Screen::default()));
                views += 1;
            }
        }
        println!(
            "VM 10000 CPU-only topics: {views} views, {:?}",
            at.elapsed()
        );
    }

    use super::*;
    use serde_json::json;

    fn app_with(apps: usize, clips: usize) -> ShellApp {
        let mut app = ShellApp::new();
        let list: Vec<Value> = (0..apps)
            .map(|i| json!({"name": format!("App {i}"), "desktop": format!("app{i}.desktop")}))
            .collect();
        app.st.topics.insert("apps", Value::Array(list));
        let items: Vec<Value> = (0..clips)
            .map(|i| json!({"id": 100 + i, "preview": "x"}))
            .collect();
        app.st
            .topics
            .insert("clipboard", json!({"count": clips, "items": items}));
        app
    }

    fn sel(app: &ShellApp, list: NavList) -> (usize, usize) {
        list.window_of(&app.st)
    }

    #[test]
    fn selection_clamps_and_keeps_row_visible() {
        let mut app = app_with(17, 0);
        let v = LAUNCHER_LIST.visible;
        assert_eq!(v, 7);
        app.on_key("app_launcher", KeyPress::Up);
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 0));
        for _ in 0..v {
            app.on_key("app_launcher", KeyPress::Down);
        }
        // Row 7 is the first one below the viewport: one row of scroll.
        assert_eq!(sel(&app, LAUNCHER_LIST), (v, 1));
        for _ in 0..40 {
            app.on_key("app_launcher", KeyPress::Tab);
        }
        assert_eq!(sel(&app, LAUNCHER_LIST), (16, 17 - v));
        app.on_key("app_launcher", KeyPress::BackTab);
        assert_eq!(sel(&app, LAUNCHER_LIST), (15, 17 - v));
        for _ in 0..40 {
            app.on_key("app_launcher", KeyPress::Up);
        }
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 0));
        // Other windows ignore the arrows.
        app.on_key("calendar", KeyPress::Down);
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 0));
    }

    #[test]
    fn selection_clamps_when_rows_shrink_and_wheel_scrolls() {
        let mut app = app_with(17, 0);
        for _ in 0..10 {
            LAUNCHER_LIST.step(&mut app.st, 1);
        }
        app.st
            .topics
            .insert("apps", json!([{"desktop": "a"}, {"desktop": "b"}]));
        assert_eq!(sel(&app, LAUNCHER_LIST), (1, 0));
        app.st.topics.insert("apps", json!([]));
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 0));
        assert_eq!(LAUNCHER_LIST.selected(&app.st), None);

        let mut app = app_with(17, 0);
        app.update(Msg::ScrollList("app_launcher", 1));
        app.update(Msg::ScrollList("app_launcher", 1));
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 2));
        for _ in 0..40 {
            app.update(Msg::ScrollList("app_launcher", 1));
        }
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 10));
        // A key brings the selection back into view.
        app.on_key("app_launcher", KeyPress::Down);
        assert_eq!(sel(&app, LAUNCHER_LIST), (1, 1));
    }

    #[test]
    fn selection_resets_on_query_and_open() {
        let mut app = app_with(17, 0);
        for _ in 0..9 {
            app.on_key("app_launcher", KeyPress::Down);
        }
        assert_eq!(sel(&app, LAUNCHER_LIST), (9, 3));
        app.update(Msg::Input("launcher", "fi".into()));
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 0));
        assert_eq!(app.st.launcher_query, "fi");

        for _ in 0..9 {
            app.on_key("app_launcher", KeyPress::Down);
        }
        app.set_open("calendar", true);
        app.set_open("app_launcher", true);
        assert_eq!(sel(&app, LAUNCHER_LIST), (0, 0));
    }

    /// `n` wallpapers in rows of 3 (the last one shorter), `active` marked.
    fn wallpapers(app: &mut ShellApp, n: usize, active: Option<usize>) {
        let cells: Vec<Value> = (0..n)
            .map(|i| json!({"index": i, "name": format!("w{i}"), "thumb": "", "active": Some(i) == active}))
            .collect();
        let rows: Vec<Value> = cells.chunks(3).map(|c| Value::Array(c.to_vec())).collect();
        app.st
            .topics
            .insert("wallpapers", json!({"dir": "/tmp", "rows": rows}));
    }

    #[test]
    fn wallpaper_grid_starts_at_active_and_clamps() {
        let mut app = ShellApp::new();
        assert_eq!(WALLPAPER_GRID.visible, 3);
        // No rows yet: keys do nothing.
        app.on_key("wallpapers", KeyPress::Down);
        assert_eq!(wallpaper_cursor(&app.st), (0, 0, 0));
        assert!(!app.st.ui.contains_key(WALLPAPER_GRID.sel));

        // 14 wallpapers: rows of 3, 3, 3, 3, 2. Active #10 = row 3, col 1,
        // scrolled so it is the last visible row.
        wallpapers(&mut app, 14, Some(10));
        assert_eq!(wallpaper_cursor(&app.st), (3, 1, 1));
        assert_eq!(
            app.wallpaper_command().unwrap().join(" "),
            "wallpaper set 10"
        );

        app.on_key("wallpapers", KeyPress::Right);
        assert_eq!(wallpaper_cursor(&app.st), (3, 2, 1));
        app.on_key("wallpapers", KeyPress::Right);
        assert_eq!(wallpaper_cursor(&app.st), (3, 2, 1));
        // Down to the shorter last row: the column clamps and it scrolls.
        app.on_key("wallpapers", KeyPress::Down);
        assert_eq!(wallpaper_cursor(&app.st), (4, 1, 2));
        assert_eq!(
            app.wallpaper_command().unwrap().join(" "),
            "wallpaper set 13"
        );
        app.on_key("wallpapers", KeyPress::Down);
        assert_eq!(wallpaper_cursor(&app.st), (4, 1, 2));
        for _ in 0..5 {
            app.on_key("wallpapers", KeyPress::Left);
        }
        assert_eq!(wallpaper_cursor(&app.st), (4, 0, 2));
        // Up past the viewport top scrolls back.
        for _ in 0..3 {
            app.on_key("wallpapers", KeyPress::Up);
        }
        assert_eq!(wallpaper_cursor(&app.st), (1, 0, 1));
        for _ in 0..5 {
            app.on_key("wallpapers", KeyPress::Up);
        }
        assert_eq!(wallpaper_cursor(&app.st), (0, 0, 0));
        assert_eq!(
            app.wallpaper_command().unwrap().join(" "),
            "wallpaper set 0"
        );

        // Reopening starts again at the active one: `before_open` drops the
        // window's ui keys (not called here, it rescans the wallpapers dir).
        for k in [WALLPAPER_GRID.sel, WALLPAPER_GRID.top, WALLPAPER_COL] {
            assert!(k.starts_with(WALLPAPER_GRID.window));
        }
        app.st.ui.retain(|k, _| !k.starts_with("wallpapers"));
        assert_eq!(wallpaper_cursor(&app.st), (3, 1, 1));
    }

    #[test]
    fn wallpaper_grid_follows_topic_and_wheel() {
        // The rows arrive after the picker opens (refresh runs in a thread).
        let mut app = ShellApp::new();
        assert_eq!(wallpaper_cursor(&app.st), (0, 0, 0));
        wallpapers(&mut app, 5, Some(4));
        assert_eq!(wallpaper_cursor(&app.st), (1, 1, 0));
        // No active wallpaper: the first one.
        wallpapers(&mut app, 5, None);
        assert_eq!(wallpaper_cursor(&app.st), (0, 0, 0));

        // The wheel scrolls without moving the selection; a key brings it back.
        let mut app = ShellApp::new();
        wallpapers(&mut app, 14, Some(1));
        app.update(Msg::ScrollList("wallpapers", 1));
        app.update(Msg::ScrollList("wallpapers", 1));
        app.update(Msg::ScrollList("wallpapers", 1));
        assert_eq!(wallpaper_cursor(&app.st), (0, 1, 2));
        app.on_key("wallpapers", KeyPress::Right);
        assert_eq!(wallpaper_cursor(&app.st), (0, 2, 0));

        // The grid shrinking under the selection clamps it.
        app.on_key("wallpapers", KeyPress::Down);
        app.on_key("wallpapers", KeyPress::Down);
        assert_eq!(wallpaper_cursor(&app.st), (2, 2, 0));
        wallpapers(&mut app, 4, None);
        assert_eq!(wallpaper_cursor(&app.st), (1, 0, 0));
        assert_eq!(
            app.wallpaper_command().unwrap().join(" "),
            "wallpaper set 3"
        );

        // Escape closes it (Enter is not pressed here: it would run
        // `wallpaper set` for real).
        app.st.open.insert("wallpapers");
        app.on_key("wallpapers", KeyPress::Escape);
        assert!(!app.st.open.contains("wallpapers"));
    }

    #[test]
    fn tray_chevron_toggles_popup_and_hides_without_items() {
        let mut app = ShellApp::new();
        app.bar_open = true;
        assert!(tray::bar(&app.st, false).is_none());
        let item = json!({"items": [{"id": "a", "service": ":1.5", "path": "/I", "title": "A",
            "status": "Active", "icon": {"name": "a"}}]});
        app.on_topic("tray", &item);
        assert!(tray::bar(&app.st, false).is_some());
        app.update(Msg::Toggle(tray::POPUP));
        assert!(app.windows().iter().any(|w| w.name == tray::POPUP));
        app.on_outside_click(tray::POPUP);
        assert!(!app.st.open.contains(tray::POPUP));
        app.update(Msg::Toggle(tray::POPUP));
        // Passive-only or empty tray: no chevron and the popup closes.
        let passive = json!({"items": [{"id": "a", "service": ":1.5", "path": "/I", "title": "A",
            "status": "Passive", "icon": {}}]});
        app.on_topic("tray", &passive);
        assert!(!app.st.open.contains(tray::POPUP));
        assert!(tray::bar(&app.st, true).is_none());
    }

    #[test]
    fn enter_uses_the_selected_row() {
        let mut app = app_with(17, 3);
        let cmd = |app: &ShellApp, f| app.submit_command(f).unwrap().join(" ");
        assert_eq!(cmd(&app, "launcher"), "apps launch app0.desktop");
        app.on_key("app_launcher", KeyPress::Down);
        app.on_key("app_launcher", KeyPress::Down);
        assert_eq!(cmd(&app, "launcher"), "apps launch app2.desktop");

        assert_eq!(cmd(&app, "clipboard"), "clipboard copy 100");
        app.on_key("clipboard", KeyPress::Down);
        assert_eq!(cmd(&app, "clipboard"), "clipboard copy 101");
        for _ in 0..5 {
            app.on_key("clipboard", KeyPress::Down);
        }
        assert_eq!(cmd(&app, "clipboard"), "clipboard copy 102");

        let empty = ShellApp::new();
        assert_eq!(cmd(&empty, "launcher"), "apps launch-first");
        assert_eq!(cmd(&empty, "clipboard"), "clipboard copy-first");
        assert_eq!(empty.submit_command("other"), None);
    }
}
